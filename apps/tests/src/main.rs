#![no_std]
#![no_main]

//! Tests sound, graphics, load, input and 3D. Only built with `TESTS=1`.

mod auto;
mod graphics;
mod guardian;
mod input;
mod load;
mod sound;
mod space;

use libdelta::delta_abi::KeyCode;
use libdelta::{Result, println};
use libdelta_ui::client::{Event, Pointer, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::{ACCENT, BG, BORDER, Canvas, MUTED, PANEL_ALT, Rect, TEXT, font};

const WIDTH: usize = 700;
const HEIGHT: usize = 440;
const TABS: usize = 5;
const EDGE: i32 = 14;
const TAB_HEIGHT: i32 = 36;
const BUTTON_HEIGHT: i32 = 32;
/// 16 steps for each degree.
const TURN: u64 = 360 * 16;

/// Empty ones are left out.
type Labels = [&'static str; 4];

trait Page {
    fn buttons(&self) -> Labels;
    fn press(&mut self, button: usize);
    /// How long the same picture can stay.
    fn wait_ms(&self) -> u32;
    fn draw(&mut self, canvas: &mut Canvas, area: Rect);
    /// Gets everything that is not for buttons and tabs.
    fn event(&mut self, _event: &Event) {}
}

#[derive(Clone, Copy)]
enum Hit {
    Tab(usize),
    Button(usize),
}

fn tabs() -> [&'static str; TABS] {
    tr(
        ["Sound", "Graphics", "Load", "Input", "3D"],
        ["Dźwięk", "Grafika", "Obciążenie", "Wejście", "3D"],
    )
}

fn tab_area(index: usize, width: i32) -> Rect {
    let step = width / TABS as i32;
    Rect::new(index as i32 * step, 0, step, TAB_HEIGHT)
}

fn button_area(index: usize, width: i32) -> Rect {
    let step = (width - 2 * EDGE + 8) / 4;
    let x = EDGE + index as i32 * step;
    Rect::new(x, TAB_HEIGHT + EDGE, step - 8, BUTTON_HEIGHT)
}

fn hit(buttons: &Labels, width: i32, x: i32, y: i32) -> Option<Hit> {
    let tab = (0..TABS).find(|i| tab_area(*i, width).contains(x, y));
    let mut all = (0..4).filter(|i| !buttons[*i].is_empty());
    let button = all.find(|i| button_area(*i, width).contains(x, y));
    tab.map(Hit::Tab).or(button.map(Hit::Button))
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

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    // The load test starts this program again.
    if load::work() {
        return 0;
    }
    run().map_or_else(
        |code| {
            println!("Tests: error {code}");
            1
        },
        |()| 0,
    )
}

fn run() -> Result<()> {
    if let Some(mode) = guardian::wanted() {
        return guardian::run(mode);
    }
    let mut window = Window::growable("Tests", WIDTH, HEIGHT)?;
    if auto::wanted() {
        return auto::run(&mut window);
    }
    let mut sound = sound::Sound::default();
    let mut graphics = graphics::Graphics::new()?;
    let mut load = load::Load::new()?;
    let mut input = input::Input::default();
    let mut space = space::Space::new()?;
    let pages: [&mut dyn Page; TABS] =
        [&mut sound, &mut graphics, &mut load, &mut input, &mut space];
    let mut open = 0;
    loop {
        let page = &mut *pages[open];
        let buttons = page.buttons();
        let canvas = &mut window.canvas();
        let (width, height) = (canvas.width(), canvas.height());
        canvas.fill(canvas.clip(), BG);
        draw_tabs(canvas, open);
        for (i, label) in buttons.iter().enumerate().filter(|b| !b.1.is_empty()) {
            let area = button_area(i, width);
            canvas.rounded(area, 8, PANEL_ALT, 255);
            canvas.outline(area, 8, ACCENT);
            canvas.text_centered(&font::TEXT, area, label, TEXT);
        }
        let top = TAB_HEIGHT + BUTTON_HEIGHT + 2 * EDGE;
        let area = Rect::new(EDGE, top, width - 2 * EDGE, height - top - EDGE);
        page.draw(canvas, area);
        window.present();

        let event = if open == 3 {
            window.event(page.wait_ms())
        } else {
            let pointer = |x, y| Pointer::hand(hit(&buttons, width, x, y).is_some());
            window.event_over(page.wait_ms(), pointer)
        };
        let Some(event) = event else { continue };
        let target = match event {
            Event::Key(KeyCode::Esc, _) => return Ok(()),
            Event::Key(KeyCode::Tab, _) => Some(Hit::Tab((open + 1) % TABS)),
            Event::Key(_, key @ '1'..='4') => {
                let button = key as usize - '1' as usize;
                (!buttons[button].is_empty()).then_some(Hit::Button(button))
            }
            Event::Click { x, y, .. } => hit(&buttons, width, x, y),
            _ => None,
        };
        match target {
            Some(Hit::Tab(tab)) => open = tab,
            Some(Hit::Button(button)) => page.press(button),
            None => page.event(&event),
        }
    }
}

fn draw_tabs(canvas: &mut Canvas, open: usize) {
    let width = canvas.width();
    canvas.fill(Rect::new(0, TAB_HEIGHT - 1, width, 1), BORDER);
    for (i, label) in tabs().iter().enumerate() {
        let area = tab_area(i, width);
        let (font, color) = match i == open {
            true => (&font::BOLD, TEXT),
            false => (&font::TEXT, MUTED),
        };
        canvas.text_centered(font, area, label, color);
        if i == open {
            canvas.fill(Rect::new(area.x, TAB_HEIGHT - 3, area.w, 3), ACCENT);
        }
    }
}
