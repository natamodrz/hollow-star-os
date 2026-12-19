//! Translates reports of keyboards and mice for the input server (`svc.kbd`).

use libdelta::delta_abi::{
    IpcMessage, MSG_KBD_USB_KEY, MSG_KBD_USB_POINTER, POINTER_FLAG_ABSOLUTE, POINTER_FLAG_PRESENT,
    POINTER_FLAG_REPORT, PointerPacket, SVC_KBD, pack_msg,
    scancode::{CODES, MODIFIERS},
};
use libdelta::{port_call, service_lookup, uptime_ms};

use crate::hid::Moved;

const REPEAT_AFTER_MS: u64 = 450;
const REPEAT_MS: u64 = 35;

#[derive(Default)]
pub struct Keyboard {
    last: [u8; 8],
    /// Held key and the time when it counts as pressed again.
    repeat: Option<(u8, u64)>,
}

impl Keyboard {
    pub fn report(&mut self, report: [u8; 8]) {
        const TOO_MANY_KEYS: u8 = 1;
        if report[2] == TOO_MANY_KEYS {
            return;
        }
        for (i, code) in MODIFIERS.into_iter().enumerate() {
            let is_held = |report: [u8; 8]| report[0] & 1 << i != 0;
            if is_held(report) != is_held(self.last) {
                key(code, is_held(report));
            }
        }
        for usage in self.last[2..].iter().filter(|u| !report[2..].contains(u)) {
            self.repeat = self.repeat.filter(|repeat| Some(repeat.0) != code(*usage));
            code(*usage).inspect(|code| key(*code, false));
        }
        for usage in report[2..].iter().filter(|u| !self.last[2..].contains(u)) {
            if let Some(code) = code(*usage) {
                key(code, true);
                self.repeat = Some((code, uptime_ms() + REPEAT_AFTER_MS));
            }
        }
        self.last = report;
    }

    pub fn repeat(&mut self) {
        const CAPS_LOCK: u8 = 0x3A;
        let now = uptime_ms();
        if let Some((code, next)) = &mut self.repeat
            && now >= *next
            && *code != CAPS_LOCK
        {
            key(*code, true);
            *next = now + REPEAT_MS;
        }
    }
}

fn code(usage: u8) -> Option<u8> {
    let code = CODES.get(usize::from(usage.checked_sub(4)?)).copied();
    code.filter(|code| *code != 0)
}

fn key(code: u8, pressed: bool) {
    send(&IpcMessage::from_bytes(
        MSG_KBD_USB_KEY,
        &[code, pressed.into()],
    ));
}

pub fn mouse(moved: Moved) {
    let absolute = if moved.absolute {
        POINTER_FLAG_ABSOLUTE
    } else {
        0
    };
    let packet = PointerPacket {
        x: moved.x,
        y: moved.y,
        wheel: moved.wheel,
        buttons: moved.buttons & 0b111,
        flags: POINTER_FLAG_PRESENT | POINTER_FLAG_REPORT | absolute,
        _pad: 0,
    };
    send(&pack_msg(MSG_KBD_USB_POINTER, &packet));
}

fn send(msg: &IpcMessage) {
    let _ = service_lookup(SVC_KBD).and_then(|port| port_call(port, msg));
}
