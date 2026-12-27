//! Devices that answer on a PS/2 port, as the documentation of their drivers says.

use std::collections::{BTreeMap, VecDeque};

use crate::line::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Mouse,
    Synaptics,
    /// With the number of its firmware and the answers to the questions 0, 2, 3 and 4.
    Elantech(u32, [[u8; 3]; 4]),
    /// With its answer to "double, double, double".
    Alps([u8; 3]),
}

pub struct Device {
    pub kind: Kind,
    /// Everything it was sent.
    pub log: Vec<u8>,
    answers: VecDeque<u8>,
    needs_value: bool,
    pub registers: BTreeMap<u8, u8>,
    pub enabled: bool,
    /// Commands that it does not accept any more.
    pub refuses: Option<u8>,
    pub resets: u32,
}

impl Device {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            log: Vec::new(),
            answers: VecDeque::new(),
            needs_value: false,
            registers: BTreeMap::new(),
            enabled: false,
            refuses: None,
            resets: 0,
        }
    }

    /// The bytes that were hidden in resolutions at the end of the log.
    fn hidden(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut log = &self.log[..];
        while let Some((
            rest,
            [
                SINGLE,
                SET_RESOLUTION,
                a,
                SET_RESOLUTION,
                b,
                SET_RESOLUTION,
                c,
                SET_RESOLUTION,
                d,
            ],
        )) = log.split_last_chunk::<9>()
        {
            bytes.insert(0, a << 6 | b << 4 | c << 2 | d);
            log = rest;
        }
        bytes
    }

    fn generation(&self) -> u8 {
        match self.kind {
            Kind::Elantech(firmware, _) => match firmware >> 16 & 15 {
                _ if firmware < 0x02_0030 || firmware == 0x02_0600 => 1,
                2 | 4 => 2,
                5 => 3,
                _ => 4,
            },
            _ => 0,
        }
    }

    /// A single scale ends the writing of a register.
    fn write(&mut self) {
        let (register, value) = match (self.generation(), &self.log[..]) {
            (1, _) => match self.hidden()[..] {
                [.., 0x11, register, value] => (register, value),
                _ => return,
            },
            (2, [.., 0xF8, 0x11, 0xF8, register, 0xF8, value])
            | (3, [.., 0xF8, 0x00, 0xF8, register, 0xF8, value])
            | (4, [.., 0xF8, 0x00, 0xF8, register, 0xF8, 0x00, 0xF8, value]) => (*register, *value),
            _ => return,
        };
        self.registers.insert(register, value);
    }

    fn status(&self) -> [u8; 3] {
        let hidden = self.hidden();
        let mouse = [
            if self.log.ends_with(&[DOUBLE]) {
                0x10
            } else {
                0
            },
            2,
            100,
        ];
        let question = |list: &[[u8; 3]; 4], firmware: u32, number: u8| match number {
            0 => list[0],
            1 => {
                let [_, a, b, c] = firmware.to_be_bytes();
                [a, b, c]
            }
            2..=4 => list[usize::from(number) - 1],
            _ => mouse,
        };
        match self.kind {
            Kind::Mouse => match self.log[..] {
                [.., SET_RESOLUTION, 0, DOUBLE, DOUBLE, DOUBLE] => [0x10, 0, 100],
                [.., SET_RESOLUTION, 0, SINGLE, SINGLE, SINGLE] => [0, 0, 100],
                _ => mouse,
            },
            Kind::Synaptics => match hidden.last() {
                Some(0) => [2, 0x47, 0x18],
                Some(2) => [0x80, 0x47, 0],
                _ => mouse,
            },
            Kind::Elantech(firmware, list) => match (self.generation(), &self.log[..]) {
                (_, [.., DISABLE, SINGLE, SINGLE, SINGLE]) => [0x3C, 0x03, 0xC8],
                (2, [.., 0xF8, 0x10, 0xF8, register]) | (3, [.., 0xF8, 0x00, 0xF8, register]) => {
                    [self.registers[register], 0, 0]
                }
                (3 | 4, [.., 0xF8, number]) => question(&list, firmware, *number),
                (1, _) if hidden.ends_with(&[0x10, 0x10]) => [self.registers[&0x10], 0, 0],
                _ => hidden
                    .last()
                    .map_or(mouse, |number| question(&list, firmware, *number)),
            },
            Kind::Alps(code) => match self.log[..] {
                [.., SET_RESOLUTION, 0, SINGLE, SINGLE, SINGLE] => [0, 0, 10],
                [.., SET_RESOLUTION, 0, DOUBLE, DOUBLE, DOUBLE] => code,
                _ => mouse,
            },
        }
    }
}

impl Line for Device {
    fn send(&mut self, byte: u8) -> bool {
        if self.refuses == Some(byte) && !self.needs_value {
            return false;
        }
        let is_value = core::mem::take(&mut self.needs_value);
        if !is_value {
            match byte {
                SINGLE => self.write(),
                GET_STATUS => {
                    let status = self.status();
                    self.answers.extend(status);
                }
                RESET => {
                    self.resets += 1;
                    self.registers.clear();
                    self.answers.extend([0xAA, 0]);
                }
                SET_RATE | SET_RESOLUTION => self.needs_value = true,
                0xF8 if matches!(self.kind, Kind::Elantech(..)) => self.needs_value = true,
                ENABLE => self.enabled = true,
                DISABLE => self.enabled = false,
                DOUBLE => {}
                // Mice refuse what they do not know.
                _ => return false,
            }
        }
        self.log.push(byte);
        true
    }

    fn receive(&mut self) -> Option<u8> {
        self.answers.pop_front()
    }

    fn wait(&mut self, _: u64) {}
}
