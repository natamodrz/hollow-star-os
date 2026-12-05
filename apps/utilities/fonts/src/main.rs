#![no_std]
#![no_main]

//! Fonts: shows TrueType fonts (`.ttf`) from `/system/Fonts`, `/user/Fonts` or a chosen file.

use core::fmt::Write;

use libdelta::delta_abi::KeyCode;
use libdelta::{Result, Shm, fs, println, vm_allocate};
use libdelta_ui::client::{Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::ttf::{Rasterizer, TrueType};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
};

const WIDTH: i32 = 640;
const HEIGHT: i32 = 460;
const MARGIN: i32 = 16;
const LIST: i32 = 170;
const ROW: i32 = 24;
const MOST: usize = 24;
const PAGE_SIZE: usize = 4096;
const PLACES: [&str; 2] = ["/system/Fonts", "/user/Fonts"];
const SIZES: [f32; 6] = [12.0, 16.0, 20.0, 28.0, 40.0, 56.0];

struct Fonts {
    paths: [Text<64>; MOST],
    count: usize,
    selected: usize,
    /// The selected font file.
    data: Option<Shm>,
    raster: &'static mut Rasterizer,
    size: (i32, i32),
}

impl Fonts {
    fn add(&mut self, path: &str) {
        if self.count < MOST && !self.paths[..self.count].iter().any(|p| **p == *path) {
            self.paths[self.count] = Text::from(path);
            self.count += 1;
        }
    }

    fn find(&mut self) {
        for place in PLACES {
            let Ok(list) = fs::list(place) else { continue };
            let text = core::str::from_utf8(&list).unwrap_or("");
            for line in text.lines() {
                let Some(name) = line.strip_prefix("[FILE]") else {
                    continue;
                };
                let name = name.trim_start();
                let name = name.rsplit_once(" (").map_or(name, |n| n.0);
                if name.len() > 4 && name[name.len() - 4..].eq_ignore_ascii_case(".ttf") {
                    let mut path: Text<64> = Text::default();
                    let _ = write!(path, "{place}/{name}");
                    self.add(&path);
                }
            }
        }
    }

    fn select(&mut self, index: usize) {
        if index >= self.count {
            return;
        }
        self.selected = index;
        self.data = fs::read(&self.paths[index]).ok();
    }

    fn name(&self) -> &str {
        let path = self.paths.get(self.selected).map_or("", |p| &**p);
        path.rsplit_once('/').map_or(path, |p| p.1)
    }
}

fn raster() -> Result<&'static mut Rasterizer> {
    let memory = vm_allocate(size_of::<Rasterizer>().div_ceil(PAGE_SIZE))?;
    // SAFETY: the new pages belong to nobody else, and a rasterizer may be all zero.
    Ok(unsafe { &mut *memory.cast::<Rasterizer>() })
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    match run() {
        Ok(()) => 0,
        Err(code) => {
            println!("Fonts ended: error {code}");
            1
        }
    }
}

fn run() -> Result<()> {
    let argument = Window::argument().unwrap_or_default();
    let title = tr("Fonts", "Czcionki");
    let mut window = Window::growable(title, WIDTH as usize, HEIGHT as usize)?;
    let mut fonts = Fonts {
        paths: [Text::default(); MOST],
        count: 0,
        selected: 0,
        data: None,
        raster: raster()?,
        size: (WIDTH, HEIGHT),
    };
    if !argument.is_empty() {
        fonts.add(&argument);
    }
    fonts.find();
    fonts.select(0);
    loop {
        draw(&mut window.canvas(), &mut fonts);
        window.present();
        match window.event(60_000) {
            Some(Event::Key(KeyCode::Esc, _)) => return Ok(()),
            Some(Event::Key(KeyCode::Down | KeyCode::Tab, _)) => {
                fonts.select((fonts.selected + 1) % fonts.count.max(1));
            }
            Some(Event::Key(KeyCode::Up, _)) => {
                let count = fonts.count.max(1);
                fonts.select((fonts.selected + count - 1) % count);
            }
            Some(Event::Click { x, y, .. }) if x < MARGIN + LIST && y >= 40 => {
                fonts.select(((y - 40) / ROW) as usize);
            }
            Some(Event::Resize { width, height }) => fonts.size = (width, height),
            _ => {}
        }
    }
}

fn draw(canvas: &mut Canvas, fonts: &mut Fonts) {
    canvas.fill(canvas.clip(), BG);
    let (w, h) = fonts.size;
    canvas.text(
        &font::BOLD,
        MARGIN,
        14,
        tr("Fonts", "Czcionki"),
        ACCENT_AMBER,
    );
    let list = Rect::new(MARGIN, 36, LIST, h - 36 - MARGIN);
    canvas.rounded(list, 8, PANEL, 255);
    canvas.outline(list, 8, BORDER);
    for (i, path) in fonts.paths[..fonts.count].iter().enumerate() {
        let row = Rect::new(MARGIN + 4, 40 + i as i32 * ROW, LIST - 8, ROW - 2);
        let name = path.rsplit_once('/').map_or(&**path, |p| p.1);
        let chosen = i == fonts.selected;
        if chosen {
            canvas.rounded(row, 6, PANEL_ALT, 255);
            canvas.outline(row, 6, ACCENT);
        }
        let short = font::TEXT.shorten(name, row.w - 12);
        let color = if chosen { ACCENT_AMBER } else { TEXT };
        canvas.text(&font::TEXT, row.x + 6, row.y + 5, &short, color);
    }
    let left = MARGIN + LIST + 16;
    let Some(data) = &fonts.data else {
        let message = if fonts.count == 0 {
            tr(
                "No fonts yet. Copy .ttf files to /user/Fonts.",
                "Brak czcionek. Skopiuj pliki .ttf do /user/Fonts.",
            )
        } else {
            tr(
                "This file cannot be read.",
                "Nie można odczytać tego pliku.",
            )
        };
        canvas.text(&font::TEXT, left, 44, message, MUTED);
        return;
    };
    let Some(face) = TrueType::parse(data) else {
        let message = tr(
            "This is not a TrueType font.",
            "To nie jest czcionka TrueType.",
        );
        canvas.text(&font::TEXT, left, 44, message, MUTED);
        return;
    };
    let mut about: Text<96> = Text::default();
    let _ = write!(
        about,
        "{}   {} {}",
        fonts.name(),
        face.glyph_count(),
        tr("characters", "znaków")
    );
    canvas.text(&font::BOLD, left, 44, &about, TEXT);
    let samples = [
        tr(
            "The quick brown fox jumps over the lazy dog",
            "Zażółć gęślą jaźń. Pchnąć w tę łódź jeża",
        ),
        "Hollow Star OS 0123456789 ?!&@",
    ];
    let mut baseline = 72;
    for (i, size) in SIZES.iter().enumerate() {
        let line = (size * 1.35) as i32 + 6;
        if baseline + line > h - MARGIN {
            break;
        }
        baseline += (size * 1.0) as i32;
        let mut label: Text<8> = Text::default();
        let _ = write!(label, "{}", *size as i32);
        canvas.text(
            &font::TEXT,
            left,
            baseline - font::TEXT.capitals,
            &label,
            MUTED,
        );
        let sample = samples[i % 2];
        canvas.ttf_text(
            &face,
            fonts.raster,
            left + 28,
            baseline,
            *size,
            sample,
            TEXT,
        );
        baseline += line - *size as i32;
    }
    let _ = w;
}
