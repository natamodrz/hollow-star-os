#![no_std]
#![no_main]

//! Shows the computer, its memory and its disks, and what hardware was found.

mod diagnostics;

use core::fmt::{self, Write};

use diagnostics::Report;
use guardian_core::signed::{OWN_KEYS, Own};
use libdelta::delta_abi::KeyCode;
use libdelta::{Result, fs, println, sys_caps};
use libdelta_ui::client::{self, Event, Pointer, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::scroll::{self, ScrollBar, View};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
};

const WIDTH: i32 = 520;
const HEIGHT: i32 = 400;
const MARGIN: i32 = 22;
const VALUES: i32 = 150;
/// Below the tabs.
const TOP: i32 = 58;
const LINE: i32 = 22;

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let mut window = match Window::growable("System", WIDTH as usize, HEIGHT as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    window.set_menus(|bar| {
        bar.menu(tr("Edit", "Edycja")).item(
            tr(
                "Copy diagnostic info\tCtrl+C",
                "Kopiuj informacje diagnostyczne\tCtrl+C",
            ),
            KeyCode::CtrlC,
            '\0',
        );
    });
    let mut report = diagnostics::report();
    let mut bar = ScrollBar::default();
    let (mut tab, mut first, mut gen_first, mut gen_total) = (0, 0, 0, 0);
    loop {
        let (width, height) = (window.canvas().width(), window.canvas().height());
        let bar_area = Rect::new(
            width - scroll::WIDTH - 2,
            TOP,
            scroll::WIDTH,
            height - TOP - 8,
        );
        let view = View {
            area: bar_area,
            total: report.lines().count() as i32,
            visible: (height - TOP - 8) / LINE,
            first,
        };
        let canvas = &mut window.canvas();
        canvas.fill(canvas.clip(), BG);
        draw_tabs(canvas, tab);
        let gen_view = if tab == 1 {
            draw_report(canvas, &report, &view);
            view.draw(canvas, bar.held());
            View {
                area: bar_area,
                total: gen_total,
                visible: (height - TOP - 8).max(1),
                first: gen_first,
            }
        } else {
            let clip = canvas.clip();
            canvas.set_clip(clip.intersect(Rect::new(0, TOP, bar_area.x, height - TOP)));
            let Ok(total) = draw(canvas, gen_first) else {
                return 1;
            };
            canvas.set_clip(clip);
            gen_total = total;
            let gv = View {
                area: bar_area,
                total: gen_total,
                visible: (height - TOP - 8).max(1),
                first: gen_first,
            };
            gen_first = gen_first.clamp(0, gv.last());
            gv.draw(canvas, bar.held());
            gv
        };
        window.present();

        let event = window.event_over(1000, |x, y| {
            Pointer::hand((0..2).any(|tab| tab_area(tab).contains(x, y)))
        });
        let active_view = if tab == 1 { &view } else { &gen_view };
        if let Some(event) = &event
            && let Some(new) = bar.react(event, active_view)
        {
            if tab == 1 {
                first = new;
            } else {
                gen_first = new;
            }
            continue;
        }
        let step = if tab == 1 { 1 } else { 24 };
        let lines = match event {
            Some(Event::Key(KeyCode::Esc, _)) => return 0,
            Some(Event::Key(KeyCode::Tab | KeyCode::Left | KeyCode::Right, _)) => {
                tab = 1 - tab;
                0
            }
            Some(Event::Key(KeyCode::CtrlC, _)) => {
                let _ = client::copy(&report);
                0
            }
            Some(Event::Click { x, y, .. }) => {
                tab = (0..2).find(|i| tab_area(*i).contains(x, y)).unwrap_or(tab);
                0
            }
            Some(Event::Key(KeyCode::Up, _)) => -step,
            Some(Event::Key(KeyCode::Down, _)) => step,
            Some(Event::Key(KeyCode::PageUp, _)) => -active_view.visible.max(step),
            Some(Event::Key(KeyCode::PageDown, _)) => active_view.visible.max(step),
            Some(Event::Scroll(steps)) => -3 * step * i32::from(steps),
            None | Some(Event::Settings) => {
                // Devices come and go.
                if tab == 1 && !bar.held() {
                    report = diagnostics::report();
                }
                0
            }
            _ => 0,
        };
        if tab == 1 {
            first = (first + lines).clamp(0, view.last());
        } else {
            gen_first = (gen_first + lines).clamp(0, gen_view.last());
        }
    }
}

fn tab_area(tab: usize) -> Rect {
    match tab {
        0 => Rect::new(MARGIN, 14, 110, 30),
        _ => Rect::new(MARGIN + 118, 14, 210, 30),
    }
}

fn draw_tabs(canvas: &mut Canvas, selected: usize) {
    let names = [
        tr("General", "Ogólne"),
        tr("Diagnostic info", "Informacje diagnostyczne"),
    ];
    for (i, name) in names.into_iter().enumerate() {
        let area = tab_area(i);
        let chosen = i == selected;
        canvas.rounded(area, 8, if chosen { PANEL_ALT } else { PANEL }, 255);
        canvas.outline(area, 8, if chosen { ACCENT } else { BORDER });
        canvas.text_centered(&font::TEXT, area, name, TEXT);
    }
}

fn draw_report(canvas: &mut Canvas, report: &Report, view: &View) {
    let mut previous = "";
    let lines = report.lines().skip(view.first as usize);
    for (i, line) in (0..view.visible).zip(lines) {
        let y = TOP + i * LINE + 4;
        match line.split_once(": ") {
            Some((name, value)) => {
                // Several things of the same kind share one name.
                if name != previous {
                    canvas.text(&font::TEXT, MARGIN, y, name, MUTED);
                }
                let value = font::TEXT.shorten(value, view.area.x - VALUES - 6);
                canvas.text(&font::TEXT, VALUES, y, &value, TEXT);
                previous = name;
            }
            None => {
                canvas.text(&font::BOLD, MARGIN, y, line, ACCENT_AMBER);
                previous = "";
            }
        }
    }
}

fn draw(canvas: &mut Canvas, scroll_y: i32) -> Result<i32> {
    let caps = sys_caps()?;
    let mib = |bytes: u64| bytes / (1024 * 1024);
    let top_y = TOP + 8 - scroll_y;
    canvas.text(&font::TITLE, MARGIN, top_y, "★", ACCENT);
    canvas.text(&font::TITLE, MARGIN + 30, top_y, "Hollow Star OS", TEXT);

    let bar_right = canvas.width() - scroll::WIDTH - MARGIN;
    let mut y = top_y + 40;
    let mut line = |canvas: &mut Canvas, name: &str, value: fmt::Arguments, used: Option<u64>| {
        let mut text = Text::<80>::default();
        let _ = text.write_fmt(value);
        canvas.text(&font::TEXT, MARGIN, y, name, MUTED);
        canvas.text(&font::TEXT, VALUES, y, &text, TEXT);
        y += 24;
        if let Some(percent) = used {
            let bar = Rect::new(VALUES, y - 5, (bar_right - VALUES).max(40), 6);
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
    let keys = fs::read(OWN_KEYS);
    let keys = keys.as_deref().unwrap_or(&[]);
    if Own(core::str::from_utf8(keys).unwrap_or("")).developer() {
        let text = tr("on: own keys count", "włączony: działają własne klucze");
        let title = tr("Developer mode", "Tryb deweloperski");
        line(canvas, title, format_args!("{text}"), None);
    }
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
    let _ = fs::disks(|disk| {
        let (free, total) = (disk.free_bytes, disk.total_bytes);
        let text = format_args!("{} MiB {free_of} {} MiB", mib(free), mib(total));
        let name = format_args!("{}", disk.name);
        line(canvas, tr("Disk", "Dysk"), name, None);
        line(canvas, "", text, usage(free, total));
    });
    Ok((y - top_y + 16).max(1))
}
