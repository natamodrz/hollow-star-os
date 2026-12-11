#![no_std]
#![no_main]

//! First start: the user chooses a language, makes the first account and learns the first steps.
//! Systems from before the accounts only make the account.

mod account;

use libdelta::delta_abi::KeyCode;
use libdelta::println;
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::i18n::{self, tr};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, WARN_RED,
    font, settings,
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
    Account,
    Hints,
}

/// What is typed on the page of the account.
#[derive(Default)]
struct Form {
    name: Text<16>,
    password: Text<64>,
    again: Text<64>,
    /// Field with the cursor: name, password, password again.
    field: usize,
    problem: Option<&'static str>,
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
    // Only the account is missing on systems that were set up before there were accounts.
    let only_account = settings::get(&settings::load(), "setup_done") == Some("1");
    let mut page = if only_account {
        Page::Account
    } else {
        Page::Language
    };
    let mut form = Form::default();
    loop {
        draw(&mut window.canvas(), page, &form, only_account);
        window.present();
        let next = match window.event(1000) {
            Some(Event::Key(KeyCode::Enter, _)) => true,
            Some(Event::Key(KeyCode::Esc, _)) if !only_account => {
                page = match page {
                    Page::Hints => Page::Account,
                    _ => Page::Language,
                };
                false
            }
            Some(Event::Key(
                KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down | KeyCode::Tab,
                _,
            )) if page == Page::Language => {
                i18n::set_polish(!i18n::polish());
                false
            }
            Some(Event::Key(key, character)) if page == Page::Account => {
                form.key(key, character);
                false
            }
            Some(Event::Click { x, y, .. }) => {
                for polish in [false, true] {
                    if page == Page::Language && language_button(polish).contains(x, y) {
                        i18n::set_polish(polish);
                    }
                }
                if page == Page::Account
                    && let Some(field) = (0..3).find(|i| field_area(*i).contains(x, y))
                {
                    form.field = field;
                }
                next_button().contains(x, y)
            }
            _ => false,
        };
        match page {
            Page::Language if next => page = Page::Account,
            Page::Account if next => {
                form.problem = form.check();
                if form.problem.is_none() {
                    if only_account {
                        return finish(&form);
                    }
                    page = Page::Hints;
                }
            }
            Page::Hints if next => return finish(&form),
            _ => {}
        }
    }
}

impl Form {
    fn key(&mut self, key: KeyCode, character: char) {
        let field = self.field;
        match key {
            KeyCode::Tab | KeyCode::Down => self.field = (field + 1) % 3,
            KeyCode::Up => self.field = (field + 2) % 3,
            KeyCode::Backspace => match field {
                0 => self.name.pop(),
                1 => self.password.pop(),
                _ => self.again.pop(),
            },
            KeyCode::Char if !character.is_control() => {
                match field {
                    // Names are typed in small letters.
                    0 => self.name.push(character.to_ascii_lowercase()),
                    1 => self.password.push(character),
                    _ => self.again.push(character),
                };
            }
            _ => return,
        }
        self.problem = None;
    }

    fn check(&self) -> Option<&'static str> {
        if self.name.is_empty() {
            return Some(tr("Type a name.", "Wpisz nazwę."));
        }
        if !vfs_core::accounts::valid_name(&self.name) {
            return Some(tr(
                "Names have small letters a-z and digits only.",
                "Nazwa ma tylko małe litery a-z i cyfry.",
            ));
        }
        (*self.password != *self.again).then(|| {
            tr(
                "The passwords are not the same.",
                "Hasła nie są takie same.",
            )
        })
    }
}

/// Saves the language, makes the account and logs in.
fn finish(form: &Form) -> usize {
    let language = tr("en", "pl");
    let chosen = settings::set(&settings::load(), "lang", language);
    if let Err(code) = settings::save(&settings::set(&chosen, "setup_done", "1")) {
        println!("The settings were not saved: error {code}");
    }
    if let Err(code) = account::create(&form.name, &form.password) {
        println!("The account was not made: error {code}");
    }
    let _ = client::settings_changed();
    0
}

fn language_button(polish: bool) -> Rect {
    let w = (WIDTH - 2 * MARGIN - 20) / 2;
    Rect::new(MARGIN + i32::from(polish) * (w + 20), 150, w, 90)
}

fn field_area(field: usize) -> Rect {
    Rect::new(
        MARGIN + 170,
        112 + field as i32 * 46,
        WIDTH - 2 * MARGIN - 170,
        32,
    )
}

fn next_button() -> Rect {
    Rect::new(WIDTH - MARGIN - 130, HEIGHT - MARGIN - 36, 130, 36)
}

fn draw(canvas: &mut Canvas, page: Page, form: &Form, only_account: bool) {
    canvas.fill(canvas.clip(), BG);
    canvas.text(&font::TITLE, MARGIN, 30, "★", ACCENT);
    let title = match page {
        Page::Language => tr("Welcome to Hollow Star OS", "Witaj w Hollow Star OS"),
        Page::Account => tr("Your account", "Twoje konto"),
        Page::Hints => tr("Good to know", "Warto wiedzieć"),
    };
    canvas.text(&font::TITLE, MARGIN + 32, 30, title, TEXT);
    canvas.fill(Rect::new(MARGIN, 66, WIDTH - 2 * MARGIN, 1), BORDER);

    match page {
        Page::Language => {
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
        }
        Page::Account => draw_form(canvas, form),
        Page::Hints => {
            for (i, hint) in HINTS.iter().enumerate() {
                let y = 90 + i as i32 * 30;
                let (key, action) = tr((hint[0], hint[2]), (hint[1], hint[3]));
                canvas.text(&font::BOLD, MARGIN, y, key, ACCENT_AMBER);
                canvas.text(&font::TEXT, MARGIN + 170, y, action, TEXT);
            }
        }
    }

    let button = next_button();
    canvas.rounded(button, 8, ACCENT, 255);
    let label = match page {
        Page::Account if only_account => tr("Start", "Zaczynamy"),
        Page::Language | Page::Account => tr("Next", "Dalej"),
        Page::Hints => tr("Start", "Zaczynamy"),
    };
    canvas.text_centered(&font::BOLD, button, label, BG);
    let keys = match page {
        Page::Language => tr(
            "[Arrows] Choose   [Enter] Next",
            "[Strzałki] Wybór   [Enter] Dalej",
        ),
        Page::Account => tr(
            "[Tab] Next field   [Enter] Next",
            "[Tab] Następne pole   [Enter] Dalej",
        ),
        Page::Hints => tr("[Esc] Back   [Enter] Start", "[Esc] Wstecz   [Enter] Start"),
    };
    canvas.text(&font::TEXT, MARGIN, button.y + 13, keys, MUTED);
}

fn draw_form(canvas: &mut Canvas, form: &Form) {
    let intro = tr("The password may stay empty.", "Hasło może zostać puste.");
    canvas.text(&font::TEXT, MARGIN, 84, intro, MUTED);
    let labels = tr(
        ["Name", "Password", "Password again"],
        ["Nazwa", "Hasło", "Hasło jeszcze raz"],
    );
    for (i, label) in labels.iter().enumerate() {
        let area = field_area(i);
        canvas.text(&font::BOLD, MARGIN, area.y + 11, label, TEXT);
        let active = form.field == i;
        canvas.rounded(area, 8, if active { PANEL_ALT } else { PANEL }, 255);
        canvas.outline(area, 8, if active { ACCENT } else { BORDER });
        let mut shown = Text::<64>::default();
        match i {
            0 => shown.push_str(&form.name),
            _ => {
                let typed = if i == 1 { &form.password } else { &form.again };
                typed.chars().for_each(|_| {
                    shown.push('•');
                });
            }
        }
        let end = canvas.text(&font::TEXT, area.x + 10, area.y + 11, &shown, TEXT);
        if active {
            canvas.fill(Rect::new(end + 2, area.y + 8, 2, 16), ACCENT);
        }
    }
    if let Some(problem) = form.problem {
        canvas.text(&font::TEXT, MARGIN, 256, problem, WARN_RED);
    }
}
