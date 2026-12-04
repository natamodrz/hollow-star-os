//! Controllers for high speed. Most leave their ports to slower controllers beside them. Newer ones
//! serve all ports themselves, with a hub that translates for slower devices.

use core::ptr::{read_volatile, write_volatile};

use libdelta::delta_abi::{DmaPageInfo, errno};
use libdelta::{Result, dma_page, sleep};

use crate::host::{ADDRESSES, Endpoint, Host, MAX_PACKET, Place, Port, SLOTS, Speed, Token, wait};

/// Register that describes the controller.
const STRUCTURE: usize = 0x04;

// Registers that control it.
const COMMAND: usize = 0x00;
const STATUS: usize = 0x04;
const INTERRUPTS: usize = 0x08;
const FRAME: usize = 0x0C;
const UPPER_ADDRESS: usize = 0x10;
const FRAME_LIST: usize = 0x14;
const QUEUE_LIST: usize = 0x18;
const CONFIGURED: usize = 0x40;
const PORT: usize = 0x44;

const RUN: u32 = 1 << 0;
const RESET: u32 = 1 << 1;
const USE_LISTS: u32 = 1 << 4 | 1 << 5;
const HALTED: u32 = 1 << 12;
const LISTS_IN_USE: u32 = 1 << 14 | 1 << 15;

const CONNECTED: u32 = 1 << 0;
const CONNECTION_CHANGED: u32 = 1 << 1;
const ENABLED: u32 = 1 << 2;
const PORT_RESET: u32 = 1 << 8;
const PORT_POWER: u32 = 1 << 12;
/// Bits that are cleared when they are written back.
const PORT_CHANGES: u32 = 1 << 1 | 1 << 3 | 1 << 5;

// The page has a queue, a transfer and a buffer for each slot.
const QUEUE_BYTES: usize = 128;
const TRANSFERS: usize = 0x500;
const TRANSFER_BYTES: usize = 64;
const BUFFERS: usize = 0x800;

// Parts of a queue.
const TARGET: usize = 4;
const TIMES: usize = 8;
const NEXT_TRANSFER: usize = 16;
const NO_OTHER: usize = 20;
const QUEUE_STATE: usize = 24;

const END: u32 = 1;
const QUEUE: u32 = 2;
const ACTIVE: u32 = 1 << 7;
const STOPPED: u32 = 1 << 6;
/// Each waiting transfer is tried once in this many frames.
const INTERVAL: usize = 8;

pub struct Ehci {
    registers: usize,
    page: DmaPageInfo,
    ports: u8,
    speeds: [Speed; ADDRESSES],
    /// Hub and port that translate for slower devices, as queues need them.
    translators: [u32; ADDRESSES],
    /// How much each slot transfers.
    bytes: [usize; SLOTS],
}

impl Ehci {
    /// `None` if the ports now belong to slower controllers.
    pub fn open(start: usize) -> Result<Option<Self>> {
        // SAFETY: the kernel mapped all registers of the controller.
        let (length, structure) = unsafe {
            let structure = read_volatile((start + STRUCTURE) as *const u32);
            (read_volatile(start as *const u32) & 0xFF, structure)
        };
        let mut host = Self {
            registers: start + length as usize,
            page: DmaPageInfo {
                phys_addr: 0,
                user_va: 0,
            },
            ports: (structure & 0xF) as u8,
            speeds: [Speed::High; ADDRESSES],
            translators: [0; ADDRESSES],
            bytes: [0; SLOTS],
        };
        host.write(COMMAND, host.read(COMMAND) & !RUN);
        wait(50, || host.read(STATUS) & HALTED != 0);
        host.write(COMMAND, RESET);
        let ready = wait(250, || host.read(COMMAND) & RESET == 0);
        let slower_controllers = structure >> 12 & 0xF;
        if slower_controllers != 0 {
            // They have got all ports with the reset.
            return Ok(None);
        }
        if !ready {
            return Err(errno::EIO);
        }

        let frames = dma_page()?;
        host.page = dma_page()?;
        for slot in 0..SLOTS {
            // Commands have a list of their own, which is a circle with one queue.
            let next = if slot == 0 { host.phys(0) | QUEUE } else { END };
            host.set(queue(slot), next);
            host.set(queue(slot) + NEXT_TRANSFER, host.phys(transfer(slot)));
            host.set(queue(slot) + NO_OTHER, END);
            // The controller comes back to the same transfer, and waits until it is active again.
            host.set(transfer(slot), host.phys(transfer(slot)));
            host.set(transfer(slot) + 4, END);
        }
        for i in 0..1024 {
            let slot = i % INTERVAL + 1;
            let place = (frames.user_va as *mut u32).wrapping_add(i);
            // SAFETY: inside the page of the frame list.
            unsafe { write_volatile(place, host.phys(queue(slot)) | QUEUE) };
        }
        host.write(INTERRUPTS, 0);
        host.write(UPPER_ADDRESS, 0);
        host.write(FRAME_LIST, frames.phys_addr as u32);
        host.write(QUEUE_LIST, host.phys(queue(0)));
        host.write(COMMAND, host.read(COMMAND) | RUN | USE_LISTS);
        wait(50, || host.read(STATUS) & HALTED == 0);
        host.write(CONFIGURED, 1);
        for port in 0..host.ports {
            host.set_port(port, PORT_POWER, 0);
        }
        Ok(Some(host))
    }

    fn read(&self, offset: usize) -> u32 {
        // SAFETY: the kernel mapped all registers of the controller.
        unsafe { read_volatile((self.registers + offset) as *const u32) }
    }

    fn write(&self, offset: usize, value: u32) {
        // SAFETY: as above. The controller only gets addresses of its pages.
        unsafe { write_volatile((self.registers + offset) as *mut u32, value) };
    }

    fn set_port(&self, port: u8, set: u32, clear: u32) {
        let register = port_register(port);
        let keep = self.read(register) & !PORT_CHANGES & !clear;
        self.write(register, keep | set);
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

    /// Calls `change` while the controller does not use the queues, and remembers nothing of them.
    fn change(&self, change: impl Fn()) {
        self.write(COMMAND, self.read(COMMAND) & !USE_LISTS);
        wait(20, || self.read(STATUS) & LISTS_IN_USE == 0);
        change();
        self.write(COMMAND, self.read(COMMAND) | USE_LISTS);
        wait(20, || self.read(STATUS) & LISTS_IN_USE == LISTS_IN_USE);
    }

    /// Tells the queue of a slot whom it talks to.
    fn set_target(&self, slot: usize, to: &Endpoint) {
        const TOGGLE_IN_TRANSFER: u32 = 1 << 14;
        const FIRST_IN_LIST: u32 = 1 << 15;
        const SLOW_COMMANDS: u32 = 1 << 27;
        const ONE_PER_TURN: u32 = 1 << 30;
        let (speed, packet) = match to.speed {
            Speed::Full => (0, to.packet),
            Speed::Low => (1, to.packet),
            // Commands always use this size.
            Speed::High if to.number == 0 => (2, MAX_PACKET as u8),
            Speed::High => (2, to.packet),
        };
        let mut target = u32::from(to.address) | u32::from(to.number) << 8 | speed << 12;
        target |= TOGGLE_IN_TRANSFER | u32::from(packet) << 16;
        let mut times = ONE_PER_TURN | self.translators[usize::from(to.address)];
        if slot == 0 {
            target |= FIRST_IN_LIST;
            if to.speed != Speed::High {
                target |= SLOW_COMMANDS;
            }
        } else {
            // Parts of a frame for the question, and for the answer of a translator.
            times |= 0x01;
            if to.speed != Speed::High {
                times |= 0x1C << 8;
            }
        }
        let place = queue(slot);
        if (self.get(place + TARGET), self.get(place + TIMES)) != (target, times) {
            self.change(|| {
                self.set(place + TARGET, target);
                self.set(place + TIMES, times);
            });
        }
    }
}

fn queue(slot: usize) -> usize {
    slot * QUEUE_BYTES
}

fn transfer(slot: usize) -> usize {
    TRANSFERS + slot * TRANSFER_BYTES
}

fn port_register(port: u8) -> usize {
    PORT + usize::from(port) * 4
}

impl Host for Ehci {
    fn ports(&self) -> u8 {
        self.ports
    }

    fn port(&self, port: u8) -> Port {
        let state = self.read(port_register(port));
        if state & CONNECTION_CHANGED != 0 {
            self.set_port(port, CONNECTION_CHANGED, 0);
        }
        Port {
            connected: state & CONNECTED != 0,
            changed: state & CONNECTION_CHANGED != 0,
            // Only fast devices can be enabled.
            speed: if state & ENABLED != 0 {
                Speed::High
            } else {
                Speed::Full
            },
        }
    }

    fn reset(&self, port: u8) {
        self.set_port(port, PORT_RESET, ENABLED);
        sleep(60);
        self.set_port(port, 0, PORT_RESET);
        wait(10, || self.read(port_register(port)) & PORT_RESET == 0);
        sleep(20);
    }

    fn prepare(&mut self, address: u8, (hub, port): Place, speed: Speed) -> Result<()> {
        let parent = usize::from(hub);
        let translator = match (speed, self.speeds[parent]) {
            (Speed::High, _) => 0,
            (_, Speed::High) if hub != 0 => u32::from(hub) << 16 | u32::from(port) << 23,
            _ => self.translators[parent],
        };
        self.speeds[usize::from(address)] = speed;
        self.translators[usize::from(address)] = translator;
        // The device answers to address 0 first.
        self.translators[0] = translator;
        Ok(())
    }

    fn buffer(&self, slot: usize) -> *mut u8 {
        (self.page.user_va + BUFFERS + slot * MAX_PACKET) as *mut u8
    }

    fn start(&mut self, slot: usize, to: &Endpoint, token: Token, toggle: bool, bytes: usize) {
        self.set_target(slot, to);
        let token = match token {
            Token::Out => 0,
            Token::In => 1,
            Token::Setup => 2,
        };
        let place = queue(slot);
        if self.get(place + QUEUE_STATE) & STOPPED != 0 {
            // After an error, the queue waits for this.
            self.set(place + NEXT_TRANSFER, self.phys(transfer(slot)));
            self.set(place + QUEUE_STATE, 0);
        }
        self.bytes[slot] = bytes;
        let place = transfer(slot);
        self.set(place + 12, self.phys(BUFFERS + slot * MAX_PACKET));
        const THREE_TRIES: u32 = 3 << 10;
        let toggle = u32::from(toggle) << 31;
        let flags = token << 8 | THREE_TRIES | (bytes as u32) << 16 | toggle;
        self.set(place + 8, flags | ACTIVE);
    }

    fn done(&mut self, slot: usize) -> Option<Result<usize>> {
        // Also makes waiting programs wait for real time.
        self.read(FRAME);
        let state = self.get(transfer(slot) + 8);
        if state & ACTIVE != 0 {
            None
        } else if state & STOPPED != 0 {
            Some(Err(errno::EIO))
        } else {
            let missing = (state >> 16 & 0x7FFF) as usize;
            Some(Ok(self.bytes[slot].saturating_sub(missing)))
        }
    }

    fn stop(&mut self, slot: usize) {
        self.change(|| {
            // The queue has a copy of the transfer.
            self.set(transfer(slot) + 8, 0);
            self.set(queue(slot) + QUEUE_STATE, STOPPED);
        });
    }
}
