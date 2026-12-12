//! Realtek RTS5227, a card reader on PCI Express with registers of its own, as in the ThinkPad
//! L540. It reads lists of commands from memory, and the data goes there without the CPU.
//!
//! The registers and the order in which they are written are known from the driver `rtsx` of
//! OpenBSD, which has this notice:
//!
//! Copyright (c) 2006 Uwe Stuehler <uwe@openbsd.org>
//! Copyright (c) 2012 Stefan Sperling <stsp@openbsd.org>
//!
//! Permission to use, copy, modify, and distribute this software for any purpose with or without
//! fee is hereby granted, provided that the above copyright notice and this permission notice
//! appear in all copies.
//!
//! THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS
//! SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE
//! AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
//! WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT,
//! NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
//! PERFORMANCE OF THIS SOFTWARE.

use core::ptr::{copy_nonoverlapping, read_volatile, write_volatile};
use core::sync::atomic::{Ordering, fence};

use libdelta::delta_abi::{DmaPageInfo, errno};
use libdelta::{Result, dma_page, sleep};

use crate::card::{Answer, Command, Host, MOST_BYTES};
use crate::{Registers, wait};

// Registers in memory.
const LIST: usize = 0x00;
const LIST_CONTROL: usize = 0x04;
const DATA: usize = 0x08;
const DATA_CONTROL: usize = 0x0C;
/// Reaches the registers inside the chip.
const INSIDE: usize = 0x10;
const EVENTS: usize = 0x14;
const EVENTS_SHOWN: usize = 0x18;

const BUSY: u32 = 1 << 31;
const WRITE: u32 = 1 << 30;
const START: u32 = 1 << 31;
const ANSWER_ITSELF: u32 = 1 << 30;
const STOP: u32 = 1 << 28;
const TO_MEMORY: u32 = 1 << 29;
/// The address is that of a table with the places of the data.
const TABLE: u32 = 2 << 26;

const DONE: u32 = 1 << 29;
const FAILED: u32 = 1 << 28;
const CHANGED: u32 = 1 << 25;
const PROTECTED: u32 = 1 << 19;
const INSERTED: u32 = 1 << 16;

// Registers inside the chip.
const POWER_DOWN: u16 = 0xFC00;
const CLOCK_CONTROL: u16 = 0xFC02;
const CLOCK_DIVISOR: u16 = 0xFC03;
const CLOCK_FACTOR: u16 = 0xFC0F;
const SPREAD_1: u16 = 0xFC11;
const SPREAD_2: u16 = 0xFC12;
const OSCILLATOR: u16 = 0xFC14;
const CLOCK_SOURCE: u16 = 0xFC2E;
const CARD_POWER: u16 = 0xFD50;
const SHARED_PINS: u16 = 0xFD52;
const CARD_STOP: u16 = 0xFD54;
const OUTPUT: u16 = 0xFD55;
const DATA_SOURCE: u16 = 0xFD5B;
const CARD_KIND: u16 = 0xFD5C;
const PULLS: [u16; 3] = [0xFD60, 0xFD61, 0xFD62];
const CARD_CLOCK: u16 = 0xFD69;
const SD_MODE: u16 = 0xFDA0;
const SD_ANSWER: u16 = 0xFDA1;
const SD_LINES: u16 = 0xFDA5;
const SAMPLE_POINT: u16 = 0xFDA7;
const PUSH_POINT: u16 = 0xFDA8;
/// The command and its argument, and later the answer.
const SD_COMMAND: u16 = 0xFDA9;
const BLOCK_BYTES: u16 = 0xFDAF;
const BLOCK_COUNT: u16 = 0xFDB1;
const TRANSFER: u16 = 0xFDB3;
const IRQ_STATE: u16 = 0xFE21;
const DMA_COUNT: u16 = 0xFE28;
const DMA_CONTROL: u16 = 0xFE2C;
const RING: u16 = 0xFE34;
const PHY: u16 = 0xFE3C;
const CLOCK_REQUEST: u16 = 0xFE49;
const LINK_STATE: u16 = 0xFE5B;
const RESET_WIDTH: u16 = 0xFE5C;
const DRIVE: u16 = 0xFE5E;
const SLEEP_STATE: u16 = 0xFE60;
const EVENT_MODE: u16 = 0xFE72;
const POWER_GATE: u16 = 0xFE75;
const REGULATOR: u16 = 0xFE78;
/// Where long answers are.
const LONG_ANSWER: u16 = 0xFA00;

const PAGE: usize = 4096;
const PAGES: usize = MOST_BYTES / PAGE;
const COMMAND_MS: u64 = 1000;
const DATA_MS: u64 = 5000;

/// Commands for the chip, which replaces them with what it has read.
struct List {
    page: DmaPageInfo,
    count: usize,
}

impl List {
    fn add(&mut self, kind: u32, register: u16, mask: u8, value: u8) {
        assert!(self.count < PAGE / 4);
        let place = u32::from(register & 0x3FFF) << 16;
        let command = kind << 30 | place | u32::from(mask) << 8 | u32::from(value);
        // SAFETY: inside the page, which only the chip and we use.
        unsafe { write_volatile((self.page.user_va as *mut u32).add(self.count), command) };
        self.count += 1;
    }

    fn read(&mut self, register: u16) {
        self.add(0, register, 0, 0);
    }

    fn write(&mut self, register: u16, value: u8) {
        self.add(1, register, 0xFF, value);
    }

    fn change(&mut self, register: u16, mask: u8, value: u8) {
        self.add(1, register, mask, value);
    }

    /// Goes on when these bits have this value.
    fn check(&mut self, register: u16, mask: u8, value: u8) {
        self.add(2, register, mask, value);
    }

    /// What the chip has read and checked, one byte each.
    fn result(&self, index: usize) -> u32 {
        assert!(index < PAGE);
        // SAFETY: as above.
        u32::from(unsafe { read_volatile((self.page.user_va as *const u8).add(index)) })
    }
}

pub struct Realtek {
    registers: Registers,
    list: List,
    /// Tells the chip where `buffer` is.
    table: DmaPageInfo,
    buffer: [DmaPageInfo; PAGES],
}

impl Realtek {
    pub fn open(registers: Registers) -> Result<Self> {
        let mut buffer = [DmaPageInfo {
            phys_addr: 0,
            user_va: 0,
        }; PAGES];
        for page in &mut buffer {
            *page = dma_page()?;
        }
        let reader = Self {
            registers,
            list: List {
                page: dma_page()?,
                count: 0,
            },
            table: dma_page()?,
            buffer,
        };
        // All addresses must fit into 32 bits.
        let others = [&reader.table, &reader.list.page];
        let far = |page: &DmaPageInfo| u32::try_from(page.phys_addr).is_err();
        if reader.buffer.iter().any(far) || others.into_iter().any(far) {
            return Err(errno::ENOMEM);
        }
        reader.prepare()?;
        Ok(reader)
    }

    /// Changes the bits in `mask` of a register inside the chip.
    fn change(&self, register: u16, mask: u8, value: u8) -> Result<()> {
        let place = u32::from(register & 0x3FFF) << 16;
        let request = BUSY | WRITE | place | u32::from(mask) << 8 | u32::from(value);
        self.registers.write(INSIDE, request);
        wait(20, || {
            (self.registers.read(INSIDE) & BUSY == 0).then_some(())
        })
    }

    fn set(&self, register: u16, bits: u8) -> Result<()> {
        self.change(register, bits, 0xFF)
    }

    fn clear(&self, register: u16, bits: u8) -> Result<()> {
        self.change(register, bits, 0)
    }

    fn put(&self, register: u16, value: u8) -> Result<()> {
        self.change(register, 0xFF, value)
    }

    fn get(&self, register: u16) -> Result<u8> {
        let request = BUSY | u32::from(register & 0x3FFF) << 16;
        self.registers.write(INSIDE, request);
        wait(20, || {
            let value = self.registers.read(INSIDE);
            (value & BUSY == 0).then_some(value as u8)
        })
    }

    /// Gives all registers the values that they need for any card.
    fn prepare(&self) -> Result<()> {
        // Events vanish when they are written.
        self.clear(EVENT_MODE, 0x02)?;
        self.forget_events();
        // They are only shown if they are switched on. Interrupts are off in the configuration.
        self.registers.write(EVENTS_SHOWN, DONE | FAILED | CHANGED);
        self.clear(POWER_DOWN, 0x01)?;
        sleep(1);
        // Register 0 of the connection to the computer.
        self.put(PHY + 1, 0x42)?;
        self.put(PHY + 2, 0xBA)?;
        self.put(PHY + 3, 0x00)?;
        self.put(PHY, 0x81)?;
        wait(100, || match self.get(PHY) {
            Ok(value) => (value & 0x80 == 0).then_some(Ok(())),
            Err(code) => Some(Err(code)),
        })??;
        self.set(CLOCK_DIVISOR, 0x07)?;
        self.clear(SLEEP_STATE, 0x03)?;
        self.clear(CARD_CLOCK, 0x1E)?;
        self.clear(LINK_STATE, 0x0E)?;
        self.put(DRIVE, 0x01)?;
        self.put(SPREAD_1, 0x50)?;
        self.put(SPREAD_2, 0x12)?;
        self.set(LINK_STATE, 0x10)?;
        self.set(IRQ_STATE, 0x20)?;
        self.put(RESET_WIDTH, 0x80)?;
        self.clear(OSCILLATOR, 0x01)?;
        self.set(CLOCK_REQUEST, 0x08)?;
        self.change(REGULATOR, 0x03, 0x01)
    }

    fn forget_events(&self) {
        let events = self.registers.read(EVENTS);
        self.registers.write(EVENTS, events);
    }

    fn off(&self) -> Result<()> {
        self.clear(CARD_CLOCK, 0x1E)?;
        self.set(SD_LINES, 0x40)?;
        self.clear(OUTPUT, 0x0E)?;
        self.clear(POWER_GATE, 0x06)?;
        self.set(CARD_POWER, 0x03)?;
        self.clear(CARD_POWER, 0x10)?;
        for (register, value) in PULLS.into_iter().zip([0x55, 0x55, 0xD5]) {
            self.put(register, value)?;
        }
        Ok(())
    }

    /// Starts the list of commands.
    fn start(&self) {
        self.forget_events();
        // The chip must see the whole list.
        fence(Ordering::SeqCst);
        self.registers.write(LIST, self.list.page.phys_addr as u32);
        let bytes = self.list.count as u32 * 4;
        self.registers
            .write(LIST_CONTROL, bytes | START | ANSWER_ITSELF);
    }

    fn finish(&self, limit_ms: u64) -> Result<()> {
        wait(limit_ms, || {
            let events = self.registers.read(EVENTS);
            if events == u32::MAX || events & FAILED != 0 || events & INSERTED == 0 {
                return Some(Err(errno::EIO));
            }
            (events & DONE != 0).then_some(Ok(()))
        })??;
        fence(Ordering::SeqCst);
        Ok(())
    }

    /// Moves data between the card and `buffer`, after the card got its command.
    fn transfer(&mut self, block: usize, bytes: usize, read: bool) -> Result<()> {
        let list = &mut self.list;
        list.count = 0;
        // No answer now. The checksum of the data is checked.
        list.write(SD_ANSWER, if read { 0x20 } else { 0xA4 });
        for (register, value) in [(BLOCK_BYTES, block), (BLOCK_COUNT, bytes / block)] {
            list.write(register, value as u8);
            list.write(register + 1, (value >> 8) as u8);
        }
        list.change(DATA_SOURCE, 0x01, 0);
        list.change(IRQ_STATE, 0x80, 0x80);
        for (i, value) in (bytes as u32).to_le_bytes().into_iter().enumerate().rev() {
            list.write(DMA_COUNT + i as u16, value);
        }
        list.change(DMA_CONTROL, 0x33, if read { 0x23 } else { 0x21 });
        list.write(TRANSFER, if read { 0x85 } else { 0x81 });
        list.check(TRANSFER, 0x40, 0x40);
        let control = START | if read { TO_MEMORY } else { 0 };
        let (place, control) = if bytes <= PAGE {
            (self.buffer[0].phys_addr, control | bytes as u32)
        } else {
            let pages = bytes.div_ceil(PAGE);
            for (i, page) in self.buffer[..pages].iter().enumerate() {
                const USED: u64 = 0x21;
                const LAST: u64 = 0x02;
                let len = (bytes - i * PAGE).min(PAGE) as u64;
                let last = if i + 1 == pages { LAST } else { 0 };
                let entry = (page.phys_addr as u64) << 32 | len << 12 | USED | last;
                // SAFETY: inside the page, which only the chip and we use.
                unsafe { write_volatile((self.table.user_va as *mut u64).add(i), entry) };
            }
            (self.table.phys_addr, control | TABLE)
        };
        self.start();
        self.registers.write(DATA, place as u32);
        self.registers.write(DATA_CONTROL, control);
        self.finish(DATA_MS)
    }
}

impl Host for Realtek {
    fn present(&mut self) -> bool {
        let events = self.registers.read(EVENTS);
        events != u32::MAX && events & INSERTED != 0
    }

    fn protected(&mut self) -> bool {
        self.registers.read(EVENTS) & PROTECTED != 0
    }

    fn power(&mut self, on: bool) -> Result<()> {
        self.off()?;
        sleep(1);
        if !on {
            return Ok(());
        }
        self.recover();
        self.prepare()?;
        self.put(CARD_KIND, 0x02)?;
        self.put(SHARED_PINS, 0x04)?;
        self.set(CARD_CLOCK, 0x04)?;
        for (register, value) in PULLS.into_iter().zip([0xAA, 0xAA, 0xE9]) {
            self.put(register, value)?;
        }
        // Some of the power first, so that the voltage does not drop.
        self.change(CARD_POWER, 0x03, 0x01)?;
        self.change(POWER_GATE, 0x06, 0x02)?;
        sleep(1);
        self.clear(CARD_POWER, 0x03)?;
        self.set(POWER_GATE, 0x04)?;
        self.put(OUTPUT, 0x04)?;
        self.clear(SD_LINES, 0x40)?;
        // One data line.
        self.clear(SD_MODE, 0x03)
    }

    fn clock(&mut self, khz: u32, _fast: bool) -> Result<()> {
        // Factor and divisor of the clock, and whether it is divided by 128 as well.
        let (factor, divisor, slow) = match khz {
            50_000.. => (100, 0x27, false),
            25_000.. => (100, 0x37, false),
            _ => (80, 0x47, true),
        };
        self.change(SD_MODE, 0xC0, if slow { 0x80 } else { 0 })?;
        self.clear(SD_MODE, 0x0C)?;
        self.set(CLOCK_CONTROL, 0x01)?;
        self.put(CLOCK_SOURCE, 0x24)?;
        self.clear(SAMPLE_POINT, 0x08)?;
        self.put(PUSH_POINT, 0)?;
        self.put(CLOCK_DIVISOR, divisor)?;
        self.clear(SPREAD_1, 0x80)?;
        self.clear(SPREAD_2, 0x07)?;
        self.put(CLOCK_FACTOR, factor)?;
        self.set(SPREAD_1, 0x80)?;
        sleep(1);
        self.clear(CLOCK_CONTROL, 0x01)
    }

    fn widen(&mut self) -> Result<()> {
        self.change(SD_MODE, 0x03, 0x01)
    }

    fn command(&mut self, command: Command) -> Result<[u32; 4]> {
        let list = &mut self.list;
        list.count = 0;
        list.write(SD_COMMAND, 0x40 | command.number);
        for (i, byte) in command.argument.to_be_bytes().into_iter().enumerate() {
            list.write(SD_COMMAND + 1 + i as u16, byte);
        }
        let answer = match command.answer {
            Answer::None => 0x04,
            Answer::Short => 0x01,
            Answer::Busy => 0x09,
            Answer::Long => 0x02,
            Answer::Plain => 0x05,
        };
        list.write(SD_ANSWER, answer);
        list.change(DATA_SOURCE, 0x01, 0x01);
        list.write(TRANSFER, 0x88);
        list.check(TRANSFER, 0x60, 0x60);
        match command.answer {
            Answer::None => {}
            Answer::Long => (1..16).for_each(|i| list.read(LONG_ANSWER + i)),
            _ => (0..5).for_each(|i| list.read(SD_COMMAND + i)),
        }
        self.start();
        let limit = match command.answer {
            Answer::Busy => DATA_MS,
            _ => COMMAND_MS,
        };
        self.finish(limit)?;
        // The first byte is the result of the check. Short answers begin with the command.
        let number = |start: usize| (0..4).fold(0, |n, i| n << 8 | self.list.result(start + i));
        Ok(match command.answer {
            Answer::None => [0; 4],
            Answer::Long => [number(1), number(5), number(9), number(13) & !0xFF],
            _ => [number(2), 0, 0, 0],
        })
    }

    fn read(&mut self, command: Command, block: usize, data: &mut [u8]) -> Result<()> {
        self.command(command)?;
        self.transfer(block, data.len(), true)?;
        for (part, page) in data.chunks_mut(PAGE).zip(&self.buffer) {
            let from = page.user_va as *const u8;
            // SAFETY: the page is as long as the part at least, and the chip has finished.
            unsafe { copy_nonoverlapping(from, part.as_mut_ptr(), part.len()) };
        }
        Ok(())
    }

    fn write(&mut self, command: Command, block: usize, data: &[u8]) -> Result<()> {
        for (part, page) in data.chunks(PAGE).zip(&self.buffer) {
            let to = page.user_va as *mut u8;
            // SAFETY: the page is as long as the part at least, and the chip does not use it now.
            unsafe { copy_nonoverlapping(part.as_ptr(), to, part.len()) };
        }
        self.command(command)?;
        self.transfer(block, data.len(), false)
    }

    fn recover(&mut self) {
        self.registers.write(LIST_CONTROL, STOP);
        let _ = self.change(CARD_STOP, 0x44, 0x44);
        self.registers.write(DATA_CONTROL, STOP);
        let _ = self.change(DMA_CONTROL, 0x80, 0x80);
        let _ = self.change(RING, 0x80, 0x80);
    }
}
