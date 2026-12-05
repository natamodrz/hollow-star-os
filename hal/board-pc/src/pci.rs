//! Finds devices on the PCI bus. Only used while the kernel boots.

use core::fmt;

use hal_core::{Device, DeviceKind, DeviceList, PortRange};

use crate::port::{inl, outl};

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

const INTEL: u32 = 0x8086;
const AMD: u32 = 0x1022;
const ATI: u32 = 0x1002;
const NVIDIA: u32 = 0x10DE;

const HDA_BYTES: usize = 0x4000;
/// Registers of all 32 ports an AHCI controller can have.
const AHCI_BYTES: usize = 0x1100;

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

    /// Sets command bits. Leaves the status register in the upper half alone.
    fn command(&self, set: u32, clear: u32) {
        self.write(COMMAND, self.read(COMMAND) & 0xFFFF & !clear | set);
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

/// Adds all disk controllers to `found`, and silences all other devices.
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
    let none = [PortRange::NONE; 2];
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
        let ports = [PortRange::new(mixer, 128), PortRange::new(controller, 64)];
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
        let mut ports = [PortRange::NONE; 2];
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
            (INTEL, 0x1000..=0x10FF | 0x1500..=0x15FF) => {
                let Some(registers) = memory(0, 0x2_0000) else {
                    return false;
                };
                device.command(USE_MEMORY | BUS_MASTER, 0);
                (DeviceKind::E1000, Some(registers))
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
    let mut ports = [PortRange::NONE; 2];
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
    let registers = device.bar(5) & !0xF;
    if class == AHCI && registers != 0 {
        device.command(USE_MEMORY | BUS_MASTER, NO_INTERRUPTS);
        enable_sata_ports(device);
        found.add(Device {
            kind: DeviceKind::Ahci,
            ports: [PortRange::NONE; 2],
            memory: Some((u64::from(registers), AHCI_BYTES)),
            irq: device.irq(),
        });
    } else if class >> 8 == IDE {
        device.command(USE_PORTS, NO_INTERRUPTS);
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
                    ports: [PortRange::new(command, 8), PortRange::new(control, 1)],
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
