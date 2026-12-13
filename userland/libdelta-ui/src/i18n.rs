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

/// Typed character. Keyboards send ASCII, ISO 8859-2 Polish letters, or `SPECIAL_KEY_CHARS`.
pub fn character(code: u8) -> char {
    delta_abi::decode_key_char(code)
}
