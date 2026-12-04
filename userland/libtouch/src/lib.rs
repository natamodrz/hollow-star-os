#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Turns the fingers on a Synaptics touchpad into what a mouse would report.
//!
//! One finger moves the pointer. Two fingers scroll, and so does one at the right edge. A tap is a
//! click, one with two fingers a click with the right button. A tap and another touch drag.

pub const LEFT: u8 = 1;
pub const RIGHT: u8 = 2;

/// Size of a packet.
pub const LENGTH: usize = 6;
/// Lighter touches do not count.
const PRESSURE: u8 = 28;
/// Touches that start behind this place scroll. The pad ends at about 5500.
const RIGHT_EDGE: i32 = 5150;
/// Units for one step of a wheel. A millimeter has about 90.
const STEP: i32 = 220;
/// Longest touch that is a tap, and how far it may move.
const TAP_MS: u64 = 180;
const TAP_MOVE: i32 = 180;
/// Movements that only happen when the pad takes another finger for the first one.
const JUMP: i32 = 900;

/// Buttons, and movement since the last report. Positive numbers go right, down, and up (wheel).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Report {
    pub x: i16,
    pub y: i16,
    pub wheel: i8,
    pub buttons: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Touch {
    Move,
    /// With one finger at the edge.
    Edge,
    /// Part of a hand, or a finger that stayed after scrolling.
    Ignored,
}

#[derive(Debug, Clone, Copy)]
struct Contact {
    kind: Touch,
    /// Most fingers so far.
    fingers: u8,
    /// How many there were last time.
    now: u8,
    start: u64,
    moved: i32,
    last: (i32, i32),
}

#[derive(Debug, Default)]
pub struct Touchpad {
    contact: Option<Contact>,
    /// Movement that was less than a pixel or a step of the wheel.
    rest: (i32, i32),
    scrolled: i32,
    /// Buttons of the pad, and the one that a tap holds.
    buttons: u8,
    tapped: u8,
    /// When that is released, unless another touch drags.
    release: Option<u64>,
}

/// Whether a byte can be at this place of a packet.
pub const fn fits(byte: u8, place: usize) -> bool {
    match place {
        0 => byte & 0xC8 == 0x80,
        3 => byte & 0xC8 == 0xC0,
        _ => true,
    }
}

impl Touchpad {
    /// Whether [`Self::tick`] must be called soon.
    pub fn waits(&self) -> bool {
        self.release.is_some()
    }

    /// Ends a tap when it is time.
    pub fn tick(&mut self, now: u64, out: &mut dyn FnMut(Report)) {
        if self.release.is_some_and(|time| now >= time) {
            self.let_go(out);
        }
    }

    fn let_go(&mut self, out: &mut dyn FnMut(Report)) {
        self.release = None;
        self.tapped = 0;
        self.report(Report::default(), out);
    }

    fn report(&self, report: Report, out: &mut dyn FnMut(Report)) {
        out(Report {
            buttons: self.buttons | self.tapped,
            ..report
        });
    }

    pub fn packet(&mut self, p: [u8; LENGTH], now: u64, out: &mut dyn FnMut(Report)) {
        let width = (p[0] & 0x30) >> 2 | (p[0] & 0x04) >> 1 | (p[3] & 0x04) >> 2;
        // The second finger, or another device.
        if matches!(width, 2 | 3) {
            return;
        }
        let part = |byte: u8, mask: u8, shift: u32| i32::from(byte & mask) << shift;
        let x = part(p[3], 0x10, 8) | part(p[1], 0x0F, 8) | i32::from(p[4]);
        let y = part(p[3], 0x20, 7) | part(p[1], 0xF0, 4) | i32::from(p[5]);
        let fingers = match width {
            _ if p[2] < PRESSURE => 0,
            0 => 2,
            1 => 3,
            _ => 1,
        };
        self.tick(now, out);
        let buttons = p[0] & (LEFT | RIGHT);
        if buttons != self.buttons {
            self.buttons = buttons;
            self.report(Report::default(), out);
        }
        match (self.contact, fingers) {
            (None, 0) => {}
            (Some(contact), 0) => self.end(contact, now, out),
            (None, _) => self.begin(fingers, width, (x, y), now),
            (Some(contact), _) => self.movement(contact, fingers, (x, y), out),
        }
    }

    fn begin(&mut self, fingers: u8, width: u8, place: (i32, i32), now: u64) {
        // This touch drags what the tap holds.
        self.release = None;
        let kind = match width {
            12.. => Touch::Ignored,
            _ if place.0 > RIGHT_EDGE && self.tapped == 0 => Touch::Edge,
            _ => Touch::Move,
        };
        (self.rest, self.scrolled) = ((0, 0), 0);
        self.contact = Some(Contact {
            kind,
            fingers,
            now: fingers,
            start: now,
            moved: 0,
            last: place,
        });
    }

    fn end(&mut self, contact: Contact, now: u64, out: &mut dyn FnMut(Report)) {
        self.contact = None;
        let dragged = self.tapped != 0;
        if dragged {
            self.let_go(out);
        }
        let short = now.saturating_sub(contact.start) <= TAP_MS && contact.moved < TAP_MOVE;
        if short && contact.kind != Touch::Ignored && self.buttons == 0 {
            self.tapped = if contact.fingers > 1 { RIGHT } else { LEFT };
            self.release = Some(now + TAP_MS);
            self.report(Report::default(), out);
        }
    }

    fn movement(
        &mut self,
        mut contact: Contact,
        fingers: u8,
        place: (i32, i32),
        out: &mut dyn FnMut(Report),
    ) {
        let last = contact.last;
        // Half of the way, because fingers and pads tremble.
        let next = ((last.0 + place.0) / 2, (last.1 + place.1) / 2);
        let (x, y) = (next.0 - last.0, last.1 - next.1);
        let jumps = x.abs().max(y.abs()) > JUMP;
        contact.last = if jumps || fingers != contact.now {
            place
        } else {
            next
        };
        let steady = !jumps && fingers == contact.now;
        // The last finger that leaves the pad after scrolling does not move the pointer.
        if fingers == 1 && contact.fingers > 1 && contact.kind == Touch::Move {
            contact.kind = Touch::Ignored;
        }
        contact.now = fingers;
        contact.fingers = contact.fingers.max(fingers);
        if steady {
            contact.moved += x.abs() + y.abs();
        }
        self.contact = Some(contact);
        let held = self.buttons | self.tapped != 0;
        match contact.kind {
            _ if !steady => {}
            Touch::Edge => self.scroll(-y, out),
            // The page follows the fingers. With a button held, the second one moves the pointer.
            Touch::Move if fingers > 1 && !held => self.scroll(y, out),
            Touch::Move => self.move_by(x, y, out),
            Touch::Ignored => {}
        }
    }

    fn scroll(&mut self, way: i32, out: &mut dyn FnMut(Report)) {
        self.scrolled += way;
        let wheel = (self.scrolled / STEP) as i8;
        if wheel != 0 {
            self.scrolled %= STEP;
            self.report(
                Report {
                    wheel,
                    ..Report::default()
                },
                out,
            );
        }
    }

    /// Fast movements go further.
    fn move_by(&mut self, x: i32, y: i32, out: &mut dyn FnMut(Report)) {
        let speed = 8 + ((x.abs().max(y.abs()) - 30) / 8).clamp(0, 12);
        let (x, y) = (self.rest.0 + x * speed, self.rest.1 + y * speed);
        self.rest = (x % 64, y % 64);
        let (x, y) = ((x / 64) as i16, (y / 64) as i16);
        if (x, y) != (0, 0) {
            self.report(
                Report {
                    x,
                    y,
                    ..Report::default()
                },
                out,
            );
        }
    }
}

#[cfg(test)]
mod tests;
