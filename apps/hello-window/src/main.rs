#![no_std]
#![no_main]

//! The smallest program with a window. `tools/new-app.sh` copies it for new programs, and
//! `docs/guides/apps.md` explains it line by line.

use libdelta::delta_abi::KeyCode;
use libdelta::{Result, println};
use libdelta_ui::client::{Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::{ACCENT, BG, MUTED, Rect, TEXT, font};

const WIDTH: i32 = 360;
const HEIGHT: i32 = 180;

/// Where the kernel starts the program. The number is its exit code.
#[unsafe(no_mangle)]
fn delta_main() -> usize {
    match run() {
        Ok(()) => 0,
        Err(code) => {
            println!("Hello Window ended: error {code}");
            1
        }
    }
}

fn run() -> Result<()> {
    let title = tr("Hello Window", "Okno powitalne");
    let mut window = Window::open(title, WIDTH as usize, HEIGHT as usize)?;
    let mut clicks = 0u32;
    loop {
        draw(&mut window, clicks);
        // Waits at most a minute for something to happen.
        match window.event(60_000) {
            Some(Event::Key(KeyCode::Esc, _)) => return Ok(()),
            Some(Event::Click { .. }) => clicks += 1,
            _ => {}
        }
    }
}

fn draw(window: &mut Window, clicks: u32) {
    let mut canvas = window.canvas();
    canvas.fill(canvas.clip(), BG);
    let hello = tr("Hello from Hollow Star OS!", "Witaj w Hollow Star OS!");
    canvas.text(&font::TITLE, 20, 20, hello, ACCENT);
    let mut count = [0u8; 10];
    let count = number(clicks, &mut count);
    canvas.text(&font::TEXT, 20, 70, tr("Clicks:", "Kliknięcia:"), TEXT);
    canvas.text(&font::BOLD, 120, 70, count, TEXT);
    let hint = tr("[Esc] Close", "[Esc] Zamknij");
    canvas.text_centered(
        &font::TEXT,
        Rect::new(0, HEIGHT - 40, WIDTH, 30),
        hint,
        MUTED,
    );
    window.present();
}

/// Writes `value` in decimal into `buffer`.
fn number(mut value: u32, buffer: &mut [u8; 10]) -> &str {
    let mut start = buffer.len();
    loop {
        start -= 1;
        buffer[start] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    core::str::from_utf8(&buffer[start..]).unwrap_or("?")
}
