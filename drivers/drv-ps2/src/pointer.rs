//! Movement and buttons of a mouse or touchpad.

use libdelta::delta_abi::{POINTER_FLAG_PRESENT, POINTER_FLAG_REPORT, PointerPacket};

use crate::Queue;

const BUTTONS: u8 = 0b111;
/// Set in the first byte of every report.
const ALWAYS_SET: u8 = 1 << 3;
const X_NEGATIVE: u8 = 1 << 4;
const Y_NEGATIVE: u8 = 1 << 5;
const OVERFLOW: u8 = 0b11 << 6;

pub struct Pointer {
    /// Size of a report. `None` without a pointer.
    length: Option<usize>,
    /// There is a mouse, maybe on another bus.
    present: bool,
    report: [u8; 4],
    received: usize,
    events: Queue<PointerPacket, 32>,
}

impl Pointer {
    pub const fn new(length: Option<usize>) -> Self {
        Self {
            length,
            present: length.is_some(),
            report: [0; 4],
            received: 0,
            events: Queue::new(PointerPacket {
                x: 0,
                y: 0,
                wheel: 0,
                buttons: 0,
                flags: 0,
                _pad: 0,
            }),
        }
    }

    pub fn byte(&mut self, byte: u8) {
        // Out of step: wait for the start of a report.
        if self.length.is_none() || self.received == 0 && byte & ALWAYS_SET == 0 {
            return;
        }
        self.report[self.received] = byte;
        self.received += 1;
        if Some(self.received) != self.length {
            return;
        }
        self.received = 0;
        let [first, x, y, wheel] = self.report;
        if first & OVERFLOW != 0 {
            return;
        }
        let signed = |value: u8, negative: u8| {
            i16::from(value) - if first & negative != 0 { 256 } else { 0 }
        };
        self.add(PointerPacket {
            x: signed(x, X_NEGATIVE),
            y: -signed(y, Y_NEGATIVE),
            wheel: if self.length == Some(4) {
                -((wheel << 4) as i8 >> 4)
            } else {
                0
            },
            buttons: first & BUTTONS,
            flags: POINTER_FLAG_PRESENT | POINTER_FLAG_REPORT,
            _pad: 0,
        });
    }

    /// Joins movements, but keeps every change of the buttons.
    pub fn add(&mut self, event: PointerPacket) {
        self.present = true;
        match self.events.last() {
            Some(last) if last.buttons == event.buttons => {
                last.x = last.x.saturating_add(event.x);
                last.y = last.y.saturating_add(event.y);
                last.wheel = last.wheel.saturating_add(event.wheel);
            }
            _ => self.events.push(event),
        }
    }

    pub fn next(&mut self) -> PointerPacket {
        self.events.pop().unwrap_or(PointerPacket {
            flags: if self.present {
                POINTER_FLAG_PRESENT
            } else {
                0
            },
            ..PointerPacket::default()
        })
    }
}
