//! English and Polish texts.

use core::sync::atomic::{AtomicBool, Ordering};

static POLISH: AtomicBool = AtomicBool::new(false);

pub fn set_polish(polish: bool) {
    POLISH.store(polish, Ordering::Relaxed);
}

pub fn polish() -> bool {
    POLISH.load(Ordering::Relaxed)
}

/// Text in the language of the user.
pub fn tr<T>(english: T, polish: T) -> T {
    if self::polish() { polish } else { english }
}

/// Typed character. Keyboards send ISO 8859-2, of which only the Polish letters are used.
pub fn character(code: u8) -> char {
    match code {
        0xA1 => 'Ą',
        0xA3 => 'Ł',
        0xA6 => 'Ś',
        0xAC => 'Ź',
        0xAF => 'Ż',
        0xB1 => 'ą',
        0xB3 => 'ł',
        0xB6 => 'ś',
        0xBC => 'ź',
        0xBF => 'ż',
        0xC6 => 'Ć',
        0xCA => 'Ę',
        0xD1 => 'Ń',
        0xD3 => 'Ó',
        0xE6 => 'ć',
        0xEA => 'ę',
        0xF1 => 'ń',
        0xF3 => 'ó',
        0..128 => code.into(),
        _ => '\0',
    }
}
