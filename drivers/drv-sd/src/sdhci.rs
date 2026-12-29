//! Card readers that follow the "SD Host Controller Simplified Specification". The CPU moves the
//! data, which is fast enough for the cards of such readers.

use libdelta::delta_abi::errno;
use libdelta::{Result, sleep};

use crate::card::{Answer, Command, Host};
use crate::{Registers, wait};

const BLOCK: usize = 0x04;
const ARGUMENT: usize = 0x08;
/// Kind of transfer, and the command in the upper half.
const COMMAND: usize = 0x0C;
const ANSWER: usize = 0x10;
const DATA: usize = 0x20;
const STATE: usize = 0x24;
const CONTROL: usize = 0x28;
const POWER: usize = 0x29;
const CLOCK: usize = 0x2C;
const TIMEOUT: usize = 0x2E;
const RESET: usize = 0x2F;
const EVENTS: usize = 0x30;
const EVENTS_SHOWN: usize = 0x34;
const EVENTS_SENT: usize = 0x38;
const ABILITIES: usize = 0x40;
const VERSION: usize = 0xFE;

// State.
const COMMAND_BUSY: u32 = 1 << 0;
const DATA_BUSY: u32 = 1 << 1;
const INSERTED: u32 = 1 << 16;
const WRITABLE: u32 = 1 << 19;

// Events.
const COMMAND_DONE: u32 = 1 << 0;
const TRANSFER_DONE: u32 = 1 << 1;
const ROOM: u32 = 1 << 4;
const ARRIVED: u32 = 1 << 5;
const ERRORS: u32 = 0xFFFF_8000;

// What is reset.
const ALL: u8 = 1;
const COMMANDS: u8 = 2;
const TRANSFERS: u8 = 4;

const FOUR_LINES: u8 = 1 << 1;
const FAST: u8 = 1 << 2;

const COMMAND_MS: u64 = 1000;
const DATA_MS: u64 = 3000;

pub struct Sdhci {
    registers: Registers,
    /// Frequency that is divided for the card.
    base_khz: u32,
    version: u8,
    /// `CAPABILITIES[31:30] == 0b01`: soldered embedded slot (eMMC).
    embedded: bool,
}

impl Sdhci {
    pub fn open(registers: Registers) -> Result<Self> {
        let version = registers.read_half(VERSION) as u8;
        let abilities = registers.read(ABILITIES);
        let mhz = match version {
            0 | 1 => abilities >> 8 & 0x3F,
            _ => abilities >> 8 & 0xFF,
        };
        let embedded = (abilities >> 30) & 3 == 1;
        let host = Self {
            registers,
            // The highest value that there is makes the clock too slow at worst.
            base_khz: if mhz == 0 { 200 } else { mhz } * 1000,
            version,
            embedded,
        };
        host.reset(ALL)?;
        host.prepare();
        Ok(host)
    }

    fn reset(&self, what: u8) -> Result<()> {
        self.registers.write_byte(RESET, what);
        wait(100, || {
            (self.registers.read_byte(RESET) & what == 0).then_some(())
        })
    }

    /// We look at the events, and the reader does not send interrupts.
    fn prepare(&self) {
        self.registers.write(EVENTS_SHOWN, 0x00FF_00FF);
        self.registers.write(EVENTS_SENT, 0);
        self.registers.write_byte(TIMEOUT, 0xE);
    }

    /// Waits for one of these events and deletes it.
    fn expect(&self, events: u32, limit_ms: u64) -> Result<()> {
        wait(limit_ms, || {
            let now = self.registers.read(EVENTS);
            if now & ERRORS != 0 {
                self.registers.write(EVENTS, now);
                return Some(Err(errno::EIO));
            }
            (now & events != 0).then(|| {
                self.registers.write(EVENTS, events);
                Ok(())
            })
        })?
    }

    fn send(&self, command: Command, transfer: u32) -> Result<()> {
        let data = transfer != 0;
        let mut busy = COMMAND_BUSY;
        // Only the command that ends a transfer may come earlier.
        if (data || command.answer == Answer::Busy) && command.number != 12 {
            busy |= DATA_BUSY;
        }
        wait(COMMAND_MS, || {
            (self.registers.read(STATE) & busy == 0).then_some(())
        })?;
        self.registers.write(EVENTS, u32::MAX);
        self.registers.write(ARGUMENT, command.argument);
        // Length of the answer, and whether its checksum and its number are checked.
        let answer = match command.answer {
            Answer::None => 0,
            Answer::Long => 0x09,
            Answer::Plain => 0x02,
            Answer::Short => 0x1A,
            Answer::Busy => 0x1B,
        };
        let code = u32::from(command.number) << 8 | answer | if data { 1 << 5 } else { 0 };
        self.registers.write(COMMAND, code << 16 | transfer);
        self.expect(COMMAND_DONE, COMMAND_MS)
    }

    /// Prepares a transfer, and returns its kind.
    fn transfer(&self, block: usize, bytes: usize, read: bool) -> u32 {
        const COUNT: u32 = 1 << 1;
        const READ: u32 = 1 << 4;
        const MANY: u32 = 1 << 5;
        let count = (bytes / block) as u32;
        self.registers.write(BLOCK, count << 16 | block as u32);
        COUNT | if read { READ } else { 0 } | if count > 1 { MANY } else { 0 }
    }

    fn change_control(&self, set: u8, clear: u8) {
        let value = self.registers.read_byte(CONTROL);
        self.registers.write_byte(CONTROL, value & !clear | set);
    }
}

impl Host for Sdhci {
    fn present(&mut self) -> bool {
        self.embedded || self.registers.read(STATE) & INSERTED != 0
    }

    fn protected(&mut self) -> bool {
        !self.embedded && self.registers.read(STATE) & WRITABLE == 0
    }

    fn power(&mut self, on: bool) -> Result<()> {
        self.registers.write_half(CLOCK, 0);
        self.registers.write_byte(POWER, 0);
        if !on {
            return Ok(());
        }
        sleep(10);
        self.reset(ALL)?;
        self.prepare();
        let abilities = self.registers.read(ABILITIES);
        // 3.3 V, or 3.0 V.
        let voltage = if abilities & 1 << 24 != 0 { 0xE } else { 0xC };
        self.registers.write_byte(POWER, voltage);
        self.registers.write_byte(POWER, voltage | 1);
        sleep(10);
        Ok(())
    }

    fn clock(&mut self, khz: u32, fast: bool) -> Result<()> {
        const RUNS: u16 = 1 << 0;
        const STABLE: u16 = 1 << 1;
        const TO_CARD: u16 = 1 << 2;
        self.registers.write_half(CLOCK, 0);
        match fast {
            true => self.change_control(FAST, 0),
            false => self.change_control(0, FAST),
        }
        // The frequency is divided by twice this number, and 0 does not divide it.
        let mut half = match self.base_khz <= khz {
            true => 0,
            false => self.base_khz.div_ceil(2 * khz),
        };
        if self.version < 2 {
            half = if half == 0 {
                0
            } else {
                half.next_power_of_two()
            };
        }
        let half = half.min(if self.version < 2 { 128 } else { 1023 }) as u16;
        let divisor = (half & 0xFF) << 8 | (half >> 8) << 6;
        self.registers.write_half(CLOCK, divisor | RUNS);
        wait(150, || {
            (self.registers.read_half(CLOCK) & STABLE != 0).then_some(())
        })?;
        self.registers.write_half(CLOCK, divisor | RUNS | TO_CARD);
        sleep(1);
        Ok(())
    }

    fn widen(&mut self) -> Result<()> {
        self.change_control(FOUR_LINES, 0);
        Ok(())
    }

    fn command(&mut self, command: Command) -> Result<[u32; 4]> {
        self.send(command, 0)?;
        if command.answer == Answer::Busy {
            self.expect(TRANSFER_DONE, DATA_MS)?;
        }
        let part = |i: usize| self.registers.read(ANSWER + i * 4);
        Ok(match command.answer {
            Answer::None => [0; 4],
            // The reader leaves the last byte out.
            Answer::Long => [
                part(3) << 8 | part(2) >> 24,
                part(2) << 8 | part(1) >> 24,
                part(1) << 8 | part(0) >> 24,
                part(0) << 8,
            ],
            _ => [part(0), 0, 0, 0],
        })
    }

    fn read(&mut self, command: Command, block: usize, data: &mut [u8]) -> Result<()> {
        let transfer = self.transfer(block, data.len(), true);
        self.send(command, transfer)?;
        for part in data.chunks_exact_mut(block) {
            self.expect(ARRIVED, DATA_MS)?;
            for word in part.as_chunks_mut::<4>().0 {
                *word = self.registers.read(DATA).to_le_bytes();
            }
        }
        self.expect(TRANSFER_DONE, DATA_MS)
    }

    fn write(&mut self, command: Command, block: usize, data: &[u8]) -> Result<()> {
        let transfer = self.transfer(block, data.len(), false);
        self.send(command, transfer)?;
        for part in data.chunks_exact(block) {
            self.expect(ROOM, DATA_MS)?;
            for word in part.as_chunks::<4>().0 {
                self.registers.write(DATA, u32::from_le_bytes(*word));
            }
        }
        self.expect(TRANSFER_DONE, DATA_MS)
    }

    fn recover(&mut self) {
        let _ = self.reset(COMMANDS | TRANSFERS);
        self.registers.write(EVENTS, u32::MAX);
    }
}
