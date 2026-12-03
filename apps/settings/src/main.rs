#![no_std]
#![no_main]

//! Changes the settings of the user. Every change is visible and saved at once.

use core::fmt::Write;

use libdelta::delta_abi::KeyCode;
use libdelta::println;
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::i18n::{self, tr};
use libdelta_ui::theme::{self, SCHEMES};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
    settings,
};

const WIDTH: i32 = 560;
const HEIGHT: i32 = 330;
const MARGIN: i32 = 24;
const ROOM: i32 = WIDTH - 2 * MARGIN;

/// Something that can be changed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Language,
    Color,
    FirstSteps,
}

const ROWS: [Row; 3] = [Row::Language, Row::Color, Row::FirstSteps];

impl Row {
    fn choices(self) -> usize {
        match self {
            Self::Language => 2,
            Self::Color => SCHEMES.len(),
            Self::FirstSteps => 1,
        }
    }

    fn chosen(self) -> usize {
        match self {
            Self::Language => usize::from(i18n::polish()),
            Self::Color => theme::scheme(),
            Self::FirstSteps => 0,
        }
    }

    /// Place of a choice.
    fn area(self, choice: usize) -> Rect {
        let (y, h) = match self {
            Self::Language => (50, 40),
            Self::Color => (138, 66),
            Self::FirstSteps => (238, 36),
        };
        let count = self.choices() as i32;
        let step = (ROOM + 10) / count;
        Rect::new(MARGIN + choice as i32 * step, y, step - 10, h)
    }

    fn choose(self, choice: usize) -> libdelta::Result<()> {
        let mut number = Text::<4>::default();
        let _ = write!(number, "{choice}");
        let (key, value) = match self {
            Self::Language => ("lang", ["en", "pl"][choice]),
            Self::Color => ("accent", &*number),
            Self::FirstSteps => return client::open_path(0, "Setup"),
        };
        settings::save(&settings::set(&settings::load(), key, value))?;
        settings::load();
        client::settings_changed()
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let mut window = match Window::open("Settings", WIDTH as usize, HEIGHT as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    let mut row = 0;
    let mut saved = true;
    loop {
        draw(&mut window.canvas(), ROWS[row], saved);
        window.present();
        let current = ROWS[row];
        let (count, chosen) = (current.choices(), current.chosen());
        let choice = match window.event(1000) {
            Some(Event::Key(key, _)) => match key {
                KeyCode::Up => {
                    row = (row + ROWS.len() - 1) % ROWS.len();
                    None
                }
                KeyCode::Down | KeyCode::Tab => {
                    row = (row + 1) % ROWS.len();
                    None
                }
                KeyCode::Left if count > 1 => Some((chosen + count - 1) % count),
                KeyCode::Right if count > 1 => Some((chosen + 1) % count),
                KeyCode::Enter if count == 1 => Some(0),
                KeyCode::Esc => return 0,
                _ => None,
            },
            Some(Event::Click { x, y, .. }) => ROWS.iter().enumerate().find_map(|(i, other)| {
                let hit = (0..other.choices()).find(|c| other.area(*c).contains(x, y));
                row = if hit.is_some() { i } else { row };
                hit
            }),
            _ => None,
        };
        if let Some(choice) = choice {
            saved = ROWS[row].choose(choice).is_ok();
        }
    }
}

fn draw(canvas: &mut Canvas, active: Row, saved: bool) {
    canvas.fill(canvas.clip(), BG);
    for row in ROWS {
        let title = match row {
            Row::Language => tr("Language", "Język"),
            Row::Color => tr("Color", "Kolor"),
            Row::FirstSteps => tr("First start", "Pierwsze uruchomienie"),
        };
        let color = if row == active { ACCENT_AMBER } else { MUTED };
        canvas.text(&font::BOLD, MARGIN, row.area(0).y - 22, title, color);
        for choice in 0..row.choices() {
            let area = row.area(choice);
            let chosen = choice == row.chosen() && row.choices() > 1;
            let filled = chosen || (row == active && row.choices() == 1);
            canvas.rounded(area, 8, if filled { PANEL_ALT } else { PANEL }, 255);
            canvas.outline(area, 8, if filled { ACCENT } else { BORDER });
            let (label, place) = match row {
                Row::Language => (["English", "Polski"][choice], area),
                Row::FirstSteps => (tr("Show the first steps again", "Pokaż jeszcze raz"), area),
                Row::Color => {
                    let scheme = &SCHEMES[choice];
                    let dot = Rect::new(area.x + area.w / 2 - 12, area.y + 10, 24, 24);
                    // One bit off, because the canvas replaces exact accent colors.
                    canvas.rounded(dot, 12, scheme.primary ^ 1, 255);
                    let name = Rect::new(area.x, area.y + 40, area.w, 18);
                    (tr(scheme.name, scheme.polish), name)
                }
            };
            canvas.text_centered(&font::TEXT, place, label, TEXT);
        }
    }
    let hint = match saved {
        true => tr(
            "[Up, Down] Setting   [Left, Right] Change   [Esc] Close",
            "[Góra, Dół] Ustawienie   [Lewo, Prawo] Zmiana   [Esc] Zamknij",
        ),
        false => tr(
            "This did not work. Is there a disk with /user?",
            "To się nie udało. Czy jest dysk z /user?",
        ),
    };
    canvas.text(&font::TEXT, MARGIN, HEIGHT - 28, hint, MUTED);
}
