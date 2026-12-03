//! Finds devices on the PCI bus. Only used while the kernel boots.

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
const INTEL: u32 = 0x8086;
const AMD: u32 = 0x1022;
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

fn add(device: &Function, found: &mut DeviceList) {
    let class = device.read(CLASS) >> 8;
    let registers = device.bar(5) & !0xF;
    if class == AHCI && registers != 0 {
        device.command(USE_MEMORY | BUS_MASTER, NO_INTERRUPTS);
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
