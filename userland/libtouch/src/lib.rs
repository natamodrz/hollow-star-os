#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Turns the fingers on a touchpad into what a mouse would report. It knows those of Synaptics,
//! Elantech and ALPS, and how to make them tell where the fingers are.
//!
//! One finger moves the pointer. Two fingers scroll, and so does one at the right edge. A tap is a
//! click, one with two fingers a click with the right button. A tap and another touch drag.

mod alps;
mod alps7;
mod elantech;
mod line;
mod synaptics;

use core::fmt::{self, Display, Formatter};

pub use line::{Line, reset};

use alps::Alps;
use alps7::Clickpad;
use elantech::Elantech;

pub const LEFT: u8 = 1;
pub const RIGHT: u8 = 2;

/// Longest packet.
const LENGTH: usize = 6;
/// A touchpad that sends so many wrong bytes in a row is no touchpad.
const MOST_WRONG: u32 = 200;
/// The rest of a packet comes sooner.
const PAUSE_MS: u64 = 100;
/// How exact the places in a [`Frame`] are: about so many units for a millimeter.
const UNITS: i32 = 88;
/// Units for one step of a wheel.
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

/// Why a touchpad does not work as one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// There is another device.
    Absent,
    /// The maker, and what the touchpad calls itself.
    Unknown(&'static str, u32),
    /// It has not accepted a command. It must be reset before it can be a mouse.
    Failed,
}

/// What a packet says.
enum Event {
    Nothing,
    Touch(Frame),
    /// The stick between the keys. Positive numbers go right and down. Without buttons, they stay.
    Stick {
        x: i16,
        y: i16,
        buttons: Option<u8>,
    },
}

/// What is on the pad.
struct Frame {
    fingers: u8,
    /// Of the finger, or between them. Starts at the left and at the bottom.
    place: (i32, i32),
    /// Too wide for a finger.
    palm: bool,
    buttons: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Maker {
    Synaptics,
    Elantech(Elantech),
    Alps(Alps),
    Clickpad(Clickpad),
}

/// A touchpad that tells where fingers are.
#[derive(Debug)]
pub struct Touchpad {
    maker: Maker,
    packet: [u8; LENGTH],
    received: usize,
    /// When the last byte came.
    heard: u64,
    wrong: u32,
    hand: Hand,
}

impl Display for Touchpad {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match &self.maker {
            Maker::Synaptics => write!(f, "Synaptics touchpad"),
            Maker::Elantech(pad) => write!(
                f,
                "Elantech touchpad (version {}, firmware {:06x})",
                pad.version, pad.firmware
            ),
            Maker::Alps(pad) => write!(f, "ALPS touchpad (model {:04x})", pad.model),
            Maker::Clickpad(_) => write!(f, "ALPS touchpad (version 7)"),
        }
    }
}

impl Touchpad {
    /// Makes the touchpad tell where fingers are, if there is a known one.
    pub fn start(line: &mut dyn Line) -> Result<Self, Fault> {
        let maker = match synaptics::start(line) {
            Ok(()) => Maker::Synaptics,
            Err(Fault::Absent) => match Elantech::start(line) {
                Ok(pad) => Maker::Elantech(pad),
                Err(Fault::Absent) => match Alps::start(line) {
                    Ok(pad) => Maker::Alps(pad),
                    // Maybe a newer one.
                    Err(fault @ Fault::Unknown(..)) => match Clickpad::start(line) {
                        Ok(pad) => Maker::Clickpad(pad),
                        Err(Fault::Absent) => return Err(fault),
                        Err(fault) => return Err(fault),
                    },
                    Err(fault) => return Err(fault),
                },
                Err(fault) => return Err(fault),
            },
            Err(fault) => return Err(fault),
        };
        Ok(Self::new(maker))
    }

    fn new(maker: Maker) -> Self {
        Self {
            hand: Hand::new(match &maker {
                Maker::Synaptics => synaptics::EDGE,
                Maker::Elantech(pad) => pad.edge(),
                Maker::Alps(_) => alps::EDGE,
                Maker::Clickpad(pad) => pad.edge(),
            }),
            maker,
            packet: [0; LENGTH],
            received: 0,
            heard: 0,
            wrong: 0,
        }
    }

    /// The touchpad does not do what it has promised.
    pub const fn is_confused(&self) -> bool {
        self.wrong > MOST_WRONG
    }

    /// Whether [`Self::tick`] must be called soon.
    pub const fn waits(&self) -> bool {
        self.hand.release.is_some()
    }

    /// Ends a tap when it is time.
    pub fn tick(&mut self, now: u64, out: &mut dyn FnMut(Report)) {
        self.hand.tick(now, out);
    }

    /// Takes the next byte.
    pub fn byte(&mut self, byte: u8, now: u64, out: &mut dyn FnMut(Report)) {
        // These packets have almost nothing that shows where one starts, except the time.
        let is_late = now.saturating_sub(core::mem::replace(&mut self.heard, now)) > PAUSE_MS;
        if is_late && matches!(self.maker, Maker::Clickpad(_)) {
            self.received = 0;
        }
        let fits = match &self.maker {
            Maker::Synaptics => synaptics::fits(byte, self.received),
            Maker::Elantech(pad) => pad.fits(&self.packet, self.received, byte),
            Maker::Alps(pad) => pad.fits(&self.packet, self.received, byte),
            Maker::Clickpad(pad) => pad.fits(self.received, byte),
        };
        // Out of step: wait for the start of a packet.
        if !fits {
            self.received = 0;
            self.wrong += 1;
            return;
        }
        self.packet[self.received] = byte;
        self.received += 1;
        let length = match &self.maker {
            Maker::Synaptics | Maker::Clickpad(_) => LENGTH,
            Maker::Elantech(pad) => pad.length(),
            Maker::Alps(pad) => pad.length(&self.packet),
        };
        if self.received < length {
            return;
        }
        (self.received, self.wrong) = (0, 0);
        let event = match &mut self.maker {
            Maker::Synaptics => synaptics::packet(&self.packet),
            Maker::Elantech(pad) => pad.packet(&self.packet),
            Maker::Clickpad(pad) => pad.packet(&self.packet),
            Maker::Alps(pad) => {
                if pad.is_split(&self.packet) {
                    self.received = 3;
                }
                pad.packet(&self.packet)
            }
        };
        match event {
            Event::Nothing => {}
            Event::Touch(frame) => self.hand.frame(&frame, now, out),
            Event::Stick { x, y, buttons } => self.hand.stick((x, y), buttons, out),
        }
    }
}

/// What the fingers do.
#[derive(Debug)]
struct Hand {
    contact: Option<Contact>,
    /// Touches that start behind this place scroll.
    edge: i32,
    /// Movement that was less than a pixel or a step of the wheel.
    rest: (i32, i32),
    scrolled: i32,
    /// Buttons of the pad, those of its stick, and the one that a tap holds.
    buttons: u8,
    of_stick: u8,
    tapped: u8,
    /// When that is released, unless another touch drags.
    release: Option<u64>,
}

impl Hand {
    const fn new(edge: i32) -> Self {
        Self {
            contact: None,
            edge,
            rest: (0, 0),
            scrolled: 0,
            buttons: 0,
            of_stick: 0,
            tapped: 0,
            release: None,
        }
    }

    fn tick(&mut self, now: u64, out: &mut dyn FnMut(Report)) {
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
            buttons: self.buttons | self.of_stick | self.tapped,
            ..report
        });
    }

    fn stick(&mut self, way: (i16, i16), buttons: Option<u8>, out: &mut dyn FnMut(Report)) {
        let buttons = buttons.unwrap_or(self.of_stick);
        if way != (0, 0) || buttons != self.of_stick {
            self.of_stick = buttons;
            self.report(
                Report {
                    x: way.0,
                    y: way.1,
                    ..Report::default()
                },
                out,
            );
        }
    }

    fn frame(&mut self, frame: &Frame, now: u64, out: &mut dyn FnMut(Report)) {
        self.tick(now, out);
        if frame.buttons != self.buttons {
            self.buttons = frame.buttons;
            self.report(Report::default(), out);
        }
        match (self.contact, frame.fingers) {
            (None, 0) => {}
            (Some(contact), 0) => self.end(contact, now, out),
            (None, _) => self.begin(frame, now),
            (Some(contact), fingers) => self.movement(contact, fingers, frame.place, out),
        }
    }

    fn begin(&mut self, frame: &Frame, now: u64) {
        // This touch drags what the tap holds.
        self.release = None;
        let kind = if frame.palm {
            Touch::Ignored
        } else if frame.place.0 > self.edge && self.tapped == 0 {
            Touch::Edge
        } else {
            Touch::Move
        };
        (self.rest, self.scrolled) = ((0, 0), 0);
        self.contact = Some(Contact {
            kind,
            fingers: frame.fingers,
            now: frame.fingers,
            start: now,
            moved: 0,
            last: frame.place,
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
        let held = self.buttons | self.of_stick | self.tapped != 0;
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
