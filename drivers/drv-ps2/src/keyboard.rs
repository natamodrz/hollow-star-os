//! Translates scan codes (set 1) to key events, for the US layout with Polish letters.

use libdelta::delta_abi::{
    ARROW_SHIFT, KbdPacket, KeyCode, MEDIA_NEXT, MEDIA_PLAY, MEDIA_PREVIOUS, MEDIA_STOP,
    VOLUME_DOWN, VOLUME_MUTE, VOLUME_UP, encode_key_char,
    power::{BRIGHTNESS_DOWN, BRIGHTNESS_UP},
    scancode,
};

use crate::Queue;

const RELEASED: u8 = 1 << 7;
const EXTENDED: u8 = 0xE0;
/// Starts the code of the Pause key, which is ignored.
const PAUSE: u8 = 0xE1;

const LEFT_SHIFT: u8 = 0x2A;
const RIGHT_SHIFT: u8 = 0x36;
const CTRL: u8 = 0x1D;
const ALT: u8 = 0x38;
const CAPS_LOCK: u8 = 0x3A;
const F4: u8 = 0x3E;
const LEFT_SUPER: u8 = 0x5B;
const RIGHT_SUPER: u8 = 0x5C;

/// Characters by scan code, without and with Shift. `\0` is not a character.
const PLAIN: &[u8; 58] = b"\0\x001234567890-=\0\0qwertyuiop[]\0\0asdfghjkl;'`\0\\zxcvbnm,./\0*\0 ";
const SHIFTED: &[u8; 58] =
    b"\0\x00!@#$%^&*()_+\0\0QWERTYUIOP{}\0\0ASDFGHJKL:\"~\0|ZXCVBNM<>?\0*\0 ";
/// Polish letters of the keys that have one, typed with the right Alt key, in ISO 8859-2.
const POLISH: [(u8, [u8; 2]); 9] = [
    (b'a', [0xB1, 0xA1]),
    (b'c', [0xE6, 0xC6]),
    (b'e', [0xEA, 0xCA]),
    (b'l', [0xB3, 0xA3]),
    (b'n', [0xF1, 0xD1]),
    (b'o', [0xF3, 0xD3]),
    (b's', [0xB6, 0xA6]),
    (b'x', [0xBC, 0xAC]),
    (b'z', [0xBF, 0xAF]),
];
/// Special characters typed with Right Alt (+ Shift) on keys that do not clash with [`POLISH`].
const SPECIAL: [(u8, [char; 2]); 26] = [
    (b'-', ['–', '—']),
    (b'=', ['≠', '±']),
    (b'[', ['«', '‹']),
    (b']', ['»', '›']),
    (b'\'', ['’', '”']),
    (b';', ['‘', '“']),
    (b',', ['„', '≤']),
    (b'.', ['…', '≥']),
    (b'/', ['÷', '¿']),
    (b'1', ['¡', '✓']),
    (b'2', ['²', '³']),
    (b'3', ['£', '¥']),
    (b'4', ['€', '¢']),
    (b'5', ['½', '¼']),
    (b'6', ['¾', '°']),
    (b'7', ['§', '¶']),
    (b'8', ['•', '×']),
    (b'9', ['©', '®']),
    (b'0', ['°', '•']),
    (b'b', ['ß', 'ß']),
    (b'm', ['µ', 'µ']),
    (b'q', ['©', '©']),
    (b'r', ['®', '®']),
    (b't', ['™', '™']),
    (b'v', ['✓', '✓']),
    (b'y', ['¥', '¥']),
];
/// Number pad, from scan code `0x47`.
const NUMBER_PAD: &[u8; 13] = b"789-456+1230.";

pub struct Keyboard {
    pub events: Queue<KbdPacket, 64>,
    extended: bool,
    /// Bytes of the Pause key to skip.
    skip: u8,
    shift: bool,
    ctrl: bool,
    alt: bool,
    right_alt: bool,
    caps_lock: bool,
    /// Super is held, and no other key was pressed since.
    only_super: bool,
    left_super: bool,
    right_super: bool,
}

impl Default for Keyboard {
    fn default() -> Self {
        Self {
            events: Queue::new(KbdPacket {
                kind: 0,
                ch: 0,
                _pad: [0; 2],
            }),
            extended: false,
            skip: 0,
            shift: false,
            ctrl: false,
            alt: false,
            right_alt: false,
            caps_lock: false,
            only_super: false,
            left_super: false,
            right_super: false,
        }
    }
}

impl Keyboard {
    pub fn byte(&mut self, byte: u8) {
        if self.skip > 0 {
            self.skip -= 1;
        } else if byte == PAUSE {
            self.skip = 2;
        } else if byte == EXTENDED {
            self.extended = true;
        } else {
            let extended = core::mem::take(&mut self.extended);
            self.key(byte & !RELEASED, byte & RELEASED == 0, extended);
        }
    }

    pub fn key(&mut self, code: u8, pressed: bool, extended: bool) {
        // Every key going down and up, for games; the desktop passes them only to windows that ask.
        let fake_shift = extended && matches!(code, LEFT_SHIFT | RIGHT_SHIFT);
        let usage = scancode::usage(code, extended);
        if usage != 0 && !fake_shift {
            let kind = if pressed {
                KeyCode::KeyDown
            } else {
                KeyCode::KeyUp
            };
            self.send(kind, usage);
        }
        match (code, extended) {
            (LEFT_SHIFT | RIGHT_SHIFT, false) => self.shift = pressed,
            // An extended Shift is a side effect of other keys.
            (LEFT_SHIFT | RIGHT_SHIFT, true) => {}
            (CTRL, _) => self.ctrl = pressed,
            (ALT, false) => self.alt = pressed,
            (ALT, true) => self.right_alt = pressed,
            (LEFT_SUPER | RIGHT_SUPER, true) => {
                if code == LEFT_SUPER {
                    self.left_super = pressed;
                } else {
                    self.right_super = pressed;
                }
                if !pressed && self.only_super {
                    self.send(KeyCode::Super, 0);
                }
                self.only_super = pressed && (self.left_super || self.right_super);
            }
            _ if pressed => {
                self.only_super = false;
                if code == CAPS_LOCK {
                    self.caps_lock = !self.caps_lock;
                } else {
                    self.press(code, extended);
                }
            }
            _ => {}
        }
    }

    /// Keys that mean the same in all programs.
    fn media(&mut self, code: u8) -> bool {
        let (kind, what) = match code | scancode::E {
            // Volume keys of laptops (F1 to F3 of a ThinkPad) and multimedia keyboards.
            scancode::MUTE => (KeyCode::Volume, VOLUME_MUTE),
            scancode::QUIETER => (KeyCode::Volume, VOLUME_DOWN),
            scancode::LOUDER => (KeyCode::Volume, VOLUME_UP),
            scancode::PLAY => (KeyCode::Media, MEDIA_PLAY),
            scancode::STOP => (KeyCode::Media, MEDIA_STOP),
            scancode::NEXT => (KeyCode::Media, MEDIA_NEXT),
            scancode::PREVIOUS => (KeyCode::Media, MEDIA_PREVIOUS),
            scancode::DARKER => (KeyCode::Brightness, BRIGHTNESS_DOWN),
            scancode::BRIGHTER => (KeyCode::Brightness, BRIGHTNESS_UP),
            _ => return false,
        };
        self.send(kind, what);
        true
    }

    fn press(&mut self, code: u8, extended: bool) {
        if extended && self.media(code) {
            return;
        }
        let key = match (code, extended) {
            // Also with the Del of the number pad.
            (0x53, _) if self.ctrl && (self.alt || self.right_alt) => KeyCode::CtrlAltDel,
            (0x01, false) => KeyCode::Esc,
            (0x0E, false) => KeyCode::Backspace,
            (0x0F, false) if self.alt || self.right_alt => KeyCode::AltTab,
            // The next tab of a terminal.
            (0x0F, false) if self.ctrl => return self.send(KeyCode::Ctrl, b'\t'),
            (0x0F, false) => KeyCode::Tab,
            (0x1C, _) => KeyCode::Enter,
            (0x3B, false) => KeyCode::F1,
            (0x3C, false) => KeyCode::F2,
            (F4, false) if self.alt || self.right_alt => KeyCode::CtrlQ,
            // F3 to F10, F11 and F12.
            (0x3D..=0x44, false) => return self.send(KeyCode::Function, code - 0x3D + 3),
            (0x57 | 0x58, false) => return self.send(KeyCode::Function, code - 0x57 + 11),
            (0x48, true) if self.right_alt => return self.send_char('↑'),
            (0x50, true) if self.right_alt => return self.send_char('↓'),
            (0x4B, true) if self.right_alt => return self.send_char('←'),
            (0x4D, true) if self.right_alt => return self.send_char('→'),
            (0x48, true) => KeyCode::Up,
            (0x50, true) => KeyCode::Down,
            (0x4B, true) => KeyCode::Left,
            (0x4D, true) => KeyCode::Right,
            (0x47, true) => KeyCode::Home,
            (0x4F, true) => KeyCode::End,
            (0x53, true) => KeyCode::Delete,
            (0x49, true) => KeyCode::PageUp,
            (0x51, true) => KeyCode::PageDown,
            (0x35, true) => return self.send(KeyCode::Char, b'/'),
            (0x47..0x54, false) => {
                return self.send(KeyCode::Char, NUMBER_PAD[usize::from(code - 0x47)]);
            }
            (_, false) => return self.character(code),
            _ => return,
        };
        let shiftable = matches!(
            key,
            KeyCode::Up | KeyCode::Down | KeyCode::Left | KeyCode::Right | KeyCode::Delete
        );
        self.send(
            key,
            if shiftable && self.shift {
                ARROW_SHIFT
            } else {
                0
            },
        );
    }

    fn character(&mut self, code: u8) {
        let find = |table: &[u8]| table.get(usize::from(code)).copied().unwrap_or(0);
        let plain = find(PLAIN);
        if plain == 0 {
            return;
        }
        if (self.left_super || self.right_super) && plain.is_ascii_lowercase() {
            return self.send(KeyCode::SuperLetter, plain);
        }
        if self.ctrl {
            let key = match plain {
                b'a' => KeyCode::CtrlA,
                b'c' => KeyCode::CtrlC,
                b'f' => KeyCode::CtrlF,
                b'n' => KeyCode::CtrlN,
                b'q' => KeyCode::CtrlQ,
                b's' => KeyCode::CtrlS,
                b'v' => KeyCode::CtrlV,
                b'x' => KeyCode::CtrlX,
                b'y' => KeyCode::CtrlY,
                b'z' => KeyCode::CtrlZ,
                // Terminals need the others too (Ctrl+D, Ctrl+U, ...), and for themselves those with
                // Shift, which are large letters.
                b'a'..=b'z' if self.shift => {
                    return self.send(KeyCode::Ctrl, plain.to_ascii_uppercase());
                }
                b'a'..=b'z' | b'\\' => return self.send(KeyCode::Ctrl, plain),
                _ => return,
            };
            return self.send(key, 0);
        }
        let upper = self.shift != (self.caps_lock && plain.is_ascii_lowercase());
        if self.right_alt {
            if let Some((_, letters)) = POLISH.iter().find(|p| p.0 == plain) {
                return self.send(KeyCode::Char, letters[usize::from(upper)]);
            }
            if let Some((_, symbols)) = SPECIAL.iter().find(|p| p.0 == plain) {
                return self.send_char(symbols[usize::from(self.shift)]);
            }
        }
        self.send(KeyCode::Char, if upper { find(SHIFTED) } else { plain });
    }

    fn send_char(&mut self, ch: char) {
        if let Some(byte) = encode_key_char(ch) {
            self.send(KeyCode::Char, byte);
        }
    }

    fn send(&mut self, kind: KeyCode, ch: u8) {
        self.events.push(KbdPacket {
            kind: kind as u8,
            ch,
            _pad: [0; 2],
        });
    }
}
