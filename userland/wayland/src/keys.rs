//! Keys: USB numbers, which the desktop sends, as the numbers of Linux, which Wayland sends.

/// Numbers of Linux (`KEY_*`) from USB usage 4 on.
const CODES: [u8; 98] = [
    30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, // A to M
    49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44, // N to Z
    2, 3, 4, 5, 6, 7, 8, 9, 10, 11, // 1 to 0
    28, 1, 14, 15, 57, // Enter, Esc, Backspace, Tab, Space
    12, 13, 26, 27, 43, 43, 39, 40, 41, 51, 52, 53, 58, // - to Caps Lock
    59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 87, 88, // F1 to F12
    99, 70, 119, 110, 102, 104, 111, 107, 109, // Print to Page Down
    106, 105, 108, 103, // Right, Left, Down, Up
    69, 98, 55, 74, 78, 96, 79, 80, 81, 75, 76, 77, 71, 72, 73, 82, 83, // Number pad
    86, 127, // The key next to the left Shift, Menu
];

/// Left Ctrl, Shift, Alt and Super, then the right ones, from USB usage 0xE0 on.
const HELD: [u8; 8] = [29, 42, 56, 125, 97, 54, 100, 126];

pub fn linux(usage: u8) -> Option<u32> {
    let code = match usage {
        0xE0..=0xE7 => HELD.get(usize::from(usage - 0xE0)),
        _ => CODES.get(usize::from(usage.checked_sub(4)?)),
    };
    code.map(|code| u32::from(*code))
}

pub const CAPS_LOCK: u32 = 58;

/// Bits of the modifiers in `keymap.xkb`.
const LOCK: u32 = 2;
const NUMBERS: u32 = 16;

fn modifier(key: u32) -> u32 {
    match key {
        42 | 54 => 1,
        29 | 97 => 4,
        56 => 8,
        125 | 126 => 64,
        100 => 128,
        _ => 0,
    }
}

/// Keys that are down, and the locks.
#[derive(Default)]
pub struct Keys {
    pub down: alloc::vec::Vec<u32>,
    pub caps: bool,
}

impl Keys {
    /// A key went down or up. Returns whether that is new: a held key repeats.
    pub fn change(&mut self, key: u32, down: bool) -> bool {
        let place = self.down.iter().position(|k| *k == key);
        match (place, down) {
            (None, true) => self.down.push(key),
            (Some(place), false) => {
                self.down.swap_remove(place);
            }
            _ => return false,
        }
        self.caps ^= down && key == CAPS_LOCK;
        true
    }

    /// Modifiers that are held, and those that are locked. The number pad always has numbers.
    pub fn modifiers(&self) -> (u32, u32) {
        let held = self.down.iter().fold(0, |all, key| all | modifier(*key));
        (held, NUMBERS | if self.caps { LOCK } else { 0 })
    }
}
