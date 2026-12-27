//! Events that a program has not read yet.

use libdelta::delta_abi::{DesktopPacket, KeyCode};

/// Enough for a program that is busy for a while and somebody who types on.
const LENGTH: usize = 128;

#[derive(Clone, Copy)]
pub struct Event {
    pub kind: KeyCode,
    pub ch: u8,
    /// Position in the window.
    pub x: i32,
    pub y: i32,
}

impl Event {
    pub const fn key(kind: KeyCode, ch: u8) -> Self {
        Self {
            kind,
            ch,
            x: 0,
            y: 0,
        }
    }

    pub fn packet(self) -> DesktopPacket {
        let mut packet = DesktopPacket::empty();
        packet.key_kind = self.kind as u8;
        packet.key_ch = self.ch;
        packet.set_pointer_xy(self.x as u32, self.y as u32);
        packet
    }
}

pub struct Queue {
    events: [Event; LENGTH],
    start: usize,
    len: usize,
}

impl Queue {
    pub const fn new() -> Self {
        Self {
            events: [Event::key(KeyCode::None, 0); LENGTH],
            start: 0,
            len: 0,
        }
    }

    /// Drops the event when full. Only the last position of a movement is kept.
    pub fn push(&mut self, event: Event) {
        let at = |i: usize| (self.start + i) % LENGTH;
        if event.kind == KeyCode::PointerDrag
            && self.len > 0
            && self.events[at(self.len - 1)].kind == KeyCode::PointerDrag
        {
            self.events[at(self.len - 1)] = event;
        } else if self.len < LENGTH {
            self.events[at(self.len)] = event;
            self.len += 1;
        }
    }

    pub fn pop(&mut self) -> Option<Event> {
        let event = self.events[self.start];
        self.len = self.len.checked_sub(1)?;
        self.start = (self.start + 1) % LENGTH;
        Some(event)
    }
}
