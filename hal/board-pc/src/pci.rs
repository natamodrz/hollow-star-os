//! Finds devices on the PCI bus. Only used while the kernel boots.

use core::fmt;

use hal_core::{Device, DeviceKind, DeviceList, OTHER_DEVICES, PciId, PortRange};

use crate::port::{inl, outl, outw};

const CONFIG_ADDRESS: u16 = 0xCF8;
const CONFIG_DATA: u16 = 0xCFC;

const COMMAND: u8 = 0x04;
const CLASS: u8 = 0x08;
const HEADER: u8 = 0x0C;
const BAR0: u8 = 0x10;
const INTERRUPT: u8 = 0x3C;

const USE_PORTS: u32 = 1 << 0;
const USE_MEMORY: u32 = 1 << 1;
const BUS_MASTER: u32 = 1 << 2;
const NO_INTERRUPTS: u32 = 1 << 10;

/// Class, subclass and programming interface.
const IDE: u32 = 0x0101;
const AHCI: u32 = 0x01_0601;
const NVME: u32 = 0x01_0802;

/// Class and subclass.
const AC97: u32 = 0x0401;
const HDA: u32 = 0x0403;
/// Class, subclass and programming interface.
const UHCI: u32 = 0x0C_0300;
const OHCI: u32 = 0x0C_0310;
const EHCI: u32 = 0x0C_0320;
const XHCI: u32 = 0x0C_0330;

const OHCI_BYTES: usize = 0x100;
const EHCI_BYTES: usize = 0x100;
const XHCI_BYTES: usize = 0x1_0000;

/// Class and subclass.
const CARD_READER: u32 = 0x0805;
/// Vendor and product of a reader that does not follow the standard.
const RTS5227: (u32, u32) = (0x10EC, 0x5227);

const INTEL: u32 = 0x8086;
const ATHEROS: u32 = 0x1969;
const AMD: u32 = 0x1022;
const ATI: u32 = 0x1002;
const NVIDIA: u32 = 0x10DE;

const HDA_BYTES: usize = 0x4000;
/// Registers of all 32 ports an AHCI controller can have.
const AHCI_BYTES: usize = 0x1100;
/// NVMe registers (`CAP..ACQ`) plus admin and I/O doorbells.
const NVME_BYTES: usize = 0x4000;

/// 32 bits at `place`: `bus << 16 | device << 11 | function << 8 | offset`.
pub fn read_settings(place: u32) -> u32 {
    Function(1 << 31 | place & 0xFF_FF00).read(place as u8 & 0xFC)
}

pub fn write_settings(place: u32, value: u32) {
    Function(1 << 31 | place & 0xFF_FF00).write(place as u8 & 0xFC, value);
}

struct Function(u32);

impl Function {
    fn read(&self, offset: u8) -> u32 {
        // SAFETY: reading PCI configuration registers has no effect on memory.
        unsafe {
            outl(CONFIG_ADDRESS, self.0 | u32::from(offset));
            inl(CONFIG_DATA)
        }
    }

    fn write(&self, offset: u8, value: u32) {
        // SAFETY: only used for settings that the driver model relies on.
        unsafe {
            outl(CONFIG_ADDRESS, self.0 | u32::from(offset));
            outl(CONFIG_DATA, value);
        }
    }

    /// Writes the 16 bits at `offset` (even), and nothing next to them.
    fn write16(&self, offset: u8, value: u16) {
        // SAFETY: as in `write`; the address selects the double word, the data port its half.
        unsafe {
            outl(CONFIG_ADDRESS, self.0 | u32::from(offset & !3));
            outw(CONFIG_DATA + u16::from(offset & 2), value);
        }
    }

    /// Sets command bits. Only the 16 bits of the command register are written: the status
    /// register next to it stays alone, and virtual graphics adapters (Intel GVT-g) refuse wider
    /// writes there.
    fn command(&self, set: u32, clear: u32) {
        self.write16(COMMAND, (self.read(COMMAND) & 0xFFFF & !clear | set) as u16);
    }

    /// Place of a capability in the configuration registers.
    fn capability(&self, wanted: u32) -> Option<u8> {
        const CAPABILITIES: u8 = 0x34;
        let mut at = self.read(CAPABILITIES) as u8 & 0xFC;
        for _ in 0..48 {
            if at < 0x40 {
                return None;
            }
            let head = self.read(at);
            if head & 0xFF == wanted && at < 0xF0 {
                return Some(at);
            }
            at = (head >> 8) as u8 & 0xFC;
        }
        None
    }

    /// Takes back a wish of the device to wake the computer, and forbids new ones.
    fn forbid_waking(&self) {
        const POWER: u32 = 0x01;
        const CONTROL: u8 = 4;
        const MAY_WAKE: u32 = 1 << 8;
        const WISH: u32 = 1 << 15;
        if let Some(at) = self.capability(POWER) {
            let control = self.read(at + CONTROL) & !MAY_WAKE;
            self.write(at + CONTROL, control | WISH);
        }
    }

    /// Forbids the PCI Express link of the device to save power.
    fn keep_link_awake(&self) {
        const EXPRESS: u32 = 0x10;
        const LINK: u8 = 0x10;
        if let Some(at) = self.capability(EXPRESS) {
            // The upper half has bits that writing a 1 deletes.
            self.write(at + LINK, self.read(at + LINK) & 0xFFFC);
        }
    }

    /// Switches the device on if the system before has left it asleep.
    fn wake(&self) {
        const POWER: u32 = 0x01;
        const STATE: u32 = 3;
        let Some(at) = self.capability(POWER).map(|at| at + 4) else {
            return;
        };
        let state = self.read(at);
        if state & STATE == 0 {
            return;
        }
        // Some forget their settings while they wake up.
        let settings = [0x10, 0x14, 0x18, 0x1C, 0x20, 0x24, 0x30, INTERRUPT];
        let saved = settings.map(|place| self.read(place));
        self.write(at, state & 0xFFFF & !STATE);
        // At least 10 ms. Each of these takes about a microsecond.
        for _ in 0..20_000 {
            self.read(at);
        }
        for (place, value) in settings.into_iter().zip(saved) {
            self.write(place, value);
        }
    }

    fn bar(&self, index: u8) -> u32 {
        self.read(BAR0 + index * 4)
    }

    fn port_bar(&self, index: u8) -> u16 {
        (self.bar(index) & 0xFFFC) as u16
    }

    fn irq(&self) -> u8 {
        self.read(INTERRUPT) as u8
    }
}

/// Driver for an Intel network card, and how much memory its registers need.
fn intel_network(product: u32) -> Option<(DeviceKind, usize)> {
    match product {
        0x1029..=0x1034
        | 0x1038..=0x103E
        | 0x1050..=0x1057
        | 0x1059
        | 0x1064..=0x106B
        | 0x1091..=0x1095
        | 0x10FE
        | 0x1209
        | 0x1229
        | 0x2449
        | 0x2459
        | 0x245D
        | 0x27DC => Some((DeviceKind::E100, 0x1000)),
        0x10A7
        | 0x10A9
        | 0x10C9
        | 0x10D6
        | 0x10E6..=0x10E8
        | 0x150A
        | 0x150D..=0x1511
        | 0x1516
        | 0x1518
        | 0x1521..=0x1524
        | 0x1526
        | 0x1527
        | 0x1533..=0x1539
        | 0x1546
        | 0x157B
        | 0x157C
        | 0x1F40
        | 0x1F41
        | 0x1F45 => Some((DeviceKind::Igb, 0x2_0000)),
        // These have 10 Gbit/s and work in another way.
        0x1048
        | 0x10B6
        | 0x10C6..=0x10C8
        | 0x10DB
        | 0x10DD
        | 0x10E1
        | 0x10EC
        | 0x10F1
        | 0x10F4
        | 0x10F7..=0x10FC => None,
        0x1000..=0x10FF
        | 0x1501..=0x1503
        | 0x150C
        | 0x153A
        | 0x153B
        | 0x1559
        | 0x155A
        | 0x156F
        | 0x1570
        | 0x15A0..=0x15A3
        | 0x15B7..=0x15B9
        | 0x15BB..=0x15BE
        | 0x15D6..=0x15D8
        | 0x15DF..=0x15E3
        | 0x15F4
        | 0x15F5
        | 0x15F9..=0x15FC
        | 0x0D4C..=0x0D4F
        | 0x0D53
        | 0x0D55
        | 0x1A1C..=0x1A1F => Some((DeviceKind::E1000, 0x2_0000)),
        _ => None,
    }
}

/// Calls `visit` for every device until it returns `true`.
fn find(mut visit: impl FnMut(&Function) -> bool) {
    for bus in 0..=255u32 {
        for slot in 0..32u32 {
            for function in 0..8u32 {
                let device = Function(1 << 31 | bus << 16 | slot << 11 | function << 8);
                let exists = device.read(0) as u16 != 0xFFFF;
                if exists && visit(&device) {
                    return;
                }
                let several = device.read(HEADER) >> 16 & 0x80 != 0;
                if function == 0 && !(exists && several) {
                    break;
                }
            }
        }
    }
}

/// Writes class, vendor and number of every device.
pub fn describe(out: &mut dyn fmt::Write) -> fmt::Result {
    let mut result = Ok(());
    find(|device| {
        let (class, id) = (device.read(CLASS) >> 8, device.read(0));
        let (vendor, number) = (id & 0xFFFF, id >> 16);
        result = writeln!(out, "pci {class:06x} {vendor:04x}:{number:04x}");
        result.is_err()
    });
    result
}

/// The most of the first memory BAR that a driver from disk gets.
const MOST_MEMORY: u32 = 64 << 20;

/// Intel LPSS Synopsys DesignWare I2C controllers (Bay Trail, Braswell, Skylake/Kaby Lake).
fn is_lpss_i2c(vendor: u32, product: u32) -> bool {
    vendor == INTEL
        && matches!(
            product,
            0x0F41..=0x0F47 | 0x22C1..=0x22C7 | 0x9D60..=0x9D65
        )
}

/// Whether a built-in driver (or the kernel) uses a device of this class and ID.
fn built_in(class: u32, vendor: u32, product: u32) -> bool {
    let known_network = matches!(
        (vendor, product),
        (0x10EC, 0x8136 | 0x8139 | 0x8168 | 0x8169) | (INTEL, 0x1000..=0x10FF | 0x1500..=0x15FF)
    );
    match class >> 8 {
        // Disks, sound, USB.
        0x0101 | 0x0106 | 0x0108 | 0x0401 | 0x0403 | 0x0C03 => true,
        0x0C80 => is_lpss_i2c(vendor, product),
        0x0200 => known_network,
        CARD_READER => true,
        _ if (vendor, product) == RTS5227 => true,
        // Intel graphics copy pictures for the display driver.
        0x0300 | 0x0380 => vendor == INTEL,
        // Bridges belong to the board.
        _ => class >> 16 == 0x06,
    }
}

impl Function {
    /// Size of BAR `index`, found by writing ones. Decoding is off meanwhile.
    fn bar_size(&self, index: u8) -> u32 {
        let offset = BAR0 + index * 4;
        let (old, command) = (self.read(offset), self.read(COMMAND));
        self.command(0, USE_PORTS | USE_MEMORY);
        self.write(offset, 0xFFFF_FFFF);
        let mask = self.read(offset);
        self.write(offset, old);
        self.write16(COMMAND, command as u16);
        let mask = if old & 1 != 0 {
            mask & !3 | 0xFFFF_0000
        } else {
            mask & !0xF
        };
        (!mask).wrapping_add(1)
    }
}

/// A device that no built-in driver uses, with its first memory BAR below 4 GiB and its first
/// two port BARs.
fn other(device: &Function) -> Option<Device> {
    let (class, id) = (device.read(CLASS) >> 8, device.read(0));
    let (vendor, product) = (id & 0xFFFF, id >> 16);
    if built_in(class, vendor, product) || device.read(HEADER) >> 16 & 0x7F != 0 {
        return None;
    }
    let (mut memory, mut ports, mut index) = (None, [PortRange::NONE; Device::PORTS], 0);
    let mut free_ports = ports.iter_mut();
    while index < 6 {
        let bar = device.bar(index);
        let wide = bar & 1 == 0 && bar & 6 == 4;
        if bar & 1 != 0 {
            let size = device.bar_size(index).min(256);
            if let (Some(range), true) = (free_ports.next(), bar & 0xFFFC != 0) {
                *range = PortRange::new(device.port_bar(index), size as u16);
            }
        } else if bar & !0xF != 0 && memory.is_none() {
            let high = if wide { device.bar(index + 1) } else { 0 };
            if high == 0 {
                let size = device.bar_size(index).min(MOST_MEMORY);
                memory = Some((u64::from(bar & !0xF), size as usize));
            }
        }
        index += if wide { 2 } else { 1 };
    }
    let id = PciId {
        address: device.0 & 0x00FF_FF00,
        vendor: vendor as u16,
        product: product as u16,
        class,
    };
    Some(Device {
        kind: DeviceKind::Pci(id),
        ports,
        memory,
        irq: device.irq(),
    })
}

/// Devices for drivers from disk ([`DeviceKind::Pci`]). They stay silent until
/// [`enable_device`].
pub fn other_devices() -> [Option<Device>; OTHER_DEVICES] {
    let mut found = [None; OTHER_DEVICES];
    let mut slots = found.iter_mut();
    find(|device| {
        if let Some(other) = other(device) {
            match slots.next() {
                Some(slot) => *slot = Some(other),
                None => return true,
            }
        }
        false
    });
    found
}

/// Lets the device at this configuration address use its registers, memory and interrupts, for
/// the driver that got it.
pub fn enable_device(address: u32) {
    let device = Function(1 << 31 | address & 0x00FF_FF00);
    device.command(USE_PORTS | USE_MEMORY | BUS_MASTER, NO_INTERRUPTS);
}

/// Decoded PCI Base Address Register (32-bit I/O, 32-bit MMIO, or 64-bit MMIO).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PciBar {
    pub phys: u64,
    pub size: u64,
    /// Bit 0 = I/O space, bit 1 = 64-bit memory BAR, bit 2 = prefetchable (VRAM-friendly).
    pub flags: u32,
}

/// Reads and sizes BAR `index` (`0..=5`) of the PCI function at `address`, including 64-bit BARs
/// above 4 GiB. Returns `None` if `index >= 6`, if `index` is the upper half of a 64-bit BAR, or
/// if the BAR is unimplemented (`size == 0`).
pub fn bar_info(address: u32, index: u8) -> Option<PciBar> {
    if index >= 6 {
        return None;
    }
    let device = Function(1 << 31 | address & 0x00FF_FF00);
    // Reject the upper half of a preceding 64-bit BAR.
    let mut scan = 0u8;
    while scan < index {
        let bar = device.bar(scan);
        let wide = bar & 1 == 0 && bar & 6 == 4;
        if wide && scan + 1 == index {
            return None;
        }
        scan += if wide { 2 } else { 1 };
    }
    let low = device.bar(index);
    if low & 1 != 0 {
        let size = u64::from(device.bar_size(index));
        let phys = u64::from(low & 0xFFFC);
        return (size != 0 && phys != 0).then_some(PciBar {
            phys,
            size,
            flags: 1,
        });
    }
    let wide = low & 6 == 4;
    if wide && index >= 5 {
        return None;
    }
    let prefetch = if low & 8 != 0 { 4 } else { 0 };
    let high = if wide { device.bar(index + 1) } else { 0 };
    let phys = u64::from(low & !0xF) | (u64::from(high) << 32);
    let offset = BAR0 + index * 4;
    let command = device.read(COMMAND);
    device.command(0, USE_PORTS | USE_MEMORY);
    device.write(offset, 0xFFFF_FFFF);
    let mask_low = device.read(offset) & !0xF;
    let mask_high = if wide {
        device.write(offset + 4, 0xFFFF_FFFF);
        let m = device.read(offset + 4);
        device.write(offset + 4, high);
        m
    } else {
        0xFFFF_FFFF
    };
    device.write(offset, low);
    device.write16(COMMAND, command as u16);
    let mask = u64::from(mask_low) | (u64::from(mask_high) << 32);
    let size = (!mask).wrapping_add(1);
    (size != 0 && phys != 0).then_some(PciBar {
        phys,
        size,
        flags: (if wide { 2 } else { 0 }) | prefetch,
    })
}

/// Reads a 32-bit configuration register of the PCI function at `address`.
pub fn read_config(address: u32, offset: u8) -> u32 {
    let device = Function(1 << 31 | address & 0x00FF_FF00);
    device.read(offset & !3)
}

/// Writes a 32-bit configuration register of the PCI function at `address`.
pub fn write_config(address: u32, offset: u8, value: u32) {
    let device = Function(1 << 31 | address & 0x00FF_FF00);
    device.write(offset & !3, value);
}

/// Enables a single PCI Message Signaled Interrupt (MSI) on the PCI function at `address`,
/// targeting `lapic_id` with IDT `vector`. Disables legacy INTx so the device does not fire both.
pub fn enable_msi(address: u32, vector: u8, lapic_id: u8) -> bool {
    const CAP_MSI: u32 = 0x05;
    let device = Function(1 << 31 | address & 0x00FF_FF00);
    let Some(cap) = device.capability(CAP_MSI) else {
        return false;
    };
    let head = device.read(cap);
    let ctrl = (head >> 16) as u16;
    let is_64bit = (ctrl & (1 << 7)) != 0;
    let msg_addr = 0xFEE0_0000u32 | (u32::from(lapic_id) << 12);
    let msg_data = u32::from(vector);
    device.write(cap + 4, msg_addr);
    if is_64bit {
        device.write(cap + 8, 0);
        device.write16(cap + 12, msg_data as u16);
    } else {
        device.write16(cap + 8, msg_data as u16);
    }
    // Single message (bits 6:4 = 0) + MSI enable (bit 0 = 1).
    let new_ctrl = (ctrl & !(0b111 << 4)) | 1;
    device.write16(cap + 2, new_ctrl);
    // Disable legacy INTx now that MSI is active.
    device.command(USE_PORTS | USE_MEMORY | BUS_MASTER | NO_INTERRUPTS, 0);
    true
}

/// The power management of an Intel chipset, in the bridge to the old devices: two registers that
/// also tell why the computer has started.
pub fn intel_power() -> Option<[u32; 2]> {
    const BRIDGE: u32 = 0x0601;
    let mut power = None;
    find(|device| {
        if device.read(CLASS) >> 16 == BRIDGE && device.read(0) & 0xFFFF == INTEL {
            power = Some([0xA0, 0xA4].map(|register| device.read(register)));
        }
        power.is_some()
    });
    power
}

/// Stops devices that work on their own, before the computer is switched off: the code of some
/// BIOSes waits for them or hangs. `map` gives a place for a page of registers.
pub fn stop_devices(map: &dyn Fn(u64) -> Option<usize>) {
    const NETWORK: u32 = 0x02;
    const BRIDGES: u32 = 0x06;
    find(|device| {
        let class = device.read(CLASS) >> 8;
        let registers = || {
            let place = u64::from(device.bar(0) & !0xF);
            let high = if device.bar(0) & 4 != 0 {
                device.bar(1)
            } else {
                0
            };
            let page = map(place & !0xFFF | u64::from(high) << 32)?;
            (place != 0).then_some(page + (place & 0xFFF) as usize)
        };
        match class {
            _ if class >> 8 == HDA => {
                if let Some(at) = registers() {
                    // SAFETY: registers of this device, which no driver uses any more.
                    unsafe { stop_sound(at) };
                }
            }
            UHCI => {
                const LEGACY: u8 = 0xC0;
                let port = device.port_bar(4);
                if port != 0 {
                    // SAFETY: the command register of this device. 0 stops it.
                    unsafe { crate::port::outw(port, 0) };
                }
                // The BIOS no longer looks for a keyboard. The ones only delete events.
                device.write(LEGACY, 0x8F00);
            }
            EHCI => {
                const CONFIGURED: usize = 0x40;
                if let Some(at) = registers() {
                    // SAFETY: registers of this device, which no driver uses any more. The first
                    // byte tells where the commands begin; 0 stops it and gives its ports away.
                    unsafe {
                        let commands = at + usize::from(core::ptr::read_volatile(at as *const u8));
                        core::ptr::write_volatile(commands as *mut u32, 0);
                        core::ptr::write_volatile((commands + CONFIGURED) as *mut u32, 0);
                    }
                }
            }
            _ => {}
        }
        device.forbid_waking();
        // The others are stopped. Some BIOSes still need them, so they may reach the memory.
        if class >> 16 == NETWORK {
            device.command(NO_INTERRUPTS, BUS_MASTER);
        } else if class >> 16 != BRIDGES {
            device.command(NO_INTERRUPTS, 0);
        }
        false
    });
}

/// Stops the sound and then resets the controller and its codecs, which must not happen while they
/// still use the memory.
///
/// # Safety
///
/// `at` must be the registers of a High Definition Audio controller that nobody uses.
unsafe fn stop_sound(at: usize) {
    const STREAMS: usize = 0x00;
    const CONTROL: usize = 0x08;
    const INTERRUPTS: usize = 0x20;
    const COMMANDS: usize = 0x4C;
    const ANSWERS: usize = 0x5C;
    const FIRST_STREAM: usize = 0x80;
    const STREAM: usize = 0x20;
    const RUN: u8 = 1 << 1;
    // SAFETY: guaranteed by the caller. All streams are within the first 4 KiB.
    unsafe {
        let read = |offset: usize| core::ptr::read_volatile((at + offset) as *const u8);
        let write =
            |offset: usize, value| core::ptr::write_volatile((at + offset) as *mut u8, value);
        if read(CONTROL) & 1 != 0 {
            core::ptr::write_volatile((at + INTERRUPTS) as *mut u32, 0);
            let kinds = core::ptr::read_volatile((at + STREAMS) as *const u16);
            let count = (kinds >> 12 & 15) + (kinds >> 8 & 15) + (kinds >> 3 & 31);
            for stream in 0..usize::from(count) {
                let register = FIRST_STREAM + stream * STREAM;
                write(register, read(register) & !RUN);
            }
            write(COMMANDS, 0);
            write(ANSWERS, 0);
            for _ in 0..1000 {
                crate::port::io_wait();
            }
        }
        core::ptr::write_volatile((at + CONTROL) as *mut u32, 0);
    }
}

pub fn disk_controllers(found: &mut DeviceList) {
    find(|device| {
        add(device, found);
        false
    });
}

/// Call after [`disk_controllers`], which silences these devices. Their drivers do not need
/// interrupts.
pub fn sound_controllers() -> DeviceList {
    let mut found = DeviceList::default();
    find(|device| {
        add_sound(device, &mut found);
        false
    });
    found
}

fn add_sound(device: &Function, found: &mut DeviceList) {
    let class = device.read(CLASS) >> 16;
    let vendor = device.read(0) & 0xFFFF;
    let none = [PortRange::NONE; Device::PORTS];
    let (kind, ports, memory) = if class == HDA {
        let address = device.bar(0);
        let high = if address & 4 != 0 { device.bar(1) } else { 0 };
        let address = address & !0xF;
        if address == 0 || high != 0 {
            return;
        }
        let memory = Some((u64::from(address), HDA_BYTES));
        device.command(USE_MEMORY | BUS_MASTER, 0);
        if vendor == INTEL {
            // Normal priority on the bus. Some BIOSes leave another one, which disturbs the sound.
            device.write(0x44, device.read(0x44) & !7);
            // Asks the caches of the CPUs for newer data. The upper half is the status.
            device.write(0x78, device.read(0x78) & 0xFFFF & !(1 << 11));
        }
        (DeviceKind::Hda, none, memory)
    } else if class == AC97 && matches!(vendor, INTEL | AMD | NVIDIA) {
        if vendor == INTEL {
            // Newer chipsets have these ports only if asked.
            device.write(0x40, device.read(0x40) | 1 << 8);
        }
        let (mixer, controller) = (device.port_bar(0), device.port_bar(1));
        if mixer == 0 || controller == 0 {
            return;
        }
        let ports = [
            PortRange::new(mixer, 128),
            PortRange::new(controller, 64),
            PortRange::NONE,
        ];
        device.command(USE_PORTS | BUS_MASTER, 0);
        (DeviceKind::Ac97, ports, None)
    } else {
        return;
    };
    found.add(Device {
        kind,
        ports,
        memory,
        irq: 0,
    });
}

/// All USB controllers.
/// Wired network cards with a driver.
pub fn network_controllers() -> DeviceList {
    const ETHERNET: u32 = 0x0200;
    const REALTEK: u32 = 0x10EC;
    let mut found = DeviceList::default();
    find(|device| {
        if device.read(CLASS) >> 16 != ETHERNET {
            return false;
        }
        let id = device.read(0);
        let (vendor, product) = (id & 0xFFFF, id >> 16);
        device.wake();
        // A memory BAR below 4 GiB.
        let memory = |index: u8, bytes: usize| {
            let low = device.bar(index);
            let high = if low & 4 != 0 {
                device.bar(index + 1)
            } else {
                0
            };
            (low & 1 == 0 && high == 0 && low & !0xF != 0).then(|| (u64::from(low & !0xF), bytes))
        };
        let mut ports = [PortRange::NONE; Device::PORTS];
        let (kind, memory) = match (vendor, product) {
            (REALTEK, 0x8139) => {
                ports[0] = PortRange::new(device.port_bar(0), 256);
                device.command(USE_PORTS | BUS_MASTER, 0);
                (DeviceKind::Rtl8139, None)
            }
            (REALTEK, 0x8136 | 0x8168 | 0x8169) => {
                let Some(registers) = memory(2, 0x100).or_else(|| memory(1, 0x100)) else {
                    return false;
                };
                device.command(USE_MEMORY | BUS_MASTER, 0);
                (DeviceKind::Rtl8169, Some(registers))
            }
            (INTEL, _) => {
                let Some((kind, bytes)) = intel_network(product) else {
                    return false;
                };
                let Some(registers) = memory(0, bytes) else {
                    return false;
                };
                device.command(USE_MEMORY | BUS_MASTER, 0);
                (kind, Some(registers))
            }
            (ATHEROS, 0x1062 | 0x1063) => {
                let Some(registers) = memory(0, 0x2000) else {
                    return false;
                };
                device.command(USE_MEMORY | BUS_MASTER, 0);
                // The card may stop answering in this state.
                device.keep_link_awake();
                let kind = match product {
                    0x1062 => DeviceKind::AtherosFast,
                    _ => DeviceKind::Atheros,
                };
                (kind, Some(registers))
            }
            _ => return false,
        };
        found.add(Device {
            kind,
            ports,
            memory,
            irq: 0,
        });
        false
    });
    found
}

/// Readers for memory cards.
pub fn card_readers() -> DeviceList {
    /// First memory BAR, and how many follow it.
    const SLOTS: u8 = 0x40;
    let mut found = DeviceList::default();
    find(|device| {
        let id = device.read(0);
        let realtek = (id & 0xFFFF, id >> 16) == RTS5227;
        if !realtek && device.read(CLASS) >> 16 != CARD_READER {
            return false;
        }
        device.wake();
        let (kind, first, count, bytes) = if realtek {
            // The link may stop answering while it sleeps.
            device.keep_link_awake();
            (DeviceKind::RealtekReader, 0, 1, 0x1000)
        } else {
            let slots = device.read(SLOTS);
            let (first, count) = ((slots & 7) as u8, (slots >> 4 & 7) as u8 + 1);
            (DeviceKind::CardReader, first, count, 0x100)
        };
        for index in first..(first + count).min(6) {
            let low = device.bar(index);
            let wide = low & 4 != 0 && index < 5;
            let high = if wide { device.bar(index + 1) } else { 0 };
            if low & 1 != 0 || low & !0xF == 0 || high != 0 {
                continue;
            }
            device.command(USE_MEMORY | BUS_MASTER, NO_INTERRUPTS);
            found.add(Device {
                kind,
                ports: [PortRange::NONE; Device::PORTS],
                memory: Some((u64::from(low & !0xF), bytes)),
                irq: 0,
            });
            if wide {
                break;
            }
        }
        false
    });
    found
}

pub fn usb_controllers() -> DeviceList {
    let mut found = DeviceList::default();
    find(|device| {
        add_usb(device, &mut found);
        false
    });
    found
}

fn add_usb(device: &Function, found: &mut DeviceList) {
    let class = device.read(CLASS) >> 8;
    let mut registers = u64::from(device.bar(0) & !0xF);
    if device.bar(0) & 4 != 0 {
        registers |= u64::from(device.bar(1)) << 32;
    }
    let mut ports = [PortRange::NONE; Device::PORTS];
    let (kind, memory) = match class {
        UHCI => {
            // Turns the keyboard emulation of the BIOS off.
            const LEGACY: u8 = 0xC0;
            device.write(LEGACY, device.read(LEGACY) & 0xFFFF_0000 | 0x8F00);
            device.command(USE_PORTS | BUS_MASTER, 0);
            ports[0] = PortRange::new(device.port_bar(4), 32);
            (DeviceKind::Uhci, None)
        }
        OHCI if registers != 0 => {
            device.command(USE_MEMORY | BUS_MASTER, 0);
            (DeviceKind::Ohci, Some((registers, OHCI_BYTES)))
        }
        EHCI if registers != 0 => {
            take_from_bios(device);
            device.command(USE_MEMORY | BUS_MASTER, 0);
            (DeviceKind::Ehci, Some((registers, EHCI_BYTES)))
        }
        XHCI if registers != 0 => {
            if device.read(0) & 0xFFFF == INTEL {
                take_shared_ports(device);
            }
            device.command(USE_MEMORY | BUS_MASTER, 0);
            (DeviceKind::Xhci, Some((registers, XHCI_BYTES)))
        }
        _ if class >> 8 == 0x0C80 && registers != 0 => {
            let id = device.read(0);
            if !is_lpss_i2c(id & 0xFFFF, id >> 16) {
                return;
            }
            device.wake();
            device.command(USE_MEMORY, 0);
            (DeviceKind::I2c, Some((registers, 0x1000)))
        }
        _ => return,
    };
    if class == UHCI && ports[0].start == 0 {
        return;
    }
    found.add(Device {
        kind,
        ports,
        memory,
        irq: 0,
    });
}

/// Some chipsets connect their ports to a slower controller until they are told otherwise.
fn take_shared_ports(device: &Function) {
    const SEVENTH_TO_NINTH_SERIES: [u32; 6] = [0x1E31, 0x8C31, 0x8CB1, 0x8D31, 0x9C31, 0x9CB1];
    if SEVENTH_TO_NINTH_SERIES.contains(&(device.read(0) >> 16)) {
        // Fast ports first, then all others. Each mask tells which ports can change.
        for (ports, mask) in [(0xD8, 0xDC), (0xD0, 0xD4)] {
            device.write(ports, device.read(mask));
        }
    }
}

fn take_from_bios(device: &Function) {
    const BIOS: u32 = 1 << 16;
    const SYSTEM: u32 = 1 << 24;
    let vendor = device.read(0) & 0xFFFF;
    let owner = if matches!(vendor, AMD | ATI) {
        0xA0
    } else {
        0x68
    };
    if device.read(owner) & 0xFF != 1 {
        return;
    }
    device.write(owner, device.read(owner) | SYSTEM);
    // About 100 ms.
    let _ = (0..50_000).any(|_| device.read(owner) & BIOS == 0);
    // The BIOS is no longer called when something changes.
    device.write(owner + 4, 0xE000_0000);
}

/// Graphics of netbooks with Intel Atom.
pub struct IntelGraphics {
    pub registers: u32,
    pub memory: u32,
    /// Bytes of main memory that belong to the graphics.
    pub reserved: u32,
}

pub fn intel_graphics() -> Option<IntelGraphics> {
    // GMA 950 in 945GM and 945GME, GMA 3150 in Atom N4xx.
    const DEVICES: [u32; 4] = [0x27A2_8086, 0x27AE_8086, 0xA011_8086, 0xA012_8086];
    const MIB: [u32; 8] = [0, 1, 4, 8, 16, 32, 48, 64];
    let mut found = None;
    find(|device| {
        if DEVICES.contains(&device.read(0)) {
            let bridge = Function(1 << 31);
            let size = MIB[(bridge.read(0x50) >> 20 & 7) as usize] << 20;
            found = Some(IntelGraphics {
                registers: device.bar(0) & !0xF,
                memory: device.bar(2) & !0xF,
                // The end has the table that describes this memory.
                reserved: size.saturating_sub(512 << 10),
            });
        }
        found.is_some()
    });
    found.filter(|gma| gma.registers != 0 && gma.memory != 0)
}

/// Graphics in Intel Core processors of the second to the fourth generation.
pub struct IntelHd {
    pub registers: u32,
    pub memory: u32,
    /// Two on Sandy Bridge, three on the others.
    pub planes: u32,
    /// Main memory that belongs to the graphics, and the register with its size.
    pub reserved: core::ops::Range<u32>,
    pub control: u32,
    /// The only generation whose blitter we use until now.
    pub haswell: bool,
    /// The ninth generation (Skylake, Kaby Lake, Coffee Lake, Comet Lake): other planes, and a
    /// table with entries of 64 bits.
    pub gen9: bool,
    /// Offset of display/plane MMIO registers (`0` on Core HD, `0x18_0000` on Bay Trail / Valleyview).
    pub display_base: u32,
}

/// Skylake (`19xx`), Kaby Lake (`59xx`), Coffee Lake (`3E9x`, `3EAx`) and Comet Lake (`9BAx`,
/// `9BCx`).
pub(crate) fn is_gen9(id: u32) -> bool {
    matches!(id & 0xFF00, 0x1900 | 0x5900)
        || matches!(id & 0xFFF0, 0x3E90 | 0x3EA0 | 0x9BA0 | 0x9BC0)
}

/// Size of the graphics memory from the register `GGC` of the eighth generation and later.
pub(crate) fn gen9_reserved(control: u32) -> u32 {
    match control >> 8 & 0xFF {
        size @ 0..=0x40 => size * (32 << 20),
        size @ 0xF0..=0xFE => (size - 0xEF) * (4 << 20),
        _ => 0,
    }
}

pub fn intel_hd() -> Option<IntelHd> {
    const SANDY_BRIDGE: [u32; 7] = [0x102, 0x106, 0x10A, 0x112, 0x116, 0x122, 0x126];
    const IVY_BRIDGE: [u32; 6] = [0x152, 0x156, 0x15A, 0x162, 0x166, 0x16A];
    // Intel Bay Trail / Valleyview Gen7 (Atom Z36xxx/Z37xxx, Pentium N3510–N3540, Celeron N28xx).
    const VALLEYVIEW: [u32; 6] = [0x0F30, 0x0F31, 0x0F32, 0x0F33, 0x0155, 0x0157];
    const VLV_DISPLAY_BASE: u32 = 0x18_0000;
    // Bits of the Haswell numbers: kind of computer, then size and version.
    const HASWELL: [u32; 3] = [0x400, 0xA00, 0xD00];
    const CONTROL: u8 = 0x50;
    const RESERVED: u8 = 0x5C;
    /// The end has data of the adapter itself, at most 1 MiB.
    const OWN: u32 = 2 << 20;
    let mut found = None;
    find(|device| {
        let id = device.read(0);
        if id & 0xFFFF != INTEL || device.read(CLASS) >> 24 != 3 {
            return false;
        }
        let id = id >> 16;
        let haswell = HASWELL.contains(&(id & 0xFF00)) && matches!(id & 0xF0, 0x00 | 0x10 | 0x20);
        let gen9 = is_gen9(id);
        let valleyview = VALLEYVIEW.contains(&id);
        let planes = match id {
            _ if SANDY_BRIDGE.contains(&id) || valleyview => 2,
            _ if IVY_BRIDGE.contains(&id) || haswell || gen9 => 3,
            _ => return false,
        };
        let control = device.read(CONTROL);
        let start = device.read(RESERVED) & 0xFFF0_0000;
        let size = match gen9 {
            true => gen9_reserved(control),
            false => (control >> 3 & 0x1F) * (32 << 20),
        };
        // Only the memory below 4 GiB can be reached this early.
        let low = device.bar(1) == 0 && device.bar(3) == 0 && start.checked_add(size).is_some();
        if low && start != 0 {
            found = Some(IntelHd {
                registers: device.bar(0) & !0xF,
                memory: device.bar(2) & !0xF,
                planes,
                reserved: start..(start + size.saturating_sub(OWN)),
                control,
                haswell,
                gen9,
                display_base: if valleyview { VLV_DISPLAY_BASE } else { 0 },
            });
        }
        true
    });
    found.filter(|hd| hd.registers != 0 && hd.memory != 0)
}

/// Memory of the graphics adapter that QEMU and Bochs emulate.
pub fn bochs_screen() -> Option<u64> {
    const VENDOR_AND_DEVICE: u32 = 0x1111_1234;
    let mut memory = None;
    find(|device| {
        if device.read(0) == VENDOR_AND_DEVICE {
            memory = Some(u64::from(device.bar(0) & !0xF));
        }
        memory.is_some()
    });
    memory
}

/// ICH6 and ICH7 controllers (as in netbooks with Atom N270/N450) only reach the disks on
/// ports that are switched on in their register `PCS`, which some BIOSes leave off in AHCI mode
/// (Linux: `board_ahci_pcs7`).
fn enable_sata_ports(device: &Function) {
    let id = device.read(0);
    let ports = match (id & 0xFFFF, id >> 16) {
        (0x8086, 0x2652 | 0x2653 | 0x27C1 | 0x27C3) => 0x0F,
        // The mobile chips have ports 0 and 2.
        (0x8086, 0x2654 | 0x27C5 | 0x27C6) => 0x05,
        _ => return,
    };
    let value = device.read(0x90);
    let enabled = value | ports << 16;
    if enabled != value {
        device.write(0x90, enabled);
    }
}

fn add(device: &Function, found: &mut DeviceList) {
    let class = device.read(CLASS) >> 8;
    if class == NVME {
        let low = device.bar(0);
        let high = if low & 4 != 0 {
            u64::from(device.bar(1))
        } else {
            0
        };
        let base = u64::from(low & !0xF) | (high << 32);
        if low & 1 == 0 && base != 0 {
            device.wake();
            device.command(USE_MEMORY | BUS_MASTER, NO_INTERRUPTS);
            found.add(Device {
                kind: DeviceKind::Nvme,
                ports: [PortRange::NONE; Device::PORTS],
                memory: Some((base, NVME_BYTES)),
                irq: device.irq(),
            });
        }
        return;
    }
    let registers = device.bar(5) & !0xF;
    if class == AHCI && registers != 0 {
        device.command(USE_MEMORY | BUS_MASTER, NO_INTERRUPTS);
        enable_sata_ports(device);
        found.add(Device {
            kind: DeviceKind::Ahci,
            ports: [PortRange::NONE; Device::PORTS],
            memory: Some((u64::from(registers), AHCI_BYTES)),
            irq: device.irq(),
        });
    } else if class >> 8 == IDE {
        // Bit 7: the controller moves data by itself, with 8 ports for each channel.
        let dma = match class >> 7 & 1 {
            0 => 0,
            _ => device.port_bar(4),
        };
        let master = if dma != 0 { BUS_MASTER } else { 0 };
        device.command(USE_PORTS | master, NO_INTERRUPTS);
        // Bits 0 and 2 tell whether a channel uses PCI resources instead of the classic ones.
        for (channel, command, control, irq) in [(0, 0x1F0, 0x3F6, 14), (1, 0x170, 0x376, 15)] {
            let (command, control, irq) = if class >> (channel * 2) & 1 != 0 {
                let control = device.port_bar(channel * 2 + 1) + 2;
                (device.port_bar(channel * 2), control, device.irq())
            } else {
                (command, control, irq)
            };
            if command != 0 {
                found.add(Device {
                    kind: DeviceKind::Ide,
                    ports: [
                        PortRange::new(command, 8),
                        PortRange::new(control, 1),
                        match dma {
                            0 => PortRange::NONE,
                            _ => PortRange::new(dma + u16::from(channel) * 8, 8),
                        },
                    ],
                    memory: None,
                    irq,
                });
            }
        }
    } else {
        // Nobody would answer its interrupts, and the line may be shared with a disk.
        device.command(NO_INTERRUPTS, 0);
    }
}
