#![no_std]
#![no_main]

//! First start: the user chooses a language and learns the first steps.

use libdelta::delta_abi::KeyCode;
use libdelta::println;
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::i18n::{self, tr};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, font, settings,
};

const WIDTH: i32 = 540;
const HEIGHT: i32 = 360;
const MARGIN: i32 = 28;

/// Keys and what they do, in both languages.
const HINTS: [[&str; 4]; 6] = [
    [
        "Double-click",
        "Podwójne kliknięcie",
        "opens files and programs",
        "otwiera pliki i programy",
    ],
    [
        "Right click",
        "Prawy przycisk",
        "shows what else you can do",
        "pokazuje inne czynności",
    ],
    [
        "Windows key",
        "Klawisz Windows",
        "shows all programs",
        "pokazuje wszystkie programy",
    ],
    [
        "Alt + Tab",
        "Alt + Tab",
        "goes to the next window",
        "przechodzi do następnego okna",
    ],
    [
        "Right Alt + letter",
        "Prawy Alt + litera",
        "types Polish letters",
        "wpisuje polskie litery",
    ],
    [
        "Start, Help",
        "Start, Pomoc",
        "explains all keys",
        "wyjaśnia wszystkie klawisze",
    ],
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Language,
    Hints,
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let mut window = match Window::open("Hollow Star OS", WIDTH as usize, HEIGHT as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    let mut page = Page::Language;
    loop {
        draw(&mut window.canvas(), page);
        window.present();
        let next = match window.event(1000) {
            Some(Event::Key(KeyCode::Enter, _)) => true,
            Some(Event::Key(KeyCode::Esc, _)) => {
                page = Page::Language;
                false
            }
            Some(Event::Key(
                KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down | KeyCode::Tab,
                _,
            )) if page == Page::Language => {
                i18n::set_polish(!i18n::polish());
                false
            }
            Some(Event::Click { x, y, .. }) => {
                for polish in [false, true] {
                    if page == Page::Language && language_button(polish).contains(x, y) {
                        i18n::set_polish(polish);
                    }
                }
                next_button().contains(x, y)
            }
            _ => false,
        };
        match page {
            Page::Language if next => page = Page::Hints,
            Page::Hints if next => {
                finish();
                return 0;
            }
            _ => {}
        }
    }
}

fn finish() {
    let language = tr("en", "pl");
    let chosen = settings::set(&settings::load(), "lang", language);
    if let Err(code) = settings::save(&settings::set(&chosen, "setup_done", "1")) {
        println!("The settings were not saved: error {code}");
    }
    let _ = client::settings_changed();
}

fn language_button(polish: bool) -> Rect {
    let w = (WIDTH - 2 * MARGIN - 20) / 2;
    Rect::new(MARGIN + i32::from(polish) * (w + 20), 150, w, 90)
}

fn next_button() -> Rect {
    Rect::new(WIDTH - MARGIN - 130, HEIGHT - MARGIN - 36, 130, 36)
}

fn draw(canvas: &mut Canvas, page: Page) {
    canvas.fill(canvas.clip(), BG);
    canvas.text(&font::TITLE, MARGIN, 30, "★", ACCENT);
    let title = match page {
        Page::Language => tr("Welcome to Hollow Star OS", "Witaj w Hollow Star OS"),
        Page::Hints => tr("Good to know", "Warto wiedzieć"),
    };
    canvas.text(&font::TITLE, MARGIN + 32, 30, title, TEXT);
    canvas.fill(Rect::new(MARGIN, 66, WIDTH - 2 * MARGIN, 1), BORDER);

    if page == Page::Language {
        canvas.text(&font::TEXT, MARGIN, 88, "Choose your language", TEXT);
        canvas.text(&font::TEXT, MARGIN, 112, "Wybierz język", TEXT);
        for (polish, name) in [(false, "English"), (true, "Polski")] {
            let area = language_button(polish);
            let chosen = polish == i18n::polish();
            canvas.rounded(area, 10, if chosen { PANEL_ALT } else { PANEL }, 255);
            canvas.outline(area, 10, if chosen { ACCENT } else { BORDER });
            let color = if chosen { ACCENT_AMBER } else { TEXT };
            canvas.text_centered(&font::TITLE, area, name, color);
        }
    } else {
        for (i, hint) in HINTS.iter().enumerate() {
            let y = 90 + i as i32 * 30;
            let (key, action) = tr((hint[0], hint[2]), (hint[1], hint[3]));
            canvas.text(&font::BOLD, MARGIN, y, key, ACCENT_AMBER);
            canvas.text(&font::TEXT, MARGIN + 170, y, action, TEXT);
        }
    }

    let button = next_button();
    canvas.rounded(button, 8, ACCENT, 255);
    let label = match page {
        Page::Language => tr("Next", "Dalej"),
        Page::Hints => tr("Start", "Zaczynamy"),
    };
    canvas.text_centered(&font::BOLD, button, label, BG);
    let keys = match page {
        Page::Language => tr(
            "[Arrows] Choose   [Enter] Next",
            "[Strzałki] Wybór   [Enter] Dalej",
        ),
        Page::Hints => tr("[Esc] Back   [Enter] Start", "[Esc] Wstecz   [Enter] Start"),
    };
    canvas.text(&font::TEXT, MARGIN, button.y + 13, keys, MUTED);
}
