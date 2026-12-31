//! Controllers of Intel and VIA chipsets for low and full speed.

use core::ptr::{read_volatile, write_volatile};

use libdelta::delta_abi::{DmaPageInfo, errno};
use libdelta::io::Ports;
use libdelta::{Result, dma_page, sleep};

use crate::host::{Endpoint, Host, MAX_PACKET, Port, SLOTS, Speed, Token, wait};

// Registers.
const COMMAND: u16 = 0x00;
const INTERRUPTS: u16 = 0x04;
const FRAME: u16 = 0x06;
const FRAME_LIST: u16 = 0x08;
const PORT: u16 = 0x10;

const RUN: u16 = 1 << 0;
const RESET: u16 = 1 << 1;
const CONFIGURED: u16 = 1 << 6;
const PACKETS_OF_64: u16 = 1 << 7;

const CONNECTED: u16 = 1 << 0;
const CONNECTION_CHANGED: u16 = 1 << 1;
const ENABLED: u16 = 1 << 2;
const ENABLED_CHANGED: u16 = 1 << 3;
const LOW_SPEED: u16 = 1 << 8;
const PORT_RESET: u16 = 1 << 9;

// The page has a queue, a transfer and a buffer for each slot.
const TRANSFERS: usize = 0x100;
const BUFFERS: usize = 0x400;
const _: () = assert!(SLOTS * 16 <= TRANSFERS);
const _: () = assert!(TRANSFERS + SLOTS * 32 <= BUFFERS);
const _: () = assert!(BUFFERS + SLOTS * MAX_PACKET <= 4096);

const END: u32 = 1;
const QUEUE: u32 = 2;
const ACTIVE: u32 = 1 << 23;
const STOPPED: u32 = 1 << 22;
/// Waiting transfers are tried in each frame with this distance.
const INTERVAL: usize = 8;

pub struct Uhci {
    io: Ports,
    page: DmaPageInfo,
}

impl Uhci {
    pub fn open(ports: usize) -> Result<Self> {
        let (frames, page) = (dma_page()?, dma_page()?);
        let host = Self {
            io: Ports(ports as u16),
            page,
        };
        host.io.write_16(COMMAND, RESET);
        if !wait(50, || host.io.read_16(COMMAND) & RESET == 0) {
            return Err(errno::EIO);
        }
        for slot in 0..SLOTS {
            let next = match slot {
                0 => END,
                _ => host.phys(queue(slot - 1)) | QUEUE,
            };
            host.set(queue(slot), next);
            host.set(queue(slot) + 4, END);
        }
        for i in 0..1024 {
            let first = if i % INTERVAL == 0 { SLOTS - 1 } else { 0 };
            let place = (frames.user_va as *mut u32).wrapping_add(i);
            // SAFETY: inside the page of the frame list.
            unsafe { write_volatile(place, host.phys(queue(first)) | QUEUE) };
        }
        host.io.write_16(INTERRUPTS, 0);
        host.io.write_16(FRAME, 0);
        host.io.write_32(FRAME_LIST, frames.phys_addr as u32);
        host.io.write_16(COMMAND, RUN | CONFIGURED | PACKETS_OF_64);
        Ok(host)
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
    slot * 16
}

fn transfer(slot: usize) -> usize {
    TRANSFERS + slot * 32
}

impl Host for Uhci {
    fn ports(&self) -> u8 {
        2
    }

    fn port(&self, port: u8) -> Port {
        let register = PORT + u16::from(port) * 2;
        let state = self.io.read_16(register);
        if state & CONNECTION_CHANGED != 0 {
            self.io
                .write_16(register, state & ENABLED | CONNECTION_CHANGED);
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
        let register = PORT + u16::from(port) * 2;
        self.io.write_16(register, PORT_RESET);
        sleep(60);
        self.io.write_16(register, 0);
        // The port needs a few microseconds.
        for _ in 0..20 {
            self.io.read_16(register);
        }
        self.io
            .write_16(register, ENABLED | ENABLED_CHANGED | CONNECTION_CHANGED);
        sleep(20);
    }

    fn buffer(&self, slot: usize) -> *mut u8 {
        (self.page.user_va + BUFFERS + slot * MAX_PACKET) as *mut u8
    }

    fn start(&mut self, slot: usize, to: &Endpoint, token: Token, toggle: bool, bytes: usize) {
        let token = match token {
            Token::Setup => 0x2D,
            Token::Out => 0xE1,
            Token::In => 0x69,
        };
        let target = u32::from(to.address) << 8 | u32::from(to.number) << 15;
        let length = (bytes as u32).wrapping_sub(1) << 21;
        let place = transfer(slot);
        self.set(queue(slot) + 4, END);
        self.set(place, END);
        self.set(place + 8, token | target | u32::from(toggle) << 19 | length);
        self.set(place + 12, self.phys(BUFFERS + slot * MAX_PACKET));
        const THREE_TRIES: u32 = 3 << 27;
        let speed = u32::from(to.speed == Speed::Low) << 26;
        self.set(place + 4, ACTIVE | THREE_TRIES | speed);
        self.set(queue(slot) + 4, self.phys(place));
    }

    fn done(&mut self, slot: usize) -> Option<Result<usize>> {
        // Also makes waiting programs wait for real time.
        self.io.read_16(FRAME);
        let state = self.get(transfer(slot) + 4);
        if state & ACTIVE != 0 {
            None
        } else if state & STOPPED != 0 {
            Some(Err(errno::EIO))
        } else {
            Some(Ok((state.wrapping_add(1) & 0x7FF) as usize))
        }
    }

    fn hurry(&mut self, on: bool) {
        // The controller then comes back to commands until the end of each frame.
        let next = if on { self.phys(queue(0)) | QUEUE } else { END };
        self.set(queue(0), next);
    }

    fn stop(&mut self, slot: usize) {
        self.set(queue(slot) + 4, END);
        sleep(2);
        self.set(transfer(slot) + 4, 0);
    }
}
