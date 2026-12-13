#![no_std]
#![no_main]

//! Shows what the keys and the mouse do. Programs can add pages (see `libdelta_ui::pages`).

use libdelta::delta_abi::KeyCode;
use libdelta::println;
use libdelta_ui::client::{Event, Pointer, Window};
use libdelta_ui::scroll::ScrollBar;
use libdelta_ui::sidebar::{self, Sidebar};
use libdelta_ui::{ACCENT_AMBER, Align, BG, Canvas, Rect, TEXT, Text, font, pages, settings};

const WIDTH: i32 = 640;
const HEIGHT: i32 = 372;
const KEYS: i32 = sidebar::WIDTH + 24;
const ACTIONS: i32 = KEYS + 165;
const LINE: i32 = 24;

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    // Page that was asked for.
    let wanted = Window::argument().unwrap_or_default();
    let mut window =
        match Window::with_side("Help", WIDTH as usize, HEIGHT as usize, sidebar::WIDTH) {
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
        scrolled: 0,
    };
    let found = bar.titles().position(|page| pages::same(page, &wanted));
    bar.selected = found.unwrap_or(0);
    bar.follow();
    // The bar of the list of pages, which can be longer than the window.
    let mut list_bar = ScrollBar::default();
    loop {
        bar.height = window.canvas().height();
        draw(&mut window.canvas(), &bar, list_bar.held());
        window.present();
        let count = bar.count();
        let event = window.event_over(1000, |x, y| Pointer::hand(bar.hit(x, y).is_some()));
        if let Some(event) = &event
            && let Some(first) = list_bar.react(event, &bar.view())
        {
            bar.scrolled = first;
            continue;
        }
        match event {
            Some(Event::Key(KeyCode::Up, _)) => {
                bar.selected = (bar.selected + count - 1) % count;
                bar.follow();
            }
            Some(Event::Key(KeyCode::Down | KeyCode::Tab, _)) => {
                bar.selected = (bar.selected + 1) % count;
                bar.follow();
            }
            Some(Event::Key(KeyCode::Esc, _)) => return 0,
            // The pages themselves fit, so the wheel moves the list.
            Some(Event::Scroll(steps)) => bar.scroll(-40 * i32::from(steps)),
            Some(Event::Click { x, y, .. }) => {
                bar.selected = bar.hit(x, y).unwrap_or(bar.selected);
            }
            _ => {}
        }
    }
}

fn draw(canvas: &mut Canvas, bar: &Sidebar, held: bool) {
    let (w, h) = (canvas.width(), canvas.height());
    canvas.fill(canvas.clip(), BG);
    bar.draw(canvas, held);
    let page = bar.page();
    canvas.text(&font::TITLE, KEYS, 20, pages::local(page), TEXT);
    let menu_key = settings::menu_key(&settings::load());
    let lines = pages::visible(bar.pages, page).filter(|line| menu_key || line.0 != "F2");
    let mut y = 58;
    for (key, action) in lines {
        if y >= h - 10 {
            break;
        }
        let key_h = canvas.text_wrapped(
            &font::BOLD,
            Rect::new(KEYS, y, ACTIONS - KEYS - 10, h - y),
            pages::local(key),
            ACCENT_AMBER,
            Align::Left,
        );
        let action_h = canvas.text_wrapped(
            &font::TEXT,
            Rect::new(ACTIONS, y, w - ACTIONS - 18, h - y),
            pages::local(action),
            TEXT,
            Align::Left,
        );
        y += key_h.max(action_h).max(LINE - 8) + 8;
    }
}
