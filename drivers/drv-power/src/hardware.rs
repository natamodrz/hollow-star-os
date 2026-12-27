//! What the ACPI code may reach: the embedded controller, and memory that belongs to the BIOS.

use core::arch::asm;
use core::ptr::{read_volatile, write_volatile};

use libaml::{EMBEDDED_CONTROLLER, MEMORY, Machine, PORTS};
use libdelta::{map_firmware, println, sleep, uptime_ms};

const DATA: u16 = 0x62;
const COMMAND: u16 = 0x66;
const HAS_DATA: u8 = 1 << 0;
const BUSY: u8 = 1 << 1;
const READ: u8 = 0x80;
const WRITE: u8 = 0x81;
const QUERY: u8 = 0x84;
/// The controller wants to say something.
const EVENT: u8 = 1 << 5;
/// Answer of a port without hardware.
const NO_CONTROLLER: u8 = 0xFF;
/// Ports that ask the BIOS to do something.
const BIOS: core::ops::Range<u64> = 0xB2..0xB4;

const PAGE: u64 = 4096;
/// Answer of hardware that does not exist.
const NOTHING: u8 = 0xFF;

#[derive(Default)]
pub struct Hardware {
    /// Physical addresses of pages and where they are. 0 means that they are forbidden.
    pages: [(u64, usize); 16],
    next: usize,
    /// Writes to the embedded controller and to the ports of the BIOS that were accepted.
    reached: u32,
}

fn input(port: u16) -> u8 {
    let value;
    // SAFETY: the kernel granted these ports. They cannot affect our memory.
    unsafe { asm!("in al, dx", in("dx") port, out("al") value, options(nostack)) };
    value
}

fn output(port: u16, value: u8) {
    // SAFETY: as above.
    unsafe { asm!("out dx, al", in("dx") port, in("al") value, options(nostack)) };
}

fn wait(mask: u8, value: u8) -> Option<()> {
    let start = uptime_ms();
    loop {
        // Usually the controller answers within a fraction of a millisecond.
        if (0..200).any(|_| input(COMMAND) & mask == value) {
            return Some(());
        }
        if uptime_ms() - start > 50 {
            return None;
        }
        sleep(1);
    }
}

/// Reads a byte, or writes `new`.
fn controller(address: u8, new: Option<u8>) -> Option<u8> {
    // An answer that nobody has taken.
    if input(COMMAND) & HAS_DATA != 0 {
        input(DATA);
    }
    wait(BUSY, 0)?;
    output(COMMAND, if new.is_some() { WRITE } else { READ });
    wait(BUSY, 0)?;
    output(DATA, address);
    wait(BUSY, 0)?;
    match new {
        Some(new) => {
            output(DATA, new);
            wait(BUSY, 0)?;
            Some(new)
        }
        None => {
            wait(HAS_DATA, HAS_DATA)?;
            Some(input(DATA))
        }
    }
}

impl Hardware {
    /// What the embedded controller wants to say, such as a key or that the charger is gone. The
    /// code of the BIOS does what is necessary.
    pub fn event(&mut self) -> Option<u8> {
        let state = input(COMMAND);
        if state == NO_CONTROLLER || state & EVENT == 0 {
            return None;
        }
        if state & HAS_DATA != 0 {
            input(DATA);
        }
        wait(BUSY, 0)?;
        output(COMMAND, QUERY);
        wait(BUSY, 0)?;
        wait(HAS_DATA, HAS_DATA)?;
        Some(input(DATA)).filter(|event| *event != 0)
    }

    fn memory(&mut self, address: u64) -> Option<*mut u8> {
        let page = address - address % PAGE;
        let known = self.pages.iter().find(|known| known.0 == page && page != 0);
        let start = match known {
            Some(known) => known.1,
            // There is no room for more pages.
            None if self.next == self.pages.len() => return None,
            None => {
                let start = map_firmware(page, PAGE as usize).unwrap_or(0);
                if start == 0 {
                    println!("[power]  Memory at {page:#x} is not for the BIOS");
                }
                self.pages[self.next] = (page, start);
                self.next += 1;
                start
            }
        };
        (start != 0).then(|| (start + (address - page) as usize) as *mut u8)
    }
}

impl Machine for Hardware {
    fn read(&mut self, space: u8, address: u64) -> u8 {
        match space {
            EMBEDDED_CONTROLLER => controller(address as u8, None).unwrap_or(NOTHING),
            MEMORY => match self.memory(address) {
                // SAFETY: the kernel mapped this page of the BIOS, which no Rust code uses.
                Some(place) => unsafe { read_volatile(place) },
                None => NOTHING,
            },
            PORTS if BIOS.contains(&address) => input(address as u16),
            _ => NOTHING,
        }
    }

    fn write(&mut self, space: u8, address: u64, value: u8) {
        match space {
            EMBEDDED_CONTROLLER => {
                let accepted = controller(address as u8, Some(value)).is_some();
                self.reached += u32::from(accepted);
            }
            MEMORY => {
                if let Some(place) = self.memory(address) {
                    // SAFETY: as in `read`.
                    unsafe { write_volatile(place, value) };
                }
            }
            PORTS if BIOS.contains(&address) => {
                output(address as u16, value);
                self.reached += 1;
            }
            _ => {}
        }
    }

    fn sleep(&mut self, ms: u64) {
        sleep(ms.max(1) as usize);
    }

    fn uptime_ms(&mut self) -> u64 {
        uptime_ms()
    }

    fn reached(&self) -> u32 {
        self.reached
    }
}
