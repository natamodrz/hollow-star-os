#![no_std]
#![no_main]

//! Shows what the keys and the mouse do. Programs can add pages (see `libdelta_ui::pages`).

use libdelta::delta_abi::KeyCode;
use libdelta::println;
use libdelta_ui::client::{Event, Pointer, Window};
use libdelta_ui::sidebar::{self, Sidebar};
use libdelta_ui::{ACCENT_AMBER, BG, Canvas, TEXT, Text, font, pages, settings};

const WIDTH: i32 = 640;
const HEIGHT: i32 = 372;
const KEYS: i32 = sidebar::WIDTH + 24;
const ACTIONS: i32 = KEYS + 165;
const LINE: i32 = 28;

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    // Page that was asked for.
    let wanted = Window::argument().unwrap_or_default();
    let mut window = match Window::growable("Help", WIDTH as usize, HEIGHT as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    let text: Text<8192> = pages::load(pages::HELP, include_str!("pages.txt"));
    let mut bar = Sidebar {
        pages: &text,
        shown: |_, _| true,
        selected: 0,
        height: window.canvas().height(),
    };
    let found = bar.titles().position(|page| pages::same(page, &wanted));
    bar.selected = found.unwrap_or(0);
    loop {
        bar.height = window.canvas().height();
        draw(&mut window.canvas(), &bar);
        window.present();
        let count = bar.count();
        match window.event_over(1000, |x, y| Pointer::hand(bar.hit(x, y).is_some())) {
            Some(Event::Key(KeyCode::Up, _)) => bar.selected = (bar.selected + count - 1) % count,
            Some(Event::Key(KeyCode::Down | KeyCode::Tab, _)) => {
                bar.selected = (bar.selected + 1) % count;
            }
            Some(Event::Key(KeyCode::Esc, _)) => return 0,
            Some(Event::Click { x, y, .. }) => {
                bar.selected = bar.hit(x, y).unwrap_or(bar.selected);
            }
            _ => {}
        }
    }
}

fn draw(canvas: &mut Canvas, bar: &Sidebar) {
    canvas.fill(canvas.clip(), BG);
    bar.draw(canvas);
    let page = bar.page();
    canvas.text(&font::TITLE, KEYS, 20, pages::local(page), TEXT);
    let menu_key = settings::menu_key(&settings::load());
    let lines = pages::visible(bar.pages, page).filter(|line| menu_key || line.0 != "F2");
    for (i, (key, action)) in (0..).zip(lines) {
        let y = 60 + i * LINE;
        canvas.text(&font::BOLD, KEYS, y, pages::local(key), ACCENT_AMBER);
        canvas.text(&font::TEXT, ACTIONS, y, pages::local(action), TEXT);
    }
}
