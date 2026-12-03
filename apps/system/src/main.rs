#![no_std]
#![no_main]

//! Shows the computer, its memory and its disks.

use core::fmt::{self, Write};

use libdelta::delta_abi::KeyCode;
use libdelta::{Result, fs, println, sys_caps};
use libdelta_ui::client::{Event, Window};
use libdelta_ui::{ACCENT, BG, Canvas, MUTED, PANEL_ALT, Rect, TEXT, font};

const WIDTH: usize = 440;
const HEIGHT: usize = 330;
const MARGIN: i32 = 22;
const VALUES: i32 = 130;

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let mut window = match Window::open("System", WIDTH, HEIGHT) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    loop {
        if draw(&mut window.canvas()).is_err() {
            return 1;
        }
        window.present();
        if window.event(1000) == Some(Event::Key(KeyCode::Esc, 0)) {
            return 0;
        }
    }
}

fn draw(canvas: &mut Canvas) -> Result<()> {
    let caps = sys_caps()?;
    let mib = |bytes: u64| bytes / (1024 * 1024);
    canvas.fill(canvas.clip(), BG);
    canvas.text(&font::TITLE, MARGIN, 20, "★", ACCENT);
    canvas.text(&font::TITLE, MARGIN + 30, 20, "Hollow Star OS", TEXT);

    let mut y = 62;
    let mut line = |canvas: &mut Canvas, name: &str, value: fmt::Arguments, used: Option<u64>| {
        let mut text = Text::default();
        let _ = text.write_fmt(value);
        canvas.text(&font::TEXT, MARGIN, y, name, MUTED);
        canvas.text(&font::TEXT, VALUES, y, text.get(), TEXT);
        y += 24;
        if let Some(percent) = used {
            let bar = Rect::new(VALUES, y - 5, canvas.width() - VALUES - MARGIN, 6);
            canvas.rounded(bar, 3, PANEL_ALT, 255);
            let part = Rect::new(bar.x, bar.y, (bar.w as u64 * percent / 100) as i32, bar.h);
            canvas.rounded(part, 3, ACCENT, 255);
            y += 14;
        }
    };
    let version = env!("CARGO_PKG_VERSION");
    let bits = usize::BITS;
    line(
        canvas,
        "Version",
        format_args!("{version} ({bits}-bit)"),
        None,
    );
    line(
        canvas,
        "Computer",
        format_args!("{}", caps.board_name_str()),
        None,
    );
    line(
        canvas,
        "Processors",
        format_args!("{}", caps.cpu_count),
        None,
    );
    let seconds = caps.uptime_ms / 1000;
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    let seconds = seconds % 60;
    line(
        canvas,
        "Running for",
        format_args!("{hours}:{minutes:02}:{seconds:02}"),
        None,
    );
    let (free, total) = (caps.ram_free_bytes, caps.ram_total_bytes);
    let usage = |free: u64, total: u64| Some(100 - free.min(total) * 100 / total.max(1));
    let text = format_args!("{} MiB free of {} MiB", mib(free), mib(total));
    line(canvas, "Memory", text, usage(free, total));
    let _ = fs::partitions(|disk| {
        let (free, total) = (disk.free_bytes, disk.total_bytes);
        let text = format_args!("{} MiB free of {} MiB", mib(free), mib(total));
        line(canvas, disk.path, text, usage(free, total));
    });
    Ok(())
}

/// Short text without a heap. Cuts off what does not fit.
struct Text {
    bytes: [u8; 80],
    len: usize,
}

impl Default for Text {
    fn default() -> Self {
        Self {
            bytes: [0; 80],
            len: 0,
        }
    }
}

impl Text {
    fn get(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl Write for Text {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let place = self.bytes.get_mut(self.len..self.len + text.len());
        place.ok_or(fmt::Error)?.copy_from_slice(text.as_bytes());
        self.len += text.len();
        Ok(())
    }
}
