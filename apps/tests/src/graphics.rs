//! Shows the icons of the system as vector graphics and measures how fast they are drawn.

use core::fmt::Write;

use libdelta::{Result, Shm, println, uptime_ms};
use libdelta_ui::client::{self, pixels};
use libdelta_ui::i18n::tr;
use libdelta_ui::{ACCENT_AMBER, BORDER, Canvas, MUTED, PANEL, Rect, TEXT, Text, font};
use libvector::icon::{self, GRID};
use libvector::{ONE, Picture, Point, Transform};

use crate::{EDGE, Labels, Page, TURN, sine};

const ICONS: &str = include_str!("../../../userland/libdelta-ui/src/icons.txt");
/// Width of the part with the results.
const SIDE: i32 = 230;
const LARGEST: i32 = 512;
pub(crate) const SIZES: [i32; 5] = [24, 48, 128, 256, 512];
/// How long each size is measured.
const TEST_MS: u64 = 300;

/// Memory for drawing.
struct Paper {
    pixels: Shm,
    cells: Shm,
}

impl Paper {
    fn draw(&mut self, name: &str, size: i32, angle: u64) -> &[u32] {
        let count = (size * size) as usize;
        let pixels = &mut pixels(&mut self.pixels)[..count];
        pixels.fill(PANEL);
        let mut picture = Picture {
            pixels,
            width: size as usize,
        };
        let middle = |size: i32| Point::new(size * ONE / 2, size * ONE / 2);
        // The corners need room while the icon turns.
        let shown = if angle > 0 { size * 3 / 4 } else { size };
        let turn = (sine(angle), sine(angle + TURN / 4));
        let transform = Transform::new((shown << 16) / GRID, turn, middle(GRID), middle(size));
        let cells = &mut client::pixels(&mut self.cells)[..count];
        icon::draw(ICONS, name, &mut picture, cells, transform);
        picture.pixels
    }
}

/// Microseconds for one picture of each size.
fn measure(paper: &mut Paper, name: &str) -> [u64; SIZES.len()] {
    SIZES.map(|size| {
        let (start, mut count) = (uptime_ms(), 0);
        loop {
            paper.draw(name, size, 0);
            count += 1;
            let time = uptime_ms() - start;
            if time >= TEST_MS {
                println!("{name} {size}x{size}: {} us", time * 1000 / count);
                return time * 1000 / count;
            }
        }
    })
}

/// Microseconds for one icon of each size in [`SIZES`], for the automatic tests.
pub(crate) fn benchmark() -> Result<[u64; SIZES.len()]> {
    let bytes = (LARGEST * LARGEST * 4) as usize;
    let mut paper = Paper {
        pixels: Shm::new(bytes)?,
        cells: Shm::new(bytes)?,
    };
    Ok(measure(&mut paper, "files"))
}

pub struct Graphics {
    paper: Paper,
    index: usize,
    /// When the icon started to turn.
    turning: Option<u64>,
    results: Option<[u64; SIZES.len()]>,
    /// Pictures since a time, and how many there were in the second before.
    shown: u64,
    since: u64,
    rate: u64,
}

impl Graphics {
    pub fn new() -> Result<Self> {
        let bytes = (LARGEST * LARGEST * 4) as usize;
        Ok(Self {
            paper: Paper {
                pixels: Shm::new(bytes)?,
                cells: Shm::new(bytes)?,
            },
            index: 0,
            turning: Some(uptime_ms()),
            results: None,
            shown: 0,
            since: 0,
            rate: 0,
        })
    }

    fn name(&self) -> &'static str {
        icon::names(ICONS).nth(self.index).unwrap_or("app")
    }
}

impl Page for Graphics {
    fn buttons(&self) -> Labels {
        tr(
            ["← Icon", "Icon →", "Turn", "Speed"],
            ["← Ikona", "Ikona →", "Obrót", "Prędkość"],
        )
    }

    fn press(&mut self, button: usize) {
        let count = icon::names(ICONS).count();
        match button {
            0 => self.index = (self.index + count - 1) % count,
            1 => self.index = (self.index + 1) % count,
            2 => self.turning = self.turning.is_none().then(uptime_ms),
            _ => {
                let name = self.name();
                self.results = Some(measure(&mut self.paper, name));
            }
        }
        (self.shown, self.since) = (0, uptime_ms());
    }

    fn wait_ms(&self) -> u32 {
        if self.turning.is_some() { 0 } else { 1000 }
    }

    fn draw(&mut self, canvas: &mut Canvas, area: Rect) {
        let (name, now) = (self.name(), uptime_ms());
        if now - self.since >= 1000 {
            self.rate = self.shown * 1000 / (now - self.since);
            (self.shown, self.since) = (0, now);
        }
        self.shown += 1;
        let angle = self.turning.map_or(0, |start| {
            now.saturating_sub(start) * TURN / 10_000 % TURN + 1
        });
        let size = (area.w - SIDE - EDGE).min(area.h).clamp(48, LARGEST);
        let picture = Rect::new(area.x, area.y, size, size);
        canvas.glass(picture, 12, self.paper.draw(name, size, angle));
        canvas.outline(picture, 12, BORDER);

        let x = area.x + area.w - SIDE;
        let mut text = Text::<64>::default();
        let _ = write!(text, "{name}, {size}x{size}");
        canvas.text(&font::BOLD, x, area.y, &text, ACCENT_AMBER);
        if self.turning.is_some() {
            let mut text = Text::<64>::default();
            let label = tr("pictures per second", "obrazów na sekundę");
            let _ = write!(text, "{} {label}", self.rate);
            canvas.text(&font::TEXT, x, area.y + 22, &text, TEXT);
        }
        for (i, (size, time)) in (0..).zip(SIZES.iter().zip(self.results.iter().flatten())) {
            let y = area.y + 54 + i * 22;
            let mut text = Text::<64>::default();
            let _ = write!(text, "{size}x{size}");
            canvas.text(&font::TEXT, x, y, &text, MUTED);
            let mut text = Text::<64>::default();
            let _ = write!(text, "{}.{:02} ms", time / 1000, time / 10 % 100);
            canvas.text(&font::TEXT, x + 90, y, &text, TEXT);
        }
        let mut x = x;
        for size in [24, 48, 96] {
            let area = Rect::new(x, area.y + area.h - size, size, size);
            canvas.glass(area, 0, self.paper.draw(name, size, 0));
            x += size + 12;
        }
    }
}
