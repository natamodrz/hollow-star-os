//! Touchpads of Elantech, in all four versions of their hardware.
//!
//! The commands and what is in the packets are known from the drivers `pms` of OpenBSD (versions 1
//! to 4) and `psm` of FreeBSD (2 to 4). Both have this notice:
//!
//! Copyright (c) 1994 Charles M. Hannum.
//! Copyright (c) 1992, 1993 Erik Forsberg.
//! Copyright (c) 1996, 1997 Kazutaka YOKOTA.
//! All rights reserved.
//!
//! Redistribution and use in source and binary forms, with or without modification, are permitted
//! provided that the following conditions are met:
//! 1. Redistributions of source code must retain the above copyright notice, this list of
//!    conditions and the following disclaimer.
//!
//! THIS SOFTWARE IS PROVIDED "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
//! LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
//! DISCLAIMED. IN NO EVENT SHALL I BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
//! EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE
//! GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON
//! ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR
//! OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE
//! POSSIBILITY OF SUCH DAMAGE.

use crate::line::{DISABLE, ENABLE, Line, SINGLE, ask, hide, send, status};
use crate::{Event, Fault, Frame, LEFT, LENGTH, RIGHT, UNITS};

// Questions.
const SIZE: u8 = 0;
const FIRMWARE: u8 = 1;
const ABILITIES: u8 = 2;
const DISTANCES: u8 = 3;
const RESOLUTION: u8 = 4;

/// The next byte is for the touchpad, not for a mouse.
const CUSTOM: u8 = 0xF8;
const READ: u8 = 0x10;
const WRITE: u8 = 0x11;
/// Versions 3 and 4 have one command for both.
const REGISTER: u8 = 0x00;

const HAS_STICK: u8 = 1 << 7;
/// Bits of the firmware's number.
const IS_CLICKPAD: u32 = 1 << 12;
const HAS_CHECKSUM: u32 = 1 << 14;
/// These report the first two places of a touch wrong.
const BAD_START: [u32; 2] = [0x02_0022, 0x02_0600];
/// Its parity bits are sometimes the wrong way around.
const BAD_PARITY: u32 = 0x02_0022;
/// From this on, version 2 reports the pressure.
const PRESSURE: u32 = 0x02_0800;
/// Sizes that the touchpad does not tell.
const SIZES: [(u32, i32, i32); 6] = [
    (0x02_0030, 1152, 768),
    (0x02_0800, 1152, 768),
    (0x02_0B00, 1152, 768),
    (0x04_0215, 900, 500),
    (0x04_0216, 819, 405),
    (0x04_0219, 900, 500),
];
/// Version 1 is always this large, and its places are less exact.
const FIRST_SIZE: (i32, i32) = (544, 352);
const FIRST_PER_MM: i32 = 12;
const PER_MM: i32 = 32;
/// Wider touches are a hand.
const PALM: u8 = 8;
const FINGERS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Elantech {
    /// Of the hardware, 1 to 4.
    pub version: u8,
    pub firmware: u32,
    has_stick: bool,
    size: (i32, i32),
    per_mm: (i32, i32),
    /// Packets of this touch that must be left out.
    skip: u8,
    /// Button of a clickpad, which knows only one: where the finger was decides.
    click: u8,
    /// Fingers on the pad and those whose places will follow, a bit for each (version 4).
    down: u8,
    awaited: u8,
    places: [(i32, i32); FINGERS],
    palm: bool,
}

impl Elantech {
    const fn new(version: u8, firmware: u32) -> Self {
        Self {
            version,
            firmware,
            has_stick: false,
            size: (0, 0),
            per_mm: (PER_MM, PER_MM),
            skip: 2,
            click: 0,
            down: 0,
            awaited: 0,
            places: [(0, 0); FINGERS],
            palm: false,
        }
    }

    pub fn start(line: &mut dyn Line) -> Result<Self, Fault> {
        let knock = send(line, &[DISABLE, SINGLE, SINGLE, SINGLE]).and_then(|()| status(line));
        if !matches!(knock, Some([0x3C, 0x03, 0xC8 | 0x00])) {
            return Err(Fault::Absent);
        }
        let [kind, high, low] = ask(line, FIRMWARE).ok_or(Fault::Failed)?;
        let firmware = u32::from_be_bytes([0, kind, high, low]);
        let version = match kind & 0x0F {
            _ if firmware < 0x02_0030 || firmware == 0x02_0600 => 1,
            2 | 4 => 2,
            5 => 3,
            6.. => 4,
            _ => return Err(Fault::Unknown("Elantech", firmware)),
        };
        let mut pad = Self::new(version, firmware);
        pad.enable(line).ok_or(Fault::Failed)?;
        Ok(pad)
    }

    fn enable(&mut self, line: &mut dyn Line) -> Option<()> {
        let [abilities, columns, rows] = self.question(line, ABILITIES)?;
        self.has_stick = self.version > 2 && abilities & HAS_STICK != 0;
        if self.version == 4
            && let Some([_, resolution, _]) = self.question(line, RESOLUTION)
        {
            let per_mm = |code: u8| ((i32::from(code) * 10 + 790) * 10 + 5) / 254;
            self.per_mm = (per_mm(resolution & 0x0F), per_mm(resolution >> 4));
        }
        match self.version {
            1 => {
                self.per_mm = (FIRST_PER_MM, FIRST_PER_MM);
                self.write(line, 0x10, 0x16)?;
                self.write(line, 0x11, 0x8F)?;
            }
            2 => {
                let mode = if self.firmware == 0x02_0030 {
                    0x54
                } else {
                    0xC4
                };
                self.write(line, 0x10, mode)?;
                self.write(line, 0x11, 0x8A)?;
            }
            3 => self.write(line, 0x10, 0x0B)?,
            _ => self.write(line, 0x07, 0x01)?,
        }
        // Version 4 cannot read it back.
        if self.version < 4 {
            let mode = (0..5).find_map(|_| {
                let mode = self.read(line, 0x10);
                if mode.is_none() {
                    line.wait(2);
                }
                mode
            })?;
            if self.version == 1 && mode & 0x04 == 0 {
                return None;
            }
        }
        // Without its size, the pad only has no edge that scrolls.
        self.size = self.ask_size(line, (columns, rows)).unwrap_or((0, 0));
        send(line, &[ENABLE])
    }

    fn ask_size(&self, line: &mut dyn Line, traces: (u8, u8)) -> Option<(i32, i32)> {
        if self.version == 1 {
            return Some(FIRST_SIZE);
        }
        if let Some((_, x, y)) = SIZES.iter().find(|size| size.0 == self.firmware) {
            return Some((*x, *y));
        }
        let [high, x, y] = self.question(line, SIZE)?;
        if self.version > 2 {
            let part = |byte: u8, shift: u32| i32::from(byte) << shift;
            return Some((
                part(high & 0x0F, 8) | part(x, 0),
                part(high & 0xF0, 4) | part(y, 0),
            ));
        }
        let mut apart = (64, 64);
        if self.firmware >> 16 == 0x14 && x & 0x10 != 0 {
            let [_, x, y] = self.question(line, DISTANCES)?;
            apart = (i32::from(x) / 2, i32::from(y) / 2);
        }
        let less = if self.firmware >> 8 == 0x0208 { 1 } else { 2 };
        Some((
            (i32::from(traces.0) - less) * apart.0,
            (i32::from(traces.1) - less) * apart.1,
        ))
    }

    fn question(&self, line: &mut dyn Line, question: u8) -> Option<[u8; 3]> {
        if self.version < 3 {
            return ask(line, question);
        }
        send(line, &[CUSTOM, question])?;
        status(line)
    }

    fn write(&self, line: &mut dyn Line, register: u8, value: u8) -> Option<()> {
        match self.version {
            1 => [WRITE, register, value]
                .iter()
                .try_for_each(|byte| hide(line, *byte))?,
            2 => send(line, &[CUSTOM, WRITE, CUSTOM, register, CUSTOM, value])?,
            3 => send(line, &[CUSTOM, REGISTER, CUSTOM, register, CUSTOM, value])?,
            _ => {
                send(line, &[CUSTOM, REGISTER, CUSTOM, register])?;
                send(line, &[CUSTOM, REGISTER, CUSTOM, value])?;
            }
        }
        send(line, &[SINGLE])
    }

    fn read(&self, line: &mut dyn Line, register: u8) -> Option<u8> {
        match self.version {
            1 => [READ, register]
                .iter()
                .try_for_each(|byte| hide(line, *byte))?,
            2 => send(line, &[CUSTOM, READ, CUSTOM, register])?,
            _ => send(line, &[CUSTOM, REGISTER, CUSTOM, register])?,
        }
        status(line).map(|answer| answer[0])
    }

    /// Where the edge that scrolls begins, in the units of [`Frame`].
    pub fn edge(&self) -> i32 {
        match self.size.0 {
            ..200 => i32::MAX,
            width => self.scaled((width * 94 / 100, 0)).0,
        }
    }

    fn scaled(&self, place: (i32, i32)) -> (i32, i32) {
        (
            place.0 * UNITS / self.per_mm.0,
            place.1 * UNITS / self.per_mm.1,
        )
    }

    pub const fn length(&self) -> usize {
        if self.version == 1 { 4 } else { LENGTH }
    }

    const fn has_checksum(&self) -> bool {
        self.version > 2 && self.firmware & HAS_CHECKSUM != 0
    }

    const fn has_pressure(&self) -> bool {
        self.firmware >= PRESSURE
    }

    /// Whether `byte` can follow the first `place` bytes of `p`.
    pub fn fits(&self, p: &[u8; LENGTH], place: usize, byte: u8) -> bool {
        match (self.version, place) {
            (1, 1..) => {
                // The first byte has a bit for each of the others, which makes their number odd.
                let bits = match (self.firmware < 0x02_0000, place) {
                    (true, 1) | (false, 2) => 5,
                    (true, 2) | (false, 1) => 4,
                    _ => 2,
                };
                let odd = byte.count_ones() + u32::from(p[0] >> bits & 1);
                odd % 2 == 1 || self.firmware == BAD_PARITY
            }
            (2, 0) if self.has_pressure() => byte & 0x0C == 0x04,
            (2, 3) if self.has_pressure() => byte & 0x0F == 0x02,
            (2, _) if self.has_pressure() => true,
            // Without pressure, two fingers have other fixed bits than one or three.
            (2, 0) if byte & 0xC0 == 0x80 => byte & 0x0C == 0x0C,
            (2, 0) => byte & 0x3C == 0x3C,
            (2, 3) if p[0] & 0xC0 == 0x80 => byte & 0x0E == 0x08,
            (2, 3) => byte & 0x3E == 0x38,
            (2, 1 | 4) => p[0] & 0xC0 == 0x80 || byte & 0xF0 == 0,
            (3 | 4, 3) if self.is_stick(p, byte) => true,
            (3, 0) => self.has_checksum() || self.has_stick || byte & 0x04 != 0,
            (3, 3) if self.has_checksum() => byte & 0x08 != 0,
            (3, 3) => byte & 0xCF == 0x02 && p[0] & 0x04 != 0 || byte & 0xCE == 0x0C,
            (4, 0) => byte & 0x08 == 0,
            (4, 3) if byte & 3 == 3 => false,
            (4, 3) if self.has_checksum() => byte & 0x08 == 0,
            (4, 3) => byte & 0x1C == 0x10,
            _ => true,
        }
    }

    /// Whether a packet is from the stick between the keys. `fourth`: its fourth byte.
    const fn is_stick(&self, p: &[u8; LENGTH], fourth: u8) -> bool {
        self.has_stick
            && fourth & 0x0F == 0x06
            && p[0] & 0xC8 == 0
            && p[1] == (fourth & 0x10) << 3
            && p[2] == (fourth & 0x20) << 2
            && fourth ^ (p[0] & 0x30) == 0x36
    }

    pub fn packet(&mut self, p: &[u8; LENGTH]) -> Event {
        let ignored = match self.version {
            2 => Some(0x84),
            3 => Some(0xC4),
            _ => None,
        };
        // It is not sure yet whether something touches it.
        if ignored == Some(p[0]) && p[1..] == [0xFF, 0xFF, 0x02, 0xFF, 0xFF] {
            return Event::Nothing;
        }
        if self.version > 2 && self.is_stick(p, p[3]) {
            return stick(p);
        }
        let touch = match self.version {
            1 => self.first(p),
            2 => Some(self.second(p)),
            3 => self.third(p),
            _ => self.fourth(p),
        };
        let Some((fingers, place)) = touch else {
            return Event::Nothing;
        };
        Event::Touch(Frame {
            fingers,
            place: self.scaled(place),
            palm: self.palm,
            buttons: self.buttons(p[0] & (LEFT | RIGHT), place),
        })
    }

    /// The right part of a clickpad's bottom is the right button.
    fn buttons(&mut self, buttons: u8, place: (i32, i32)) -> u8 {
        if self.version < 4 || self.firmware & IS_CLICKPAD == 0 {
            return buttons;
        }
        let (width, height) = self.size;
        let lowest = (0..FINGERS)
            .filter(|i| self.down >> i & 1 != 0)
            .map(|i| self.places[i])
            .min_by_key(|place| place.1)
            .unwrap_or(place);
        self.click = match (buttons, self.click) {
            (0, _) => 0,
            (_, 0) if lowest.1 < height / 4 && lowest.0 > width * 14 / 25 => RIGHT,
            (_, 0) => LEFT,
            (_, held) => held,
        };
        self.click
    }

    fn first(&mut self, p: &[u8; LENGTH]) -> Option<(u8, (i32, i32))> {
        let fingers = match self.firmware < 0x02_0000 {
            true => (p[1] >> 7) + (p[1] >> 4 & 3),
            false => p[0] >> 6,
        };
        if BAD_START.contains(&self.firmware) {
            match fingers {
                0 => self.skip = 2,
                1 if self.skip > 0 => {
                    self.skip -= 1;
                    return None;
                }
                _ => {}
            }
        }
        let x = i32::from(p[1] & 0x0C) << 6 | i32::from(p[2]);
        let y = i32::from(p[1] & 0x03) << 8 | i32::from(p[3]);
        Some((fingers, (x, y)))
    }

    fn second(&mut self, p: &[u8; LENGTH]) -> (u8, (i32, i32)) {
        let fingers = p[0] >> 6;
        self.palm = fingers == 1 && self.has_pressure() && width(p) >= PALM;
        if fingers != 2 {
            return (fingers, place(p));
        }
        let corner = |i: usize| {
            (
                (i32::from(p[i] & 0x10) << 4 | i32::from(p[i + 1])) << 2,
                (i32::from(p[i] & 0x20) << 3 | i32::from(p[i + 2])) << 2,
            )
        };
        (2, middle(corner(0), corner(3)))
    }

    fn third(&mut self, p: &[u8; LENGTH]) -> Option<(u8, (i32, i32))> {
        let fingers = p[0] >> 6;
        self.palm = fingers == 1 && width(p) >= PALM;
        if fingers != 2 {
            self.awaited = 0;
            return Some((fingers, place(p)));
        }
        // One packet for each of the two fingers.
        let is_second = match self.has_checksum() {
            true => p[3] & 1 != 0,
            false => p[3] & 0xCE == 0x0C,
        };
        if !is_second {
            self.places[0] = place(p);
            self.awaited = 1;
            return None;
        }
        (core::mem::take(&mut self.awaited) != 0).then(|| (2, middle(self.places[0], place(p))))
    }

    fn fourth(&mut self, p: &[u8; LENGTH]) -> Option<(u8, (i32, i32))> {
        let finger = |byte: u8| usize::from(byte >> 5).checked_sub(1);
        match p[3] & 3 {
            // Which fingers there are. The places of new ones follow.
            0 => {
                let down = p[1] & 0x1F;
                self.awaited = down & !self.down;
                self.down = down;
                self.palm &= down != 0;
            }
            1 => {
                let id = finger(p[3]).filter(|id| *id < FINGERS && self.down >> id & 1 != 0)?;
                self.places[id] = place(p);
                self.awaited &= !(1 << id);
                self.palm = self.down.count_ones() == 1 && p[0] >> 4 >= PALM;
            }
            _ => {
                let far = if p[0] & 0x10 != 0 { 5 } else { 1 };
                for part in [&p[..3], &p[3..]] {
                    if let Some(id) = finger(part[0]).filter(|id| *id < FINGERS) {
                        self.places[id].0 += far * i32::from(part[1] as i8);
                        self.places[id].1 += far * i32::from(part[2] as i8);
                    }
                }
            }
        }
        if self.awaited != 0 {
            return None;
        }
        let count = self.down.count_ones() as i32;
        let sum = (0..FINGERS)
            .filter(|i| self.down >> i & 1 != 0)
            .fold((0, 0), |sum, i| {
                (sum.0 + self.places[i].0, sum.1 + self.places[i].1)
            });
        Some((count as u8, (sum.0 / count.max(1), sum.1 / count.max(1))))
    }
}

fn place(p: &[u8; LENGTH]) -> (i32, i32) {
    let whole = |high: u8, low: u8| i32::from(high & 0x0F) << 8 | i32::from(low);
    (whole(p[1], p[2]), whole(p[4], p[5]))
}

const fn width(p: &[u8; LENGTH]) -> u8 {
    (p[0] & 0x30) >> 2 | (p[3] & 0x30) >> 4
}

const fn middle(a: (i32, i32), b: (i32, i32)) -> (i32, i32) {
    ((a.0 + b.0) / 2, (a.1 + b.1) / 2)
}

fn stick(p: &[u8; LENGTH]) -> Event {
    // The sign is there twice. Without that, the numbers are wrong.
    let way = |sign: u8, value: u8| {
        let value = i16::from(value) - if sign == 0 { 256 } else { 0 };
        (-127..=127).contains(&value).then_some(value)
    };
    match (way(p[1], p[4]), way(p[2], p[5])) {
        (Some(x), Some(y)) => Event::Stick {
            x,
            y: -y,
            buttons: Some(p[0] & 7),
        },
        _ => Event::Nothing,
    }
}
