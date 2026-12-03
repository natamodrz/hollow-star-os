#![no_std]
#![no_main]

//! Shows the computer, its memory and its disks.

use core::fmt::{self, Write};

use libdelta::delta_abi::{
    AudioPacket, IpcMessage, KeyCode, MSG_AUDIO_STATUS, SVC_AUDIO, errno, unpack_msg,
};
use libdelta::{Result, fs, port_call, println, service_lookup, sys_caps};
use libdelta_ui::client::{Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::{ACCENT, BG, Canvas, MUTED, PANEL_ALT, Rect, TEXT, Text, font};

const WIDTH: usize = 440;
const HEIGHT: usize = 354;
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
        if window.event(1000) == Some(Event::Key(KeyCode::Esc, '\0')) {
            return 0;
        }
    }
}

fn sound_status() -> Result<AudioPacket> {
    let reply = port_call(
        service_lookup(SVC_AUDIO)?,
        &IpcMessage::new(MSG_AUDIO_STATUS),
    )?;
    unpack_msg(&reply).ok_or(errno::EIO)
}

fn draw(canvas: &mut Canvas) -> Result<()> {
    let caps = sys_caps()?;
    let mib = |bytes: u64| bytes / (1024 * 1024);
    canvas.fill(canvas.clip(), BG);
    canvas.text(&font::TITLE, MARGIN, 20, "★", ACCENT);
    canvas.text(&font::TITLE, MARGIN + 30, 20, "Hollow Star OS", TEXT);

    let mut y = 62;
    let mut line = |canvas: &mut Canvas, name: &str, value: fmt::Arguments, used: Option<u64>| {
        let mut text = Text::<80>::default();
        let _ = text.write_fmt(value);
        canvas.text(&font::TEXT, MARGIN, y, name, MUTED);
        canvas.text(&font::TEXT, VALUES, y, &text, TEXT);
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
        tr("Version", "Wersja"),
        format_args!("{version} ({bits}-bit)"),
        None,
    );
    line(
        canvas,
        tr("Computer", "Komputer"),
        format_args!("{}", caps.board_name_str()),
        None,
    );
    line(
        canvas,
        tr("Processors", "Procesory"),
        format_args!("{}", caps.cpu_count),
        None,
    );
    let seconds = caps.uptime_ms / 1000;
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    let seconds = seconds % 60;
    line(
        canvas,
        tr("Running for", "Czas pracy"),
        format_args!("{hours}:{minutes:02}:{seconds:02}"),
        None,
    );
    let (free, total) = (caps.ram_free_bytes, caps.ram_total_bytes);
    let free_of = tr("free of", "wolne z");
    let usage = |free: u64, total: u64| Some(100 - free.min(total) * 100 / total.max(1));
    let text = format_args!("{} MiB {free_of} {} MiB", mib(free), mib(total));
    line(canvas, tr("Memory", "Pamięć"), text, usage(free, total));
    let mut sound = Text::<48>::default();
    let _ = match sound_status() {
        Ok(AudioPacket {
            sample_count: 0, ..
        }) => sound.write_str("AC'97"),
        Ok(status) => {
            let outputs = tr("outputs", "wyjścia");
            let (codec, count) = (status.sample_count, status.duration_ms);
            write!(
                sound,
                "HD Audio {:04X}:{:04X}, {outputs}: {count}",
                codec >> 16,
                codec & 0xFFFF
            )
        }
        Err(_) => sound.write_str(tr("none", "brak")),
    };
    line(
        canvas,
        tr("Sound", "Dźwięk"),
        format_args!("{}", &*sound),
        None,
    );
    let _ = fs::partitions(|disk| {
        let (free, total) = (disk.free_bytes, disk.total_bytes);
        let text = format_args!("{} MiB {free_of} {} MiB", mib(free), mib(total));
        line(canvas, disk.path, text, usage(free, total));
    });
    Ok(())
}
