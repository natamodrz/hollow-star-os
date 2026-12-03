//! Finds disk controllers on the PCI bus. Runs once, while the kernel boots.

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
        // SAFETY: only used for the command register, with bits that the driver model relies on.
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

pub fn disk_controllers() -> DeviceList {
    let mut found = DeviceList::default();
    for bus in 0..=255u32 {
        for slot in 0..32u32 {
            for function in 0..8u32 {
                let device = Function(1 << 31 | bus << 16 | slot << 11 | function << 8);
                let exists = device.read(0) as u16 != 0xFFFF;
                if exists {
                    add(&device, &mut found);
                }
                let several = device.read(HEADER) >> 16 & 0x80 != 0;
                if function == 0 && !(exists && several) {
                    break;
                }
            }
        }
    }
    found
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
