//! Touchpads of ALPS with version 7 of its protocol: clickpads from about 2013, some with a stick
//! between the keys. They report two fingers, and count up to five.
//!
//! The commands and what is in the packets are known from the driver `pms` of NetBSD, which has this
//! notice:
//!
//! Copyright (c) 2017 Ryo ONODERA <ryo@tetera.org>
//! Copyright (c) 2008 Jared D. McNeill <jmcneill@invisible.ca>
//! All rights reserved.
//!
//! Redistribution and use in source and binary forms, with or without modification, are permitted
//! provided that the following conditions are met:
//! 1. Redistributions of source code must retain the above copyright notice, this list of
//!    conditions and the following disclaimer.
//! 2. Redistributions in binary form must reproduce the above copyright notice, this list of
//!    conditions and the following disclaimer in the documentation and/or other materials provided
//!    with the distribution.
//!
//! THIS SOFTWARE IS PROVIDED BY THE NETBSD FOUNDATION, INC. AND CONTRIBUTORS "AS IS" AND ANY EXPRESS
//! OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY
//! AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE FOUNDATION OR
//! CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
//! DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
//! DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER
//! IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT
//! OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

use crate::line::{
    DEFAULTS, DOUBLE, ENABLE, GET_ID, LISTEN, Line, SET_RATE, SET_RESOLUTION, SINGLE, STREAM, WAKE,
    send, status,
};
use crate::{Event, Fault, Frame, LEFT, LENGTH, RIGHT, UNITS};

/// Answer to three times [`WAKE`]. The second byte is `0xB0` and more.
const ANSWER: u8 = 0x88;
/// The pad has so many places from left to right, and from bottom to top.
const PLACES: (i32, i32) = (0x1000, 0x800);

// Registers.
const STATE: u16 = 0xC2D9;
/// Distance between the wires below the pad, and then how many there are.
const PITCH: u16 = 0xC397;
const WIRES: u16 = 0xC398;
const REPORTS: u16 = 0xC2C9;
const MODE: u16 = 0xC2C4;
/// Tells where fingers are.
const ABSOLUTE: u8 = 1 << 1;

/// Set in the first byte of every packet.
const FIRST: u8 = 0x48;
const PRESSED: u8 = 1 << 7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clickpad {
    /// Width and height in units of [`Frame`].
    size: (i32, i32),
    /// The button that is held.
    click: u8,
}

/// Sends four bits. Every number has another command, which a mouse knows too.
fn nibble(line: &mut dyn Line, number: u8) -> Option<()> {
    match number & 0xF {
        0 => send(line, &[LISTEN]),
        1 => send(line, &[DEFAULTS]),
        2 => send(line, &[DOUBLE]),
        number @ 3..=9 => {
            let rate = [10, 20, 40, 60, 80, 100, 200][usize::from(number - 3)];
            send(line, &[SET_RATE, rate])
        }
        0xA => {
            send(line, &[GET_ID])?;
            (0..3).try_for_each(|_| line.receive().map(drop))
        }
        0xF => send(line, &[SINGLE]),
        number => send(line, &[SET_RESOLUTION, number - 0xB]),
    }
}

fn byte(line: &mut dyn Line, value: u8) -> Option<()> {
    nibble(line, value >> 4)?;
    nibble(line, value)
}

fn choose(line: &mut dyn Line, register: u16) -> Option<()> {
    send(line, &[WAKE])?;
    let [high, low] = register.to_be_bytes();
    byte(line, high)?;
    byte(line, low)
}

fn read(line: &mut dyn Line, register: u16) -> Option<u8> {
    choose(line, register)?;
    let [high, low, value] = status(line)?;
    (u16::from_be_bytes([high, low]) == register).then_some(value)
}

/// Lets it take commands for registers.
fn wake(line: &mut dyn Line) -> Option<bool> {
    send(line, &[WAKE, WAKE, WAKE])?;
    let [first, second, _] = status(line)?;
    Some(first == ANSWER && second & 0xF0 == 0xB0)
}

impl Clickpad {
    /// Only for devices that have said that they are from ALPS.
    pub fn start(line: &mut dyn Line) -> Result<Self, Fault> {
        let known = send(line, &[SET_RESOLUTION, 0]).and_then(|()| wake(line));
        if known != Some(true) {
            let _ = send(line, &[STREAM]);
            return Err(Fault::Absent);
        }
        let size = Self::enable(line);
        // Also after an error, so that it listens to a reset.
        let ended = send(line, &[STREAM, ENABLE]);
        let size = size.filter(|_| ended.is_some()).ok_or(Fault::Failed)?;
        Ok(Self { size, click: 0 })
    }

    fn enable(line: &mut dyn Line) -> Option<(i32, i32)> {
        wake(line)?.then_some(())?;
        read(line, STATE)?;
        let parts = |value: u8| (i32::from(value >> 4), i32::from(value & 0xF));
        let (x, y) = parts(read(line, PITCH)?);
        let (columns, rows) = parts(read(line, WIRES)?);
        choose(line, REPORTS)?;
        byte(line, 0x64)?;
        let mode = read(line, MODE)?;
        // The register is still chosen.
        byte(line, mode | ABSOLUTE)?;
        // In tenths of a millimeter.
        let width = (columns + 16) * (2 * x + 50);
        let height = (rows + 12) * (2 * y + 36);
        Some((width * UNITS / 10, height * UNITS / 10))
    }

    pub const fn edge(&self) -> i32 {
        self.size.0 * 94 / 100
    }

    pub const fn fits(&self, place: usize, byte: u8) -> bool {
        place > 0 || byte & FIRST == FIRST
    }

    pub fn packet(&mut self, p: &[u8; LENGTH]) -> Event {
        if p[0] == FIRST && p[4] & 0x47 == 0x06 {
            let x = p[2] & 0xBF | (p[3] & 0x10) << 2;
            let y = p[3] & 0x07 | p[4] & 0xB8 | (p[3] & 0x20) << 1;
            return Event::Stick {
                x: i16::from(x as i8),
                y: -i16::from(y as i8),
                buttons: Some(p[1] & 0b111),
            };
        }
        let two = p[4] & 0x40 != 0;
        let more = !two && p[4] & 0x01 != 0;
        if !two && !more {
            // It counts the fingers again, or has nothing to say. Zeros mean that all are gone.
            let begins = p[0] & 0x10 != 0 && p[4] & 0x43 == 0;
            return if !begins && p[1] == 0 && p[4] == 0 {
                self.frame(0, [None; 2], p[0])
            } else {
                Event::Nothing
            };
        }
        let bits = |byte: u8, mask: u8| i32::from(byte & mask);
        let first = (
            bits(p[2], 0x80) << 4 | bits(p[2], 0x3F) << 5 | bits(p[3], 0x30) >> 1 | bits(p[3], 7),
            bits(p[1], 0xFF) << 3 | bits(p[0], 7),
        );
        // The rest of the second place is missing. That of its height counts as ones.
        let mut second = (
            bits(p[3], 0x80) << 4 | bits(p[4], 0x80) << 3 | bits(p[4], 0x3F) << 4,
            bits(p[5], 0x80) << 3 | bits(p[5], 0x3F) << 4 | 0xF,
        );
        if more {
            second = (
                second.0 & !0x3F,
                second.1 & !0x20 | bits(p[4], 2) << 4 | 0x1F,
            );
        }
        // The top left corner stands for no finger.
        let places = [first, second].map(|place| (place != (0, PLACES.1 - 1)).then_some(place));
        let fingers = match more {
            true => 3 + (p[5] & 3),
            false => places.iter().flatten().count() as u8,
        };
        self.frame(fingers, places, p[0])
    }

    fn frame(&mut self, fingers: u8, places: [Option<(i32, i32)>; 2], state: u8) -> Event {
        let place = match places {
            [Some(a), Some(b)] if fingers == 2 => ((a.0 + b.0) / 2, (a.1 + b.1) / 2),
            [Some(place), _] | [None, Some(place)] => place,
            [None, None] => (0, 0),
        };
        // The right part of the bottom is the right button.
        let lowest = places.into_iter().flatten().min_by_key(|place| place.1);
        let is_right =
            lowest.is_some_and(|(x, y)| y < PLACES.1 * 17 / 100 && x > PLACES.0 * 58 / 100);
        self.click = match (state & PRESSED, self.click) {
            (0, _) => 0,
            (_, 0) if is_right => RIGHT,
            (_, 0) => LEFT,
            (_, held) => held,
        };
        Event::Touch(Frame {
            fingers,
            place: (
                place.0 * self.size.0 / PLACES.0,
                place.1 * self.size.1 / PLACES.1,
            ),
            palm: false,
            buttons: self.click,
        })
    }
}
