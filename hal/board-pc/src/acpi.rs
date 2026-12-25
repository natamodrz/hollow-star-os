//! ACPI Root System Description Pointer (RSDP) discovery for PC / netbooks.

use core::fmt;

use hal_core::{CpuTopology, Device, DeviceKind, DeviceList, PortRange};

use crate::port::{inb, inl, inw, io_wait, outb, outl, outw};

const RSDP_SIGNATURE: &[u8; 8] = b"RSD PTR ";

/// Validates an ACPI v1 (20-byte) or v2 (36-byte) RSDP candidate in physical memory.
///
/// # Safety
///
/// `phys` must point to at least 36 bytes of readable identity-mapped memory.
pub unsafe fn validate_rsdp_at(phys: usize) -> bool {
    // SAFETY: Caller guarantees `phys..phys+36` is readable BIOS/ACPI memory.
    let bytes = unsafe { core::slice::from_raw_parts(phys as *const u8, 36) };
    if &bytes[0..8] != RSDP_SIGNATURE {
        return false;
    }
    let sum_v1 = bytes[0..20].iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    if sum_v1 != 0 {
        return false;
    }
    let revision = bytes[15];
    if revision >= 2 {
        let sum_v2 = bytes[0..36].iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
        return sum_v2 == 0;
    }
    true
}

/// Scans standard BIOS regions (EBDA + `0xE0000..=0xFFFFF`) for an ACPI RSDP.
pub fn find_rsdp(boot_hint: Option<u64>) -> Option<u64> {
    if let Some(hint) = boot_hint
        && hint != 0
        && hint < 0x1_0000_0000
    {
        // SAFETY: Bootloader-reported RSDP hint is within low 4 GiB identity-mapped RAM.
        if unsafe { validate_rsdp_at(hint as usize) } {
            return Some(hint);
        }
    }

    // Check 1 KiB of Extended BIOS Data Area pointed to by BDA word at 0x040E.
    // SAFETY: Physical address `0x040E` is the standard BIOS Data Area EBDA segment word.
    let ebda_seg = unsafe { core::ptr::read_unaligned(0x040E as *const u16) };
    let ebda_base = usize::from(ebda_seg) << 4;
    if (0x80000..0xA0000).contains(&ebda_base) {
        for off in (0..1024).step_by(16) {
            // SAFETY: EBDA 1 KiB range is low conventional BIOS memory.
            if unsafe { validate_rsdp_at(ebda_base + off) } {
                return Some((ebda_base + off) as u64);
            }
        }
    }

    // Scan main BIOS ROM area `0xE0000 .. 0x100000` on 16-byte boundaries.
    for addr in (0x000E_0000usize..0x0010_0000usize).step_by(16) {
        // SAFETY: `0xE0000..0xFFFFF` is standard BIOS ROM memory below 1 MiB.
        if unsafe { validate_rsdp_at(addr) } {
            return Some(addr as u64);
        }
    }

    None
}

const SDT_HEADER_LEN: usize = 36;
/// Larger tables than this are treated as corrupt.
const MAX_SDT_LEN: usize = 1024 * 1024;

/// Reads the ACPI table at `phys` if its length and checksum are valid.
///
/// # Safety
///
/// Physical memory below 4 GiB must be readable at its physical address.
unsafe fn read_sdt(phys: u64) -> Option<&'static [u8]> {
    if phys == 0 || phys + MAX_SDT_LEN as u64 > 0x1_0000_0000 {
        return None;
    }
    let base = phys as usize as *const u8;
    // SAFETY: Caller guarantees readable memory; the range check above keeps it below 4 GiB.
    let len = unsafe { core::ptr::read_unaligned(base.add(4).cast::<u32>()) } as usize;
    if !(SDT_HEADER_LEN..=MAX_SDT_LEN).contains(&len) {
        return None;
    }
    // SAFETY: as above, for `len <= MAX_SDT_LEN` bytes that firmware never changes.
    let table = unsafe { core::slice::from_raw_parts(base, len) };
    let sum = table.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    (sum == 0).then_some(table)
}

/// Finds the ACPI table with `signature` through the RSDT, or the XSDT if there is no RSDT.
///
/// # Safety
///
/// `rsdp_phys` must come from [`find_rsdp`], with physical memory below 4 GiB readable at its
/// physical address (before `x86` paging, or under an identity map).
pub unsafe fn find_table(rsdp_phys: u64, signature: &[u8; 4]) -> Option<&'static [u8]> {
    let mut found = None;
    // SAFETY: guaranteed by the caller.
    unsafe {
        visit_tables(rsdp_phys, |table| {
            found = table.starts_with(signature).then_some(table);
            found.is_some()
        });
    }
    found
}

/// Places of the two lists of tables, or 0: the RSDT with short addresses, the XSDT with long ones.
///
/// # Safety
///
/// As for [`find_table`].
unsafe fn roots(rsdp_phys: u64) -> [u64; 2] {
    let rsdp = rsdp_phys as usize as *const u8;
    // SAFETY: `find_rsdp` validated the RSDP; the XSDT field exists from revision 2 on.
    let (rsdt, xsdt) = unsafe {
        let rsdt = core::ptr::read_unaligned(rsdp.add(16).cast::<u32>());
        let xsdt = if *rsdp.add(15) >= 2 {
            core::ptr::read_unaligned(rsdp.add(24).cast::<u64>())
        } else {
            0
        };
        (u64::from(rsdt), xsdt)
    };
    [rsdt, xsdt]
}

/// Calls `visit` for every table until it returns `true`. Some are in both lists.
///
/// # Safety
///
/// As for [`find_table`].
unsafe fn visit_tables(rsdp_phys: u64, mut visit: impl FnMut(&'static [u8]) -> bool) {
    // SAFETY: guaranteed by the caller.
    let roots = unsafe { roots(rsdp_phys) };
    for (root, entry_len) in roots.into_iter().zip([4, 8]) {
        // SAFETY: guaranteed by the caller.
        let Some(root) = (unsafe { read_sdt(root) }) else {
            continue;
        };
        for entry in root[SDT_HEADER_LEN..].chunks_exact(entry_len) {
            let mut phys = [0u8; 8];
            phys[..entry_len].copy_from_slice(entry);
            // SAFETY: guaranteed by the caller.
            if let Some(table) = unsafe { read_sdt(u64::from_le_bytes(phys)) }
                && visit(table)
            {
                return;
            }
        }
    }
}

/// Tables with code, and the ports that this code needs for batteries.
///
/// # Safety
///
/// As for [`find_table`].
pub unsafe fn code(rsdp_phys: u64) -> DeviceList {
    let mut found = DeviceList::default();
    let device = |ports, memory| Device {
        kind: DeviceKind::Firmware,
        ports,
        memory,
        irq: 0,
    };
    // The embedded controller, and requests to the BIOS.
    let ports = [
        [
            PortRange::new(0x62, 1),
            PortRange::new(0x66, 1),
            PortRange::NONE,
        ],
        [PortRange::new(0xB2, 2), PortRange::NONE, PortRange::NONE],
    ];
    for ports in ports {
        found.add(device(ports, None));
    }
    let mut add = |table: &[u8]| {
        let place = (table.as_ptr() as u64, table.len());
        let device = device([PortRange::NONE; Device::PORTS], Some(place));
        // Some tables are in both lists.
        if !found.iter().any(|known| *known == device) {
            found.add(device);
        }
    };
    // SAFETY: guaranteed by the caller.
    unsafe {
        let Some(dsdt) = find_table(rsdp_phys, b"FACP").and_then(|fadt| find_dsdt(fadt)) else {
            return DeviceList::NONE;
        };
        add(dsdt);
        // Some laptops have a dozen tables, which do not all fit here.
        for root in roots(rsdp_phys) {
            if let Some(root) = read_sdt(root) {
                add(root);
            }
        }
        visit_tables(rsdp_phys, |table| {
            if table.starts_with(b"SSDT") {
                add(table);
            }
            false
        });
    }
    found
}

/// # Safety
///
/// As for [`find_table`].
unsafe fn find_dsdt(fadt: &[u8]) -> Option<&'static [u8]> {
    // New tables may have the address only in the longer field.
    let dsdt = match long(fadt, 40)? {
        0 => u64::from(long(fadt, 140)?) | u64::from(long(fadt, 144)?) << 32,
        dsdt => dsdt.into(),
    };
    // SAFETY: guaranteed by the caller.
    unsafe { read_sdt(dsdt) }
}

/// How to switch the computer off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PowerOff {
    /// Control ports. The second one is 0 on most computers.
    ports: [u16; 2],
    /// Value for each port that means "off".
    types: [u8; 2],
    /// Port and value that make the BIOS hand over the control ports.
    enable: (u16, u8),
    /// Ports that tell what happened, such as the power button, and the bytes of each half.
    events: [u16; 2],
    half: u16,
    /// The same for the other devices.
    others: [(u16, u16); 2],
    /// Whether cards can wake the computer through PCI Express, unless [`NO_CARDS`] forbids it.
    express: bool,
    /// What the chipset still knew of the last time when the computer started: events, which of
    /// them it reports, control, the other events, and two registers of Intel chipsets.
    before: [u32; 6],
}

/// The power button, among the events and what the chipset reports.
const PRESSED: u16 = 1 << 8;
/// PCI Express cards must not wake the computer.
const NO_CARDS: u16 = 1 << 14;

impl PowerOff {
    /// # Safety
    ///
    /// As for [`find_table`].
    pub unsafe fn find(rsdp_phys: u64) -> Option<Self> {
        // SAFETY: guaranteed by the caller.
        let fadt = unsafe { find_table(rsdp_phys, b"FACP") }?;
        // SAFETY: guaranteed by the caller.
        let mut found = Self::parse(fadt, unsafe { find_dsdt(fadt) }?)?;
        // SAFETY: ACPI names these ports, and reading changes nothing.
        unsafe {
            if found.events[0] != 0 {
                found.before[0] = inw(found.events[0]).into();
                found.before[1] = inw(found.events[0] + found.half).into();
            }
            found.before[2] = inw(found.ports[0]).into();
            if found.others[0].0 != 0 {
                found.before[3] = inl(found.others[0].0);
            }
        }
        [found.before[4], found.before[5]] = crate::pci::intel_power().unwrap_or_default();
        Some(found)
    }

    /// For finding out why a computer stays on or starts again.
    pub fn describe(&self, out: &mut dyn fmt::Write) -> fmt::Result {
        let [events, enabled, control, others, first, second] = self.before;
        writeln!(
            out,
            "last-power {events:04x} {enabled:04x} {control:04x} {others:08x} {first:08x} \
             {second:08x} off {:x} express {}",
            self.types[0],
            u8::from(self.express)
        )
    }

    fn parse(fadt: &[u8], dsdt: &[u8]) -> Option<Self> {
        const EXPRESS: u32 = 1 << 14;
        let port = |at| Some(long(fadt, at)? as u16);
        let first = port(64)?;
        (first != 0).then_some(())?;
        let half = |at: usize| Some(u16::from(*fadt.get(at)? / 2));
        Some(Self {
            ports: [first, port(68)?],
            types: off_types(dsdt)?,
            enable: (port(48)?, *fadt.get(52)?),
            events: [port(56)?, port(60)?],
            half: half(88)?,
            others: [(port(80)?, half(92)?), (port(84)?, half(93)?)],
            express: long(fadt, 112).is_some_and(|flags| flags & EXPRESS != 0),
            before: [0; 6],
        })
    }

    /// What to report, for computers where bit 14 forbids something.
    fn reports(&self, events: u16) -> u16 {
        if self.express {
            events | NO_CARDS
        } else {
            events
        }
    }

    fn events(&self) -> impl Iterator<Item = u16> {
        let usable = self.half >= 2;
        self.events
            .into_iter()
            .filter(move |port| usable && *port != 0)
    }

    /// Takes the control ports from the BIOS, which otherwise switches the computer off when
    /// someone presses the power button.
    pub fn take_over(&self) {
        const ENABLED: u16 = 1;
        // SAFETY: ACPI names these ports for exactly this purpose.
        unsafe {
            let enabled = || inw(self.ports[0]) & ENABLED != 0;
            if !enabled() && self.enable.0 != 0 && self.enable.1 != 0 {
                outb(self.enable.0, self.enable.1);
                pause_until(enabled);
            }
        }
        self.forget_events();
    }

    /// Nothing may cause an interrupt, which nobody would answer, or switch the computer on again.
    fn forget_events(&self) {
        // SAFETY: as in `take_over`. Writing ones to the first half deletes events.
        unsafe {
            for port in self.events() {
                outw(port + self.half, self.reports(0));
                outw(port, 0xFFFF);
            }
            for (port, half) in self.others.into_iter().filter(|other| other.0 != 0) {
                for i in 0..half {
                    outb(port + half + i, 0);
                    outb(port + i, 0xFF);
                }
            }
        }
    }

    /// Lets the chipset report the power button. Nobody listens to its interrupt: [`Self::button`]
    /// has to look often, which also ends it on computers where others share the line.
    pub fn watch_button(&self) {
        for port in self.events() {
            // SAFETY: as in `forget_events`.
            unsafe { outw(port + self.half, self.reports(PRESSED)) };
        }
    }

    /// Whether the power button was pressed since the last call.
    pub fn button(&self) -> bool {
        let mut pressed = false;
        for port in self.events() {
            // SAFETY: as in `forget_events`.
            unsafe {
                if inw(port) & PRESSED != 0 {
                    outw(port, PRESSED);
                    pressed = true;
                }
            }
        }
        pressed
    }

    /// Returns only if the computer stays on. Must run on the first CPU while the others wait:
    /// the code of some BIOSes hangs otherwise.
    pub fn run(self) {
        finish_talking();
        self.take_over();
        self.sleep();
        pause_until(|| false);
        // The BIOS may have caught the request and done nothing. Now it goes to the chipset.
        if self.skip_bios() {
            self.forget_events();
            self.sleep();
            pause_until(|| false);
        }
    }

    /// Lets an Intel chipset switch off without asking the BIOS first.
    fn skip_bios(&self) -> bool {
        const SLEEP_ASKS_BIOS: u32 = 1 << 4;
        /// Distance from the first event port, the same from ICH2 to Haswell.
        const REQUESTS: u16 = 0x30;
        if crate::pci::intel_power().is_none() || self.events[0] & 0x7F != 0 || self.events[0] == 0
        {
            return false;
        }
        // SAFETY: the events are the first of the chipset's 128 power management ports. This one
        // only says which events the BIOS wants to see.
        unsafe {
            let port = self.events[0] + REQUESTS;
            outl(port, inl(port) & !SLEEP_ASKS_BIOS);
        }
        true
    }

    fn sleep(&self) {
        const TYPE: u16 = 7 << 10;
        const SLEEP: u16 = 1 << 13;
        // SAFETY: ACPI names these ports for exactly this purpose.
        unsafe {
            for sleep in [0, SLEEP] {
                // Everything must be in the memory, as ACPI asks.
                core::arch::asm!("wbinvd", options(nostack, preserves_flags));
                for (port, kind) in self.ports.into_iter().zip(self.types) {
                    if port != 0 {
                        let value = inw(port) & !(TYPE | SLEEP) | u16::from(kind & 7) << 10;
                        outw(port, value | sleep);
                    }
                }
            }
        }
    }
}

/// Ends what a driver was just telling the embedded controller and the keyboard: the code of the
/// BIOS that switches off may wait for them.
fn finish_talking() {
    const CONTROLLER: [u16; 2] = [0x62, 0x66];
    const KEYBOARD: [u16; 2] = [0x60, 0x64];
    const HAS_DATA: u8 = 1 << 0;
    const ALONE: u8 = 1 << 4;
    const SHARE: u8 = 0x83;
    for [data, command] in [CONTROLLER, KEYBOARD] {
        for _ in 0..20_000 {
            // SAFETY: the ports of these controllers. Their drivers do not run any more.
            unsafe {
                let status = inb(command);
                if status == 0xFF {
                    break;
                }
                if status & HAS_DATA != 0 {
                    inb(data);
                }
            }
            io_wait();
        }
    }
    let [_, command] = CONTROLLER;
    // SAFETY: as above.
    unsafe {
        let status = inb(command);
        if status != 0xFF && status & ALONE != 0 {
            outb(command, SHARE);
        }
    }
}

/// Waits for about three seconds at most.
fn pause_until(done: impl Fn() -> bool) {
    for _ in 0..3_000_000 {
        if done() {
            return;
        }
        io_wait();
    }
}

fn long(table: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(table.get(at..at + 4)?.try_into().ok()?))
}

/// Finds the package `_S5_` in the code of the BIOS. Its first two numbers are for the two ports.
fn off_types(dsdt: &[u8]) -> Option<[u8; 2]> {
    const PACKAGE: u8 = 0x12;
    const BYTE: u8 = 0x0A;
    let mut found = dsdt.windows(5).enumerate();
    let (start, _) = found.find(|(_, name)| *name == [b'_', b'S', b'5', b'_', PACKAGE])?;
    // The length of the package has up to three more bytes. One byte is the number of entries.
    let more = usize::from(*dsdt.get(start + 5)? >> 6);
    let mut rest = dsdt.get(start + 7 + more..)?;
    let mut next = || {
        // 0 and 1 stand for themselves.
        let skip = usize::from(*rest.first()? == BYTE);
        let value = *rest.get(skip)?;
        rest = &rest[skip + 1..];
        Some(value)
    };
    Some([next()?, next()?])
}

/// What the user can see about ACPI.
#[derive(Clone, Copy)]
pub struct Summary {
    revision: u8,
    maker: [u8; 6],
    /// Names of the tables, each one once.
    tables: [[u8; 4]; 24],
    count: usize,
}

impl Summary {
    /// # Safety
    ///
    /// As for [`find_table`].
    pub unsafe fn new(rsdp_phys: u64) -> Self {
        // SAFETY: `find_rsdp` validated these 20 bytes.
        let rsdp = unsafe { &*(rsdp_phys as usize as *const [u8; 20]) };
        let mut summary = Self {
            revision: rsdp[15],
            maker: [0; 6],
            tables: [[0; 4]; 24],
            count: 0,
        };
        summary.maker.copy_from_slice(&rsdp[9..15]);
        // SAFETY: guaranteed by the caller.
        unsafe {
            visit_tables(rsdp_phys, |table| {
                summary.add([table[0], table[1], table[2], table[3]]);
                false
            });
        }
        summary
    }

    fn add(&mut self, name: [u8; 4]) {
        if !self.tables[..self.count].contains(&name)
            && let Some(free) = self.tables.get_mut(self.count)
        {
            *free = name;
            self.count += 1;
        }
    }

    pub fn describe(&self, out: &mut dyn fmt::Write) -> fmt::Result {
        write!(out, "acpi {} ", self.revision.max(1))?;
        // The maker is one word, and may be missing.
        let maker = self.maker.iter().filter(|byte| byte.is_ascii_graphic());
        let mut empty = true;
        for byte in maker {
            empty = false;
            out.write_char(char::from(*byte))?;
        }
        if empty {
            out.write_char('?')?;
        }
        for name in &self.tables[..self.count] {
            out.write_char(' ')?;
            for byte in name.iter().filter(|byte| byte.is_ascii_graphic()) {
                out.write_char(char::from(*byte))?;
            }
        }
        out.write_char('\n')
    }
}

/// Builds the CPU list from a MADT (`APIC` table). The boot CPU becomes CPU `0`.
pub fn parse_madt(madt: &[u8], boot_hw_id: u32) -> Option<CpuTopology> {
    const ENTRY_LOCAL_APIC: u8 = 0;
    const ENTRY_LOCAL_APIC_ADDRESS: u8 = 5;
    const LOCAL_APIC_ENABLED: u8 = 1 << 0;

    let mut cpus = CpuTopology::single(boot_hw_id);
    let lapic = madt.get(SDT_HEADER_LEN..SDT_HEADER_LEN + 4)?;
    let mut lapic_phys = u64::from(u32::from_le_bytes(lapic.try_into().ok()?));

    let mut rest = madt.get(SDT_HEADER_LEN + 8..)?;
    while let [kind, len, ..] = *rest {
        let len = usize::from(len);
        if len < 2 || len > rest.len() {
            break;
        }
        let entry = &rest[..len];
        if kind == ENTRY_LOCAL_APIC && len >= 8 && entry[4] & LOCAL_APIC_ENABLED != 0 {
            cpus.add(u32::from(entry[3]));
        } else if kind == ENTRY_LOCAL_APIC_ADDRESS && len >= 12 {
            lapic_phys = u64::from_le_bytes(entry[4..12].try_into().ok()?);
        }
        rest = &rest[len..];
    }
    cpus.local_irq_phys = Some(lapic_phys);
    Some(cpus)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn madt(entries: &[&[u8]]) -> Vec<u8> {
        let mut t = vec![0u8; SDT_HEADER_LEN];
        t.extend(0xFEE0_0000u32.to_le_bytes());
        t.extend([1, 0, 0, 0]);
        entries.iter().for_each(|e| t.extend(*e));
        t
    }

    #[test]
    fn finds_how_to_switch_off() {
        let mut fadt = [0; 116];
        (fadt[48], fadt[52]) = (0xB2, 0xA0);
        (fadt[56], fadt[57], fadt[88]) = (0x00, 0x10, 4);
        (fadt[64], fadt[65]) = (0x04, 0x10);
        (fadt[80], fadt[81], fadt[92]) = (0x28, 0x10, 8);
        let long = b"....\x08_S5_\x12\x0A\x04\x0A\x07\x01\x00\x00";
        let off = PowerOff {
            ports: [0x1004, 0],
            types: [7, 1],
            enable: (0xB2, 0xA0),
            events: [0x1000, 0],
            half: 2,
            others: [(0x1028, 4), (0, 0)],
            express: false,
            before: [0; 6],
        };
        assert_eq!(PowerOff::parse(&fadt, long), Some(off));
        assert_eq!(off.reports(PRESSED), PRESSED);
        fadt[113] = 1 << 6;
        let express = PowerOff::parse(&fadt, long).expect("the same table");
        assert_eq!(express.reports(PRESSED), PRESSED | NO_CARDS);
        assert_eq!(off_types(b"_S5_\x12\x46\x00\x04\x00\x0A\x05"), Some([0, 5]));
        assert_eq!(off_types(b"_S5_\x12\x06\x04\x0A"), None);
        assert_eq!(PowerOff::parse(&fadt[..60], long), None);
        fadt[64..66].fill(0);
        assert_eq!(PowerOff::parse(&fadt, long), None);
    }

    #[test]
    fn boot_cpu_is_first_and_unusable_cpus_are_skipped() {
        let t = madt(&[
            &[0, 8, 0, 0, 1, 0, 0, 0],
            &[1, 12, 9, 0, 0, 0, 0xC0, 0xFE, 0, 0, 0, 0], // IOAPIC
            &[0, 8, 1, 2, 1, 0, 0, 0],
            &[0, 8, 2, 4, 0, 0, 0, 0], // disabled
            &[0, 8, 3, 2, 1, 0, 0, 0], // duplicate
        ]);
        let cpus = parse_madt(&t, 2).unwrap();
        assert_eq!(cpus.hw_ids(), &[2, 0]);
        assert_eq!(cpus.local_irq_phys, Some(0xFEE0_0000));
    }

    #[test]
    fn truncated_entries_do_not_panic_or_loop() {
        assert_eq!(parse_madt(&madt(&[&[0, 0]]), 0).unwrap().hw_ids(), &[0]);
        assert_eq!(parse_madt(&madt(&[&[0, 8, 1]]), 0).unwrap().hw_ids(), &[0]);
        assert!(parse_madt(&[0; 10], 0).is_none());
    }

    #[test]
    fn cpu_list_is_capped() {
        let cpus: Vec<[u8; 8]> = (0..20).map(|i| [0, 8, i, i, 1, 0, 0, 0]).collect();
        let refs: Vec<&[u8]> = cpus.iter().map(|c| &c[..]).collect();
        assert_eq!(
            parse_madt(&madt(&refs), 0).unwrap().hw_ids().len(),
            hal_core::MAX_CPUS
        );
    }
}
