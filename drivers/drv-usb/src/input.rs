//! Translates reports of keyboards and mice for the input server (`svc.kbd`).

use libdelta::delta_abi::{
    IpcMessage, MSG_KBD_USB_KEY, MSG_KBD_USB_POINTER, POINTER_FLAG_PRESENT, POINTER_FLAG_REPORT,
    PointerPacket, SVC_KBD, pack_msg,
};
use libdelta::{port_call, service_lookup, uptime_ms};

/// Marks keys that have two codes on PS/2 keyboards.
const E: u8 = 1 << 7;
/// PS/2 codes of the keys, from USB code 4.
const CODES: [u8; 126] = [
    0x1E,
    0x30,
    0x2E,
    0x20,
    0x12,
    0x21,
    0x22,
    0x23,
    0x17,
    0x24,
    0x25,
    0x26,
    0x32, // A to M
    0x31,
    0x18,
    0x19,
    0x10,
    0x13,
    0x1F,
    0x14,
    0x16,
    0x2F,
    0x11,
    0x2D,
    0x15,
    0x2C, // N to Z
    0x02,
    0x03,
    0x04,
    0x05,
    0x06,
    0x07,
    0x08,
    0x09,
    0x0A,
    0x0B, // 1 to 0
    0x1C,
    0x01,
    0x0E,
    0x0F,
    0x39, // Enter, Esc, Backspace, Tab, Space
    0x0C,
    0x0D,
    0x1A,
    0x1B,
    0x2B,
    0x2B,
    0x27,
    0x28,
    0x29,
    0x33,
    0x34,
    0x35,
    0x3A, // - to Caps Lock
    0x3B,
    0x3C,
    0x3D,
    0x3E,
    0x3F,
    0x40,
    0x41,
    0x42,
    0x43,
    0x44,
    0x57,
    0x58, // F1 to F12
    0,
    0,
    0,
    0x52 | E,
    0x47 | E,
    0x49 | E,
    0x53 | E,
    0x4F | E,
    0x51 | E, // Print to Page Down
    0x4D | E,
    0x4B | E,
    0x50 | E,
    0x48 | E, // Right, Left, Down, Up
    0x45,
    0x35 | E,
    0x37,
    0x4A,
    0x4E,
    0x1C | E, // Number pad
    0x4F,
    0x50,
    0x51,
    0x4B,
    0x4C,
    0x4D,
    0x47,
    0x48,
    0x49,
    0x52,
    0x53,
    0x56,
    0x5D | E,
    // Usages 0x66 to 0x7E have no PS/2 key here.
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0x20 | E,
    0x30 | E,
    0x2E | E, // Mute, louder, quieter
];
/// The keys in the first byte of a report: Ctrl, Shift, Alt and Super, left and right.
const MODIFIERS: [u8; 8] = [
    0x1D,
    0x2A,
    0x38,
    0x5B | E,
    0x1D | E,
    0x36,
    0x38 | E,
    0x5C | E,
];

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

/// Buttons, movement to the right and down, and the wheel.
pub fn mouse((buttons, x, y, wheel): (u8, i16, i16, i8)) {
    let packet = PointerPacket {
        x,
        y,
        wheel,
        buttons: buttons & 0b111,
        flags: POINTER_FLAG_PRESENT | POINTER_FLAG_REPORT,
        _pad: 0,
    };
    send(&pack_msg(MSG_KBD_USB_POINTER, &packet));
}

fn send(msg: &IpcMessage) {
    let _ = service_lookup(SVC_KBD).and_then(|port| port_call(port, msg));
}
