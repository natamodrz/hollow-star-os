//! PS/2 scan codes (set 1) and USB HID keyboard usages (Standard edition).
//!
//! The USB driver turns usages into set-1 codes for the input server; the input server turns
//! set-1 codes back into usages for [`crate::KeyCode::KeyDown`] / [`crate::KeyCode::KeyUp`],
//! which carry the usage (the same numbers as SDL scancodes) in `ch`.

/// Marks keys that have two codes on PS/2 keyboards (the `0xE0` prefix).
pub const E: u8 = 1 << 7;
// Multimedia keys. Laptops and PS/2 keyboards send the same codes, except the last two.
pub const MUTE: u8 = 0x20 | E;
pub const QUIETER: u8 = 0x2E | E;
pub const LOUDER: u8 = 0x30 | E;
pub const PLAY: u8 = 0x22 | E;
pub const STOP: u8 = 0x24 | E;
pub const NEXT: u8 = 0x19 | E;
pub const PREVIOUS: u8 = 0x10 | E;
/// Codes of our own for the brightness keys of USB keyboards. Laptops tell about theirs in another
/// way (ACPI).
pub const DARKER: u8 = 0x6F | E;
pub const BRIGHTER: u8 = 0x70 | E;
/// Left Super / Windows / tablet bezel Home button (`0xE0 0x5B`).
pub const SUPER: u8 = 0x5B | E;

/// PS/2 codes of the keys, from USB code 4.
pub const CODES: [u8; 126] = [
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
pub const MODIFIERS: [u8; 8] = [
    0x1D,
    0x2A,
    0x38,
    0x5B | E,
    0x1D | E,
    0x36,
    0x38 | E,
    0x5C | E,
];

/// The USB usage of the set-1 code `code` (with the `0xE0` prefix if `extended`), or 0.
pub const fn usage(code: u8, extended: bool) -> u8 {
    let code = if extended { code | E } else { code };
    let mut i = 0;
    while i < MODIFIERS.len() {
        if MODIFIERS[i] == code {
            return 0xE0 + i as u8;
        }
        i += 1;
    }
    let mut i = 0;
    while i < CODES.len() {
        if CODES[i] == code && code != 0 {
            return i as u8 + 4;
        }
        i += 1;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set1_codes_give_usages() {
        assert_eq!(usage(0x1E, false), 0x04); // A
        assert_eq!(usage(0x11, false), 0x1A); // W
        assert_eq!(usage(0x39, false), 0x2C); // Space
        assert_eq!(usage(0x01, false), 0x29); // Esc
        assert_eq!(usage(0x48, true), 0x52); // Up arrow
        assert_eq!(usage(0x48, false), 0x60); // Keypad 8
        assert_eq!(usage(0x1D, false), 0xE0); // Left Ctrl
        assert_eq!(usage(0x38, true), 0xE6); // Right Alt
        assert_eq!(usage(0x2B, false), 0x31); // Backslash, not the second key with this code
        assert_eq!(usage(0x7F, false), 0);
    }

    #[test]
    fn every_usage_comes_back() {
        for (i, code) in CODES.iter().enumerate() {
            if *code != 0 && i + 4 != 0x32 {
                assert_eq!(usize::from(usage(code & !E, code & E != 0)), i + 4);
            }
        }
    }
}
