//! Touchpads of ALPS with the older protocol: GlidePoint, and DualPoint with a stick between the
//! keys. They report one finger only. Newer ones are in `alps7.rs`, and those of the time between
//! (from about 2010) stay mice.
//!
//! The commands and what is in the packets are known from the driver `pms` of OpenBSD, which has the
//! notice in `elantech.rs`.

use crate::line::{DISABLE, DOUBLE, ENABLE, Line, SET_RATE, SET_RESOLUTION, SINGLE, send, status};
use crate::{Event, Fault, Frame, LENGTH};

/// The pad has 1024 places from left to right, and 768 from top to bottom.
const HEIGHT: i32 = 767;
/// Units of [`Frame`] for one of them.
const SCALE: i32 = 5;
/// Fingers get as far as about 900.
pub const EDGE: i32 = 850 * SCALE;
/// Lighter touches do not count.
const PRESSURE: u8 = 15;
/// Instead of the pressure: this is from the stick.
const FROM_STICK: u8 = 127;
const BUTTONS: u8 = 0b111;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Only the pad.
    Glide,
    /// With a stick.
    Dual,
    /// The pad must let commands through to the stick, whose packets come between its own.
    Through,
    /// They also come in the middle of its own.
    Mixed,
}

/// What each touchpad calls itself, and which bits of its packets' first byte are always set.
const MODELS: [(u16, u8, Kind); 19] = [
    (0x2021, 0xF8, Kind::Through),
    (0x2221, 0xF8, Kind::Through),
    (0x2222, 0xFF, Kind::Through),
    (0x3222, 0xF8, Kind::Through),
    (0x5212, 0xFF, Kind::Mixed),
    (0x5321, 0xF8, Kind::Glide),
    (0x5322, 0xF8, Kind::Glide),
    (0x603B, 0xF8, Kind::Glide),
    (0x6222, 0xCF, Kind::Mixed),
    (0x6321, 0xF8, Kind::Glide),
    (0x6322, 0xF8, Kind::Glide),
    (0x6323, 0xF8, Kind::Glide),
    (0x6324, 0x8F, Kind::Glide),
    (0x6325, 0xEF, Kind::Glide),
    (0x6326, 0xF8, Kind::Glide),
    (0x7301, 0xF8, Kind::Dual),
    (0x7321, 0xF8, Kind::Glide),
    (0x7322, 0xF8, Kind::Glide),
    (0x7325, 0xCF, Kind::Glide),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Alps {
    pub model: u16,
    first: u8,
    kind: Kind,
}

impl Alps {
    pub fn start(line: &mut dyn Line) -> Result<Self, Fault> {
        let mut report = |scale: u8| {
            send(line, &[SET_RESOLUTION, 0, scale, scale, scale])?;
            status(line)
        };
        // A mouse answers this too.
        if !matches!(report(SINGLE), Some([0, 0, 10 | 80 | 100])) {
            return Err(Fault::Absent);
        }
        let [a, b, c] = report(DOUBLE).ok_or(Fault::Failed)?;
        let model = (u16::from(a) << 8)
            .wrapping_add(u16::from(b) << 4)
            .wrapping_add(u16::from(c) / 20 + 1);
        let Some((_, first, kind)) = MODELS.iter().find(|known| known.0 == model) else {
            // The status of a mouse: what it was told, and its buttons.
            return Err(match (a & !0b111, b) {
                (0x10, 0) => Fault::Absent,
                _ => Fault::Unknown("ALPS", u32::from_be_bytes([0, a, b, c])),
            });
        };
        let pad = Self {
            model,
            first: *first,
            kind: *kind,
        };
        pad.enable(line).ok_or(Fault::Failed)?;
        Ok(pad)
    }

    fn enable(&self, line: &mut dyn Line) -> Option<()> {
        let through = matches!(self.kind, Kind::Through | Kind::Mixed);
        if through {
            send(line, &[DOUBLE, DOUBLE, DOUBLE, DISABLE])?;
        }
        // No clicks of its own for taps, then places instead of movements.
        send(line, &[DISABLE, DISABLE, SET_RATE, 10])?;
        send(line, &[DISABLE, DISABLE, DISABLE, DISABLE, ENABLE])?;
        if through {
            send(line, &[SINGLE, SINGLE, SINGLE, DISABLE])?;
        }
        send(line, &[ENABLE])
    }

    /// A packet of the stick alone, as from a mouse.
    fn is_mouse(&self, first: u8) -> bool {
        self.kind != Kind::Glide && first & 0xC8 == 0x08
    }

    /// Whether the fourth to sixth byte are from the stick, and the rest of the pad's follows.
    pub fn is_split(&self, p: &[u8; LENGTH]) -> bool {
        self.kind == Kind::Mixed && !self.is_mouse(p[0]) && p[3] & 0xCF == 0x0F
    }

    pub fn length(&self, p: &[u8; LENGTH]) -> usize {
        if self.is_mouse(p[0]) { 3 } else { LENGTH }
    }

    /// Whether `byte` can follow the first `place` bytes of `p`.
    pub fn fits(&self, p: &[u8; LENGTH], place: usize, byte: u8) -> bool {
        match place {
            0 => byte & self.first == self.first || self.is_mouse(byte),
            _ if self.is_mouse(p[0]) => true,
            4.. if self.is_split(p) => true,
            _ => byte & 0x80 == 0,
        }
    }

    pub fn packet(&self, p: &[u8; LENGTH]) -> Event {
        let signed = |value: u8, negative: bool| i16::from(value) - if negative { 256 } else { 0 };
        let mouse = |first: u8, x: u8, y: u8, buttons| Event::Stick {
            x: signed(x, first & 0x10 != 0),
            y: -signed(y, first & 0x20 != 0),
            buttons,
        };
        if self.is_mouse(p[0]) {
            return mouse(p[0], p[1], p[2], Some(p[0] & BUTTONS));
        }
        if self.is_split(p) {
            return mouse(p[3], p[4], p[5], None);
        }
        let x = i32::from(p[2] & 0x78) << 4 | i32::from(p[1]);
        let y = i32::from(p[3] & 0x70) << 3 | i32::from(p[4]);
        let buttons = p[3] & BUTTONS;
        if self.kind != Kind::Glide && p[5] == FROM_STICK {
            let way = |value: i32, half: i32| {
                (if value > half {
                    value - 2 * half
                } else {
                    value
                }) as i16
            };
            return Event::Stick {
                x: way(x, 384),
                y: -way(y, 256),
                buttons: Some(buttons),
            };
        }
        Event::Touch(Frame {
            fingers: u8::from(p[5] >= PRESSURE),
            place: (x * SCALE, (HEIGHT - y) * SCALE),
            palm: false,
            buttons,
        })
    }
}
