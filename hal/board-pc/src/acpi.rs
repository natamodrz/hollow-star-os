//! ACPI Root System Description Pointer (RSDP) discovery for PC / netbooks.

use core::fmt;

use hal_core::CpuTopology;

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
const MAX_SDT_LEN: usize = 256 * 1024;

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

/// Calls `visit` for every table until it returns `true`. Some are in both lists.
///
/// # Safety
///
/// As for [`find_table`].
unsafe fn visit_tables(rsdp_phys: u64, mut visit: impl FnMut(&'static [u8]) -> bool) {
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
    for (root, entry_len) in [(rsdt, 4), (xsdt, 8)] {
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
