#![no_std]
#![no_main]

//! Shows the icons of the system as vector graphics and measures how fast they are drawn.

use core::fmt::Write;

use libdelta::delta_abi::KeyCode;
use libdelta::{Result, Shm, println, uptime_ms};
use libdelta_ui::client::{self, Event, Pointer, Window, pixels};
use libdelta_ui::i18n::tr;
use libdelta_ui::{ACCENT, ACCENT_AMBER, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT};
use libdelta_ui::{BG, Text, font};
use libvector::icon::{self, GRID};
use libvector::{ONE, Picture, Point, Transform};

const ICONS: &str = include_str!("../../../userland/libdelta-ui/src/icons.txt");
const WIDTH: usize = 680;
const HEIGHT: usize = 430;
const EDGE: i32 = 16;
/// Width of the part with the buttons.
const SIDE: i32 = 250;
const LARGEST: i32 = 512;
const SIZES: [i32; 5] = [24, 48, 128, 256, 512];
/// How long each size is measured.
const TEST_MS: u64 = 300;
/// 16 steps for each degree.
const TURN: u64 = 360 * 16;

#[derive(Clone, Copy)]
enum Action {
    Previous,
    Next,
    Turn,
    Test,
}

const BUTTONS: [Action; 4] = [Action::Previous, Action::Next, Action::Turn, Action::Test];

impl Action {
    fn label(self) -> &'static str {
        match self {
            Self::Previous => tr("← Icon", "← Ikona"),
            Self::Next => tr("Icon →", "Ikona →"),
            Self::Turn => tr("[Space] Turn", "[Spacja] Obrót"),
            Self::Test => tr("[T] Speed", "[T] Prędkość"),
        }
    }

    fn area(self, width: i32) -> Rect {
        let (column, row) = (self as i32 % 2, self as i32 / 2);
        let step = (SIDE - EDGE) / 2;
        let x = width - SIDE + column * step;
        Rect::new(x, EDGE + row * 40, step - 8, 32)
    }

    fn at(width: i32, x: i32, y: i32) -> Option<Self> {
        let mut buttons = BUTTONS.into_iter();
        buttons.find(|button| button.area(width).contains(x, y))
    }
}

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

/// 65536 is 1. The largest error is about 0.2%.
fn sine(angle: u64) -> i32 {
    const HALF: i64 = TURN as i64 / 2;
    let angle = (angle % TURN) as i64;
    let x = angle % HALF;
    let product = x * (HALF - x);
    let value = (4 * 65_536 * product / (40_500 * 256 - product)) as i32;
    if angle < HALF { value } else { -value }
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

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    run().map_or_else(
        |code| {
            println!("Vector test: error {code}");
            1
        },
        |()| 0,
    )
}

fn run() -> Result<()> {
    let mut window = Window::growable("Vector test", WIDTH, HEIGHT)?;
    let bytes = (LARGEST * LARGEST * 4) as usize;
    let mut paper = Paper {
        pixels: Shm::new(bytes)?,
        cells: Shm::new(bytes)?,
    };
    let count = icon::names(ICONS).count();
    let mut index = 0;
    // When the icon started to turn.
    let mut turning = Some(uptime_ms());
    let mut results = None;
    // Pictures since a time, and how many there were in the second before.
    let (mut shown, mut since, mut rate) = (0, uptime_ms(), 0);
    loop {
        let name = icon::names(ICONS).nth(index).unwrap_or("app");
        let now = uptime_ms();
        if now - since >= 1000 {
            rate = shown * 1000 / (now - since);
            (shown, since) = (0, now);
        }
        shown += 1;
        let angle = turning.map_or(0, |start| (now - start) * TURN / 10_000 % TURN + 1);
        let canvas = &mut window.canvas();
        let (width, height) = (canvas.width(), canvas.height());
        canvas.fill(canvas.clip(), BG);
        let size = (width - SIDE - 2 * EDGE).min(height - 2 * EDGE);
        let size = size.clamp(48, LARGEST);
        let area = Rect::new(EDGE, EDGE, size, size);
        canvas.glass(area, 12, paper.draw(name, size, angle));
        canvas.outline(area, 12, BORDER);
        draw_side(canvas, name, size, turning.map(|_| rate), &results);
        let mut x = width - SIDE;
        for size in [24, 48, 96] {
            let area = Rect::new(x, height - EDGE - size, size, size);
            canvas.glass(area, 0, paper.draw(name, size, 0));
            x += size + 12;
        }
        window.present();

        let wait = if turning.is_some() { 0 } else { 1000 };
        let pointer = |x, y| Pointer::hand(Action::at(width, x, y).is_some());
        let action = match window.event_over(wait, pointer) {
            Some(Event::Key(KeyCode::Esc, _)) => return Ok(()),
            Some(Event::Key(KeyCode::Left, _)) => Some(Action::Previous),
            Some(Event::Key(KeyCode::Right, _)) => Some(Action::Next),
            Some(Event::Key(_, ' ')) => Some(Action::Turn),
            Some(Event::Key(_, 't' | 'T')) => Some(Action::Test),
            Some(Event::Click { x, y, .. }) => Action::at(width, x, y),
            _ => None,
        };
        match action {
            Some(Action::Previous) => index = (index + count - 1) % count,
            Some(Action::Next) => index = (index + 1) % count,
            Some(Action::Turn) => {
                turning = turning.is_none().then(uptime_ms);
                (shown, since, rate) = (0, uptime_ms(), 0);
            }
            Some(Action::Test) => {
                results = Some(measure(&mut paper, name));
                (shown, since) = (0, uptime_ms());
            }
            None => {}
        }
    }
}

fn draw_side(
    canvas: &mut Canvas,
    name: &str,
    size: i32,
    rate: Option<u64>,
    results: &Option<[u64; SIZES.len()]>,
) {
    let width = canvas.width();
    for button in BUTTONS {
        let area = button.area(width);
        canvas.rounded(area, 8, PANEL_ALT, 255);
        canvas.outline(area, 8, ACCENT);
        canvas.text_centered(&font::TEXT, area, button.label(), TEXT);
    }
    let x = width - SIDE;
    let mut text = Text::<64>::default();
    let _ = write!(text, "{name}, {size}x{size}");
    canvas.text(&font::BOLD, x, 108, &text, ACCENT_AMBER);
    if let Some(rate) = rate {
        let mut text = Text::<64>::default();
        let _ = write!(
            text,
            "{rate} {}",
            tr("pictures per second", "obrazów na sekundę")
        );
        canvas.text(&font::TEXT, x, 130, &text, TEXT);
    }
    let Some(results) = results else { return };
    for (i, (size, time)) in (0..).zip(SIZES.iter().zip(results)) {
        let y = 160 + i * 22;
        let mut text = Text::<64>::default();
        let _ = write!(text, "{size}x{size}");
        canvas.text(&font::TEXT, x, y, &text, MUTED);
        let mut text = Text::<64>::default();
        let _ = write!(text, "{}.{:02} ms", time / 1000, time / 10 % 100);
        canvas.text(&font::TEXT, x + 90, y, &text, TEXT);
    }
}
