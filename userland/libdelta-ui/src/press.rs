//! Places of buttons, so that a window can show the one under the pointer as pressed while the
//! button of the mouse is held, in every program and without a sound.
//!
//! [`crate::Canvas::rounded`] notes the rounded shapes that look like buttons while a program
//! draws; [`crate::client::Window`] takes them when it shows the picture.

use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use crate::Rect;
use crate::theme::{BG, BORDER, PANEL};

const COUNT: usize = 96;

/// Being drawn, and shown on the screen.
static DRAWN: [AtomicU64; COUNT] = [const { AtomicU64::new(0) }; COUNT];
static DRAWN_LEN: AtomicUsize = AtomicUsize::new(0);
static SHOWN: [AtomicU64; COUNT] = [const { AtomicU64::new(0) }; COUNT];
static SHOWN_LEN: AtomicUsize = AtomicUsize::new(0);
static PAUSED: AtomicBool = AtomicBool::new(false);

/// Runs `f` without recording drawn rounded shapes as press-darkened buttons (e.g. popup menus).
pub fn without_buttons<T>(f: impl FnOnce() -> T) -> T {
    let was = PAUSED.swap(true, Ordering::Relaxed);
    let out = f();
    PAUSED.store(was, Ordering::Relaxed);
    out
}

/// x, y, width and height of 12 bits each, and the radius.
fn pack(area: Rect, radius: i32) -> u64 {
    let part = |v: i32| (v.clamp(0, 0xFFF)) as u64;
    part(area.x) | part(area.y) << 12 | part(area.w) << 24 | part(area.h) << 36 | part(radius) << 48
}

fn unpack(value: u64) -> (Rect, i32) {
    let part = |shift: u32| ((value >> shift) & 0xFFF) as i32;
    (Rect::new(part(0), part(12), part(24), part(36)), part(48))
}

/// Notes a shape of `color` (before the theme changes it) that may be a button.
pub fn note(area: Rect, radius: i32, color: u32, alpha: u8) {
    if PAUSED.load(Ordering::Relaxed) {
        return;
    }
    let sized = (14..=60).contains(&area.h) && (14..=360).contains(&area.w);
    let plain = [0, BG, PANEL, BORDER].contains(&color);
    if !sized || plain || alpha < 90 || area.x < 0 || area.y < 0 {
        return;
    }
    let len = DRAWN_LEN.load(Ordering::Relaxed);
    DRAWN[len % COUNT].store(pack(area, radius), Ordering::Relaxed);
    DRAWN_LEN.store(len + 1, Ordering::Relaxed);
}

/// What was drawn is on the screen. `whole`: the picture was drawn from the start.
pub fn shown(whole: bool) {
    let drawn = DRAWN_LEN.swap(0, Ordering::Relaxed).min(COUNT);
    let mut len = if whole {
        0
    } else {
        SHOWN_LEN.load(Ordering::Relaxed)
    };
    for place in &DRAWN[..drawn] {
        SHOWN[len % COUNT].store(place.load(Ordering::Relaxed), Ordering::Relaxed);
        len += 1;
    }
    SHOWN_LEN.store(len, Ordering::Relaxed);
}

/// The smallest button on the screen at a point, and the radius of its corners.
pub fn at(x: i32, y: i32) -> Option<(Rect, i32)> {
    let len = SHOWN_LEN.load(Ordering::Relaxed).min(COUNT);
    SHOWN[..len]
        .iter()
        .map(|place| unpack(place.load(Ordering::Relaxed)))
        .filter(|(area, _)| area.contains(x, y))
        .min_by_key(|(area, _)| area.w * area.h)
}

/// Whether a button is still on the screen.
pub fn still_shown(button: (Rect, i32)) -> bool {
    let len = SHOWN_LEN.load(Ordering::Relaxed).min(COUNT);
    let packed = pack(button.0, button.1);
    SHOWN[..len]
        .iter()
        .any(|place| place.load(Ordering::Relaxed) == packed)
}
