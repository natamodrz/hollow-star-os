//! Controllers of AMD, NVIDIA, SiS and other chipsets for low and full speed.

use core::ptr::{read_volatile, write_volatile};

use libdelta::delta_abi::{DmaPageInfo, errno};
use libdelta::{Result, dma_page, sleep};

use crate::host::{Endpoint, Host, MAX_PACKET, Port, SLOTS, Speed, Token, wait};

// Registers.
const CONTROL: usize = 0x04;
const COMMAND: usize = 0x08;
const STATUS: usize = 0x0C;
const DISABLE_INTERRUPTS: usize = 0x14;
const SHARED_PAGE: usize = 0x18;
const COMMANDS: usize = 0x20;
const FRAME_LENGTH: usize = 0x34;
const FRAME: usize = 0x3C;
const PERIODIC_START: usize = 0x40;
const HUB: usize = 0x48;
const HUB_STATUS: usize = 0x50;
const PORT: usize = 0x54;

const OWNED_BY_BIOS: u32 = 1 << 8;
const TAKE_OVER: u32 = 1 << 3;
const RESET: u32 = 1 << 0;
const NEW_COMMAND: u32 = 1 << 1;
/// Works, with the lists for waiting transfers and commands.
const WORK: u32 = 2 << 6 | 1 << 4 | 1 << 2;

const CONNECTED: u32 = 1 << 0;
const PORT_RESET: u32 = 1 << 4;
const PORT_POWER: u32 = 1 << 8;
const LOW_SPEED: u32 = 1 << 9;
const CONNECTION_CHANGED: u32 = 1 << 16;
const RESET_DONE: u32 = 1 << 20;

// The page starts with the part that the controller writes, and then has a queue, a transfer and
// a buffer for each slot.
const QUEUES: usize = 0x100;
const TRANSFERS: usize = 0x200;
/// Marks the end of all queues.
const LAST: usize = 0x300;
const BUFFERS: usize = 0x400;
const _: () = assert!(QUEUES + SLOTS * 16 <= TRANSFERS);
const _: () = assert!(TRANSFERS + SLOTS * 16 <= LAST);
const _: () = assert!(BUFFERS + SLOTS * MAX_PACKET <= 4096);

const SKIP: u32 = 1 << 14;
/// Waiting transfers are tried in each frame with this distance.
const INTERVAL: usize = 8;

pub struct Ohci {
    registers: usize,
    page: DmaPageInfo,
}

impl Ohci {
    pub fn open(registers: usize) -> Result<Self> {
        let page = dma_page()?;
        let host = Self { registers, page };
        if host.read(CONTROL) & OWNED_BY_BIOS != 0 {
            host.write(COMMAND, TAKE_OVER);
            wait(500, || host.read(CONTROL) & OWNED_BY_BIOS == 0);
        }
        host.write(DISABLE_INTERRUPTS, u32::MAX);
        host.write(COMMAND, RESET);
        if !wait(50, || host.read(COMMAND) & RESET == 0) {
            return Err(errno::EIO);
        }
        for slot in 0..SLOTS {
            host.set(queue(slot), SKIP);
            host.set(queue(slot) + 4, host.phys(LAST));
            host.set(queue(slot) + 8, host.phys(LAST));
            let next = if slot > 1 {
                host.phys(queue(slot - 1))
            } else {
                0
            };
            host.set(queue(slot) + 12, next);
        }
        for i in (0..32).step_by(INTERVAL) {
            host.set(i * 4, host.phys(queue(SLOTS - 1)));
        }
        host.write(SHARED_PAGE, host.phys(0));
        host.write(COMMANDS, host.phys(queue(0)));
        host.write(CONTROL, WORK);
        // One millisecond, and the largest packet that fits. The highest bit must change.
        const BITS: u32 = 11_999;
        let changed = !host.read(FRAME_LENGTH) & 1 << 31;
        let largest = (BITS - 210) * 6 / 7;
        host.write(FRAME_LENGTH, changed | largest << 16 | BITS);
        host.write(PERIODIC_START, BITS * 9 / 10);
        const ALL_POWER: u32 = 1 << 16;
        host.write(HUB_STATUS, ALL_POWER);
        for port in 0..host.ports() {
            host.write(port_register(port), PORT_POWER);
        }
        Ok(host)
    }

    fn read(&self, offset: usize) -> u32 {
        // SAFETY: the kernel mapped all registers of the controller.
        unsafe { read_volatile((self.registers + offset) as *const u32) }
    }

    fn write(&self, offset: usize, value: u32) {
        // SAFETY: as above. The controller only gets addresses of its page.
        unsafe { write_volatile((self.registers + offset) as *mut u32, value) };
    }

    fn phys(&self, offset: usize) -> u32 {
        (self.page.phys_addr + offset) as u32
    }

    fn set(&self, offset: usize, value: u32) {
        // SAFETY: all offsets are inside the page.
        unsafe { write_volatile((self.page.user_va + offset) as *mut u32, value) };
    }

    fn get(&self, offset: usize) -> u32 {
        // SAFETY: as above.
        unsafe { read_volatile((self.page.user_va + offset) as *const u32) }
    }
}

fn queue(slot: usize) -> usize {
    QUEUES + slot * 16
}

fn transfer(slot: usize) -> usize {
    TRANSFERS + slot * 16
}

fn port_register(port: u8) -> usize {
    PORT + usize::from(port) * 4
}

impl Host for Ohci {
    fn ports(&self) -> u8 {
        (self.read(HUB) as u8).min(15)
    }

    fn port(&self, port: u8) -> Port {
        let state = self.read(port_register(port));
        if state & CONNECTION_CHANGED != 0 {
            self.write(port_register(port), CONNECTION_CHANGED);
        }
        Port {
            connected: state & CONNECTED != 0,
            changed: state & CONNECTION_CHANGED != 0,
            speed: if state & LOW_SPEED != 0 {
                Speed::Low
            } else {
                Speed::Full
            },
        }
    }

    fn reset(&self, port: u8) {
        let register = port_register(port);
        // Each one takes 10 ms, but devices need 50 ms.
        for _ in 0..5 {
            self.write(register, PORT_RESET);
            wait(50, || self.read(register) & RESET_DONE != 0);
            self.write(register, RESET_DONE);
        }
        sleep(20);
    }

    fn buffer(&self, slot: usize) -> *mut u8 {
        (self.page.user_va + BUFFERS + slot * MAX_PACKET) as *mut u8
    }

    fn start(&mut self, slot: usize, to: &Endpoint, token: Token, toggle: bool, bytes: usize) {
        let token = match token {
            Token::Setup => 0,
            Token::Out => 1,
            Token::In => 2,
        };
        // Also ends the stop after an error.
        self.set(queue(slot) + 8, self.phys(LAST));
        let place = transfer(slot);
        const SHORT_IS_FINE: u32 = 1 << 18;
        const NO_INTERRUPT: u32 = 7 << 21;
        let toggle = 2 << 24 | u32::from(toggle) << 24;
        let flags = SHORT_IS_FINE | token << 19 | NO_INTERRUPT | toggle | 0xF << 28;
        self.set(place, flags);
        let start = self.phys(BUFFERS + slot * MAX_PACKET);
        self.set(place + 4, if bytes > 0 { start } else { 0 });
        self.set(place + 8, self.phys(LAST));
        let last = start + bytes as u32;
        self.set(place + 12, if bytes > 0 { last - 1 } else { 0 });
        let target = u32::from(to.address) | u32::from(to.number) << 7;
        let speed = u32::from(to.speed == Speed::Low) << 13;
        self.set(queue(slot), target | speed | u32::from(to.packet) << 16);
        self.set(queue(slot) + 8, self.phys(place));
        if slot == 0 {
            self.write(COMMAND, NEW_COMMAND);
        }
    }

    fn done(&mut self, slot: usize) -> Option<Result<usize>> {
        // Also makes waiting programs wait for real time.
        self.read(FRAME);
        if self.get(queue(slot) + 8) & !0xF != self.phys(LAST) {
            return None;
        }
        // Lets the controller report finished transfers again.
        const FINISHED: u32 = 1 << 1;
        self.write(STATUS, FINISHED);
        let place = transfer(slot);
        if self.get(place) >> 28 != 0 {
            return Some(Err(errno::EIO));
        }
        // The address of the next byte is 0 when all have been transferred.
        let start = self.phys(BUFFERS + slot * MAX_PACKET);
        let end = match (self.get(place + 4), self.get(place + 12)) {
            (0, 0) => start,
            (0, last) => last + 1,
            (next, _) => next,
        };
        Some(Ok((end - start) as usize))
    }

    fn stop(&mut self, slot: usize) {
        self.set(queue(slot), SKIP);
        sleep(2);
        self.set(queue(slot) + 8, self.phys(LAST));
    }
}
