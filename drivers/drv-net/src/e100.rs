//! Intel PRO/100 (8255x), in many laptops and PCs from 1997 to 2006. One unit of the card works
//! through commands in memory, another one through a ring of buffers for received frames.

use core::sync::atomic::{Ordering, fence};

use libdelta::{Result, sleep};

use crate::card::{Card, FRAME, Mmio, Page};

const STATUS: usize = 0x00;
const COMMAND: usize = 0x02;
const NO_INTERRUPTS: usize = 0x03;
const POINTER: usize = 0x04;
const PORT: usize = 0x08;
const EEPROM: usize = 0x0E;
const MDI: usize = 0x10;

// Orders for the command unit and the receive unit.
const START_COMMANDS: u8 = 0x10;
const COMMAND_BASE: u8 = 0x60;
const START_RECEIVE: u8 = 0x01;
const RECEIVE_BASE: u8 = 0x06;

const COMMAND_STATE: u8 = 0xC0;
const RECEIVE_STATE: u8 = 0x3C;
const RECEIVE_READY: u8 = 4 << 2;

const CLOCK: u16 = 1;
const SELECT: u16 = 2;
const DATA_IN: u16 = 4;
const DATA_OUT: u16 = 8;

const MDI_READ: u32 = 2 << 26;
const MDI_READY: u32 = 1 << 28;

// Commands in memory: the lower half of the first word has the state.
const DONE: u32 = 1 << 15;
const LAST: u32 = 1 << 31;
const SET_ADDRESS: u32 = 1 << 16;
const CONFIGURE: u32 = 2 << 16;
const SEND: u32 = 4 << 16;
/// The frame follows the command.
const NO_LIST: u32 = u32::MAX;
const WHOLE_FRAME: u32 = 1 << 15;
const DATA: usize = 16;

/// Mostly the values that the manual recommends: short frames are filled up, the checksum is cut
/// off, frames to all are received.
const SETTINGS: [u8; 22] = [
    22, 8, 0, 0, 0, 0, 0x32, 0x03, 0x01, 0, 0x2E, 0, 0x60, 0, 0xF2, 0x48, 0, 0x40, 0xF2, 0x80,
    0x3F, 0x05,
];

const RECEIVED: usize = 32;
/// Two buffers per page, each with its header.
const BUFFER: usize = 2048;

pub struct E100 {
    io: Mmio,
    mac: [u8; 6],
    phy: u32,
    /// The only command at a time.
    command: Page,
    buffers: [Page; RECEIVED / 2],
    next_received: usize,
}

impl E100 {
    pub fn new(registers: usize) -> Result<Self> {
        let io = Mmio(registers);
        io.write32(PORT, 0);
        sleep(1);
        io.write8(NO_INTERRUPTS, 1);
        let mut card = Self {
            io,
            mac: [0; 6],
            phy: 1,
            command: Page::new()?,
            buffers: [Page::new()?; RECEIVED / 2],
            next_received: 0,
        };
        for page in &mut card.buffers {
            *page = Page::new()?;
        }
        let bits = card.eeprom_bits();
        for word in 0..3 {
            let [low, high] = card.eeprom(word, bits).to_le_bytes();
            card.mac[2 * word as usize] = low;
            card.mac[2 * word as usize + 1] = high;
        }
        let answers = |phy: &u32| !matches!(card.mdi(*phy, 1), 0 | 0xFFFF);
        card.phy = (1..32).chain([0]).find(answers).unwrap_or(1);

        card.order(COMMAND_BASE, 0);
        card.order(RECEIVE_BASE, 0);
        card.command.copy_in(8, &SETTINGS);
        card.run(CONFIGURE);
        card.command.copy_in(8, &card.mac);
        card.run(SET_ADDRESS);

        for i in 0..RECEIVED {
            let (page, at) = card.buffer(i);
            let (next, next_at) = card.buffer((i + 1) % RECEIVED);
            page.write32(at + 4, next.phys as u32 + next_at as u32);
            page.write32(at + 8, u32::MAX);
            card.give_back(i);
        }
        card.receive_from(0);
        Ok(card)
    }

    fn buffer(&self, i: usize) -> (Page, usize) {
        (self.buffers[i / 2], i % 2 * BUFFER)
    }

    /// The card stops after this buffer, which is the last free one, and goes on after the one
    /// before it.
    fn give_back(&self, i: usize) {
        let (page, at) = self.buffer(i);
        page.write32(at + 12, (FRAME as u32) << 16);
        page.write32(at, LAST);
        fence(Ordering::SeqCst);
        let (before, at) = self.buffer((i + RECEIVED - 1) % RECEIVED);
        if before.read32(at) & DONE == 0 {
            before.write32(at, 0);
        }
    }

    fn receive_from(&self, i: usize) {
        let (page, at) = self.buffer(i);
        self.order(START_RECEIVE, page.phys as u32 + at as u32);
    }

    fn order(&self, order: u8, pointer: u32) {
        self.wait_for_order();
        self.io.write32(POINTER, pointer);
        self.io.write8(COMMAND, order);
        self.wait_for_order();
    }

    fn wait_for_order(&self) {
        // It has taken the last one.
        let _ = (0..100_000).any(|_| self.io.read8(COMMAND) == 0);
    }

    /// Waits for the last command.
    fn finish(&self) {
        let _ = (0..100_000).any(|_| self.io.read8(STATUS) & COMMAND_STATE == 0);
    }

    /// Runs the command in memory, and waits for it.
    fn run(&self, command: u32) {
        self.start(command);
        let _ = (0..100_000).any(|_| self.command.read32(0) & DONE != 0);
        self.finish();
    }

    fn start(&self, command: u32) {
        self.command.write32(4, 0);
        self.command.write32(0, LAST | command);
        fence(Ordering::SeqCst);
        self.order(START_COMMANDS, self.command.phys as u32);
    }

    /// Moves one bit to the EEPROM and one back.
    fn eeprom_bit(&self, bit: bool) -> bool {
        let data = SELECT | if bit { DATA_IN } else { 0 };
        for value in [data, data | CLOCK] {
            self.io.write16(EEPROM, value);
            self.pause();
        }
        let answer = self.io.read16(EEPROM) & DATA_OUT != 0;
        self.io.write16(EEPROM, data);
        self.pause();
        answer
    }

    /// A few microseconds.
    fn pause(&self) {
        for _ in 0..8 {
            self.io.read16(EEPROM);
        }
    }

    fn eeprom_start(&self) {
        self.io.write16(EEPROM, SELECT);
        self.pause();
        // The order to read.
        for bit in [true, true, false] {
            self.eeprom_bit(bit);
        }
    }

    /// Bits of an address. The EEPROM answers 0 after the last one.
    fn eeprom_bits(&self) -> u32 {
        self.eeprom_start();
        let bits = (1..=8).find(|_| !self.eeprom_bit(false)).unwrap_or(6);
        for _ in 0..16 {
            self.eeprom_bit(false);
        }
        self.io.write16(EEPROM, 0);
        self.pause();
        bits
    }

    fn eeprom(&self, word: u32, bits: u32) -> u16 {
        self.eeprom_start();
        for bit in (0..bits).rev() {
            self.eeprom_bit(word >> bit & 1 != 0);
        }
        let value = (0..16).fold(0, |value, _| value << 1 | u16::from(self.eeprom_bit(false)));
        self.io.write16(EEPROM, 0);
        self.pause();
        value
    }

    /// Register of the part that is connected to the cable.
    fn mdi(&self, phy: u32, register: u32) -> u32 {
        self.io.write32(MDI, MDI_READ | phy << 21 | register << 16);
        let mut value = 0;
        let ready = (0..100_000).any(|_| {
            value = self.io.read32(MDI);
            value & MDI_READY != 0
        });
        if ready { value & 0xFFFF } else { 0 }
    }
}

impl Card for E100 {
    fn mac(&self) -> [u8; 6] {
        self.mac
    }

    fn link(&mut self) -> bool {
        // The first answer may be older.
        self.mdi(self.phy, 1);
        self.mdi(self.phy, 1) & 1 << 2 != 0
    }

    fn send(&mut self, frame: &[u8]) {
        self.finish();
        let length = frame.len().min(FRAME);
        self.command.copy_in(DATA, &frame[..length]);
        self.command.write32(8, NO_LIST);
        // It begins to send as soon as it has the whole frame.
        let threshold = 0xE0 << 16;
        self.command
            .write32(12, threshold | WHOLE_FRAME | length as u32);
        self.start(SEND);
    }

    fn receive(&mut self, out: &mut [u8; FRAME]) -> Option<usize> {
        let i = self.next_received;
        let (page, at) = self.buffer(i);
        if page.read32(at) & DONE == 0 {
            // It stops when there is no free buffer.
            if self.io.read8(STATUS) & RECEIVE_STATE != RECEIVE_READY {
                self.receive_from(i);
            }
            return None;
        }
        let length = (page.read32(at + 12) & 0x3FFF) as usize;
        let length = length.min(FRAME);
        page.copy_out(at + DATA, &mut out[..length]);
        self.give_back(i);
        self.next_received = (i + 1) % RECEIVED;
        Some(length)
    }
}
