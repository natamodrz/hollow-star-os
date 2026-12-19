//! Movement and buttons of a mouse or touchpad.

use libdelta::delta_abi::{
    POINTER_FLAG_ABSOLUTE, POINTER_FLAG_PRESENT, POINTER_FLAG_REPORT, POINTER_FLAG_TOUCHPAD,
    PointerPacket,
};

use libtouch::{Report, Touchpad};

use crate::Queue;
use crate::controller::Device;

const BUTTONS: u8 = 0b111;
/// Set in the first byte of every report.
const ALWAYS_SET: u8 = 1 << 3;
const X_NEGATIVE: u8 = 1 << 4;
const Y_NEGATIVE: u8 = 1 << 5;
/// A touchpad that sends so many wrong bytes in a row is no touchpad.
const MOST_WRONG: u32 = 200;
const OVERFLOW: u8 = 0b11 << 6;

pub struct Pointer {
    device: Option<Device>,
    touchpad: Touchpad,
    wrong: u32,
    /// There is a mouse, maybe on another bus.
    present: bool,
    report: [u8; libtouch::LENGTH],
    received: usize,
    events: Queue<PointerPacket, 32>,
}

impl Pointer {
    pub fn new(device: Option<Device>) -> Self {
        Self {
            device,
            touchpad: Touchpad::default(),
            wrong: 0,
            present: device.is_some(),
            report: [0; libtouch::LENGTH],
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

    /// The touchpad does not do what it has promised.
    pub fn is_confused(&self) -> bool {
        self.wrong > MOST_WRONG
    }

    /// Whether a tap must end soon.
    pub fn waits(&self) -> bool {
        self.touchpad.waits()
    }

    pub fn tick(&mut self, now: u64) {
        self.touch(|pad, out| pad.tick(now, out));
    }

    fn touch(&mut self, act: impl FnOnce(&mut Touchpad, &mut dyn FnMut(Report))) {
        let mut pad = core::mem::take(&mut self.touchpad);
        act(&mut pad, &mut |report| {
            self.add(PointerPacket {
                x: report.x,
                y: report.y,
                wheel: report.wheel,
                buttons: report.buttons,
                flags: POINTER_FLAG_PRESENT | POINTER_FLAG_REPORT | POINTER_FLAG_TOUCHPAD,
                _pad: 0,
            });
        });
        self.touchpad = pad;
    }

    pub fn byte(&mut self, byte: u8, now: u64) {
        let (length, fits) = match self.device {
            None => return,
            Some(Device::Touchpad) => (libtouch::LENGTH, libtouch::fits(byte, self.received)),
            Some(Device::Mouse(length)) => (length, self.received > 0 || byte & ALWAYS_SET != 0),
        };
        // Out of step: wait for the start of a report.
        if !fits {
            self.received = 0;
            self.wrong += 1;
            return;
        }
        self.report[self.received] = byte;
        self.received += 1;
        if self.received != length {
            return;
        }
        self.received = 0;
        self.wrong = 0;
        if self.device == Some(Device::Touchpad) {
            let report = self.report;
            return self.touch(|pad, out| pad.packet(report, now, out));
        }
        let [first, x, y, wheel, ..] = self.report;
        if first & OVERFLOW != 0 {
            return;
        }
        let signed = |value: u8, negative: u8| {
            i16::from(value) - if first & negative != 0 { 256 } else { 0 }
        };
        self.add(PointerPacket {
            x: signed(x, X_NEGATIVE),
            y: -signed(y, Y_NEGATIVE),
            wheel: if length == 4 {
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
            Some(last) if last.buttons == event.buttons && last.flags == event.flags => {
                if event.flags & POINTER_FLAG_ABSOLUTE != 0 {
                    (last.x, last.y) = (event.x, event.y);
                } else {
                    last.x = last.x.saturating_add(event.x);
                    last.y = last.y.saturating_add(event.y);
                }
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
