#![no_std]
#![no_main]

//! Changes the settings of the user. Every change is visible and saved at once.

use core::fmt::Write;

use libdelta::delta_abi::{KeyCode, SVC_AUDIO};
use libdelta::{println, service_lookup};
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::i18n::{self, tr};
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::theme::{self, SCHEMES};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
    settings,
};

const WIDTH: i32 = 560;
const HEIGHT: i32 = 284;
/// Height of the settings for sound, which need a sound device.
const SOUND_HEIGHT: i32 = 136;
const MARGIN: i32 = 24;
const ROOM: i32 = WIDTH - 2 * MARGIN;

/// Something that can be changed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Language,
    Color,
    FirstSteps,
    MenuKey,
    Sounds,
    Volume,
}

const ROWS: [Row; 6] = [
    Row::Language,
    Row::Color,
    Row::FirstSteps,
    Row::MenuKey,
    Row::Sounds,
    Row::Volume,
];
/// Volume between two choices.
const VOLUME_STEP: u8 = 20;

impl Row {
    fn choices(self) -> usize {
        match self {
            Self::Language | Self::MenuKey => 2,
            Self::Color => SCHEMES.len(),
            Self::FirstSteps => 1,
            Self::Sounds => settings::sound_choices().iter().flatten().count() + 1,
            Self::Volume => usize::from(100 / VOLUME_STEP) + 1,
        }
    }

    fn chosen(self) -> usize {
        match self {
            Self::Language => usize::from(i18n::polish()),
            Self::Color => theme::scheme(),
            Self::FirstSteps => 0,
            Self::MenuKey => usize::from(!settings::menu_key(&settings::load())),
            Self::Sounds => {
                let name = settings::sounds(&settings::load());
                let choices = settings::sound_choices();
                let found = choices.iter().flatten().position(|choice| *choice == name);
                found.unwrap_or(self.choices() - 1)
            }
            Self::Volume => {
                let volume = settings::get(&settings::load(), "vol").and_then(|v| v.parse().ok());
                usize::from(volume.unwrap_or(80u8).min(100) / VOLUME_STEP)
            }
        }
    }

    /// Place of a choice.
    fn area(self, choice: usize) -> Rect {
        let (y, h) = match self {
            Self::Language => (40, 34),
            Self::Color => (104, 62),
            Self::FirstSteps | Self::MenuKey => (196, 34),
            Self::Sounds => (260, 34),
            Self::Volume => (324, 34),
        };
        let count = self.choices() as i32;
        // These two share a line.
        let (x, room) = match self {
            Self::FirstSteps => (MARGIN, ROOM / 2 - 5),
            Self::MenuKey => (MARGIN + ROOM / 2 + 5, ROOM / 2 - 5),
            _ => (MARGIN, ROOM),
        };
        let step = (room + 10) / count;
        Rect::new(x + choice as i32 * step, y, step - 10, h)
    }

    fn choose(self, choice: usize) -> libdelta::Result<()> {
        let mut number = Text::<4>::default();
        let _ = write!(number, "{choice}");
        let sounds = settings::sound_choices()[..].get(choice).copied().flatten();
        let sounds = sounds.unwrap_or(Text::from("off"));
        if self == Self::Volume {
            number = Text::default();
            let _ = write!(number, "{}", choice * usize::from(VOLUME_STEP));
        }
        let (key, value) = match self {
            Self::Sounds => ("sounds", &*sounds),
            Self::Volume => ("vol", &*number),
            Self::Language => ("lang", ["en", "pl"][choice]),
            Self::MenuKey => ("menu_key", ["1", "0"][choice]),
            Self::Color => ("accent", &*number),
            Self::FirstSteps => return client::open_path(0, "Setup"),
        };
        settings::save(&settings::set(&settings::load(), key, value))?;
        settings::load();
        client::settings_changed()?;
        if matches!(self, Self::Sounds | Self::Volume) {
            sound::play(Sound::Notice);
        }
        Ok(())
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let has_sound = service_lookup(SVC_AUDIO).is_ok();
    let rows = if has_sound { &ROWS[..] } else { &ROWS[..4] };
    let height = HEIGHT + if has_sound { SOUND_HEIGHT } else { 0 };
    let mut window = match Window::open("Settings", WIDTH as usize, height as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    let mut row = 0;
    let mut saved = true;
    loop {
        draw(&mut window.canvas(), rows, rows[row], saved);
        window.present();
        let current = rows[row];
        let (count, chosen) = (current.choices(), current.chosen());
        let choice = match window.event(1000) {
            Some(Event::Key(key, _)) => match key {
                KeyCode::Up => {
                    row = (row + rows.len() - 1) % rows.len();
                    None
                }
                KeyCode::Down | KeyCode::Tab => {
                    row = (row + 1) % rows.len();
                    None
                }
                KeyCode::Left if count > 1 => Some((chosen + count - 1) % count),
                KeyCode::Right if count > 1 => Some((chosen + 1) % count),
                KeyCode::Enter if count == 1 => Some(0),
                KeyCode::Esc => return 0,
                _ => None,
            },
            Some(Event::Click { x, y, .. }) => rows.iter().enumerate().find_map(|(i, other)| {
                let hit = (0..other.choices()).find(|c| other.area(*c).contains(x, y));
                row = if hit.is_some() { i } else { row };
                hit
            }),
            _ => None,
        };
        if let Some(choice) = choice {
            saved = rows[row].choose(choice).is_ok();
            if !saved {
                sound::play(Sound::Exclamation);
            }
        }
    }
}

fn draw(canvas: &mut Canvas, rows: &[Row], active: Row, saved: bool) {
    canvas.fill(canvas.clip(), BG);
    for &row in rows {
        let title = match row {
            Row::Language => tr("Language", "Język"),
            Row::Color => tr("Color", "Kolor"),
            Row::Sounds => tr("Sounds", "Dźwięki"),
            Row::Volume => tr("Volume", "Głośność"),
            Row::MenuKey => tr("F2 key", "Klawisz F2"),
            Row::FirstSteps => tr("First start", "Pierwsze uruchomienie"),
        };
        let color = if row == active { ACCENT_AMBER } else { MUTED };
        canvas.text(&font::BOLD, row.area(0).x, row.area(0).y - 22, title, color);
        for choice in 0..row.choices() {
            let area = row.area(choice);
            let chosen = choice == row.chosen() && row.choices() > 1;
            let filled = chosen || (row == active && row.choices() == 1);
            canvas.rounded(area, 8, if filled { PANEL_ALT } else { PANEL }, 255);
            canvas.outline(area, 8, if filled { ACCENT } else { BORDER });
            let (sounds, short): (Text<32>, Text<60>);
            let mut percent = Text::<8>::default();
            let (label, place) = match row {
                Row::Language => (["English", "Polski"][choice], area),
                Row::Sounds => {
                    let names = settings::sound_choices();
                    sounds = names.get(choice).copied().flatten().unwrap_or_default();
                    let label = match &*sounds {
                        "" => tr("Off", "Wyłączone"),
                        "tones" => tr("Tones", "Tony"),
                        name => name,
                    };
                    short = font::TEXT.shorten(label, area.w - 8);
                    (&*short, area)
                }
                Row::Volume => {
                    let _ = write!(percent, "{}%", choice * usize::from(VOLUME_STEP));
                    (&*percent, area)
                }
                Row::MenuKey => {
                    let labels = tr(["★ menu", "Off"], ["Menu ★", "Wyłączony"]);
                    (labels[choice], area)
                }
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
    canvas.text(&font::TEXT, MARGIN, canvas.height() - 28, hint, MUTED);
}
