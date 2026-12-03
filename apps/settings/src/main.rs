#![no_std]
#![no_main]

//! Changes the settings of the user. Every change is visible and saved at once. Programs can add
//! pages (see `libdelta_ui::pages`).

use libdelta::delta_abi::KeyCode;
use libdelta::{Result, println, service_lookup};
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::i18n::{self, tr};
use libdelta_ui::sidebar::{self, Sidebar};
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::theme::{self, SCHEMES};
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
    pages, settings,
};

const WIDTH: i32 = 660;
const HEIGHT: i32 = 400;
const LEFT: i32 = sidebar::WIDTH + 24;
const ROOM: i32 = WIDTH - LEFT - 24;
const TOP: i32 = 56;
const GAP: i32 = 10;
const MAX_ROWS: usize = 6;
const MAX_CHOICES: usize = 6;
const DIGITS: [&str; 6] = ["0", "1", "2", "3", "4", "5"];

/// One thing that can be changed.
#[derive(Clone, Copy)]
struct Row<'a> {
    key: &'a str,
    title: &'a str,
    /// Values and their names.
    choices: [(Text<32>, Text<48>); MAX_CHOICES],
    count: usize,
    y: i32,
}

impl<'a> Row<'a> {
    fn new(key: &'a str, text: &'a str, y: i32) -> Self {
        let (title, choices) = text.split_once(';').unwrap_or((text, ""));
        let mut row = Self {
            key,
            title,
            choices: Default::default(),
            count: 0,
            y,
        };
        match key {
            "accent" => {
                for (scheme, number) in SCHEMES.iter().zip(DIGITS) {
                    row.add(number, tr(scheme.name, scheme.polish));
                }
            }
            "sounds" => {
                for name in settings::sound_choices().iter().flatten() {
                    let tones = &**name == "tones";
                    row.add(name, if tones { tr("Tones", "Tony") } else { name });
                }
                row.add("off", tr("Off", "Wyłączone"));
            }
            _ => {
                for choice in choices.split(';') {
                    if let Some((value, name)) = choice.trim().split_once(' ') {
                        row.add(value, pages::local(name));
                    }
                }
            }
        }
        row
    }

    fn add(&mut self, value: &str, name: &str) {
        if let Some(choice) = self.choices.get_mut(self.count) {
            *choice = (Text::from(value), Text::from(name));
            self.count += 1;
        }
    }

    fn opens(&self) -> bool {
        self.key == "open"
    }

    /// Number of the current value. The first one is used if nothing was chosen yet.
    fn chosen(&self) -> usize {
        let all = settings::load();
        let mut value = Text::<32>::from(settings::get(&all, self.key).unwrap_or(""));
        match self.key {
            "sounds" => value = settings::sounds(&all),
            "accent" => return theme::scheme(),
            "lang" => return usize::from(i18n::polish()),
            // Other editions have more steps.
            "vol" => return usize::from(value.parse().unwrap_or(80u8).min(100) / 20),
            _ => {}
        }
        let choices = self.choices[..self.count].iter();
        choices.map(|c| c.0).position(|c| c == value).unwrap_or(0)
    }

    /// Place of a choice.
    fn area(&self, choice: usize) -> Rect {
        let columns = match self.count {
            5.. if matches!(self.key, "sounds" | "accent") => 3,
            _ => self.count.max(1),
        };
        let step = (ROOM + GAP) / columns as i32;
        let height = self.choice_height();
        let x = LEFT + (choice % columns) as i32 * step;
        let y = self.y + 24 + (choice / columns) as i32 * (height + GAP);
        Rect::new(x, y, step - GAP, height)
    }

    fn choice_height(&self) -> i32 {
        if self.key == "accent" { 62 } else { 34 }
    }

    /// Where the next row starts.
    fn end(&self) -> i32 {
        let last = self.area(self.count.max(1) - 1);
        last.y + last.h + 20
    }

    fn choose(&self, choice: usize) -> Result<()> {
        let value = &*self.choices[choice].0;
        if self.opens() {
            return client::open_path(0, value);
        }
        settings::save(&settings::set(&settings::load(), self.key, value))?;
        settings::load();
        client::settings_changed()?;
        if matches!(self.key, "sounds" | "vol") {
            sound::play(Sound::Notice);
        }
        Ok(())
    }

    fn draw(&self, canvas: &mut Canvas, active: bool) {
        let color = if active { ACCENT_AMBER } else { MUTED };
        canvas.text(&font::BOLD, LEFT, self.y, pages::local(self.title), color);
        let chosen = self.chosen();
        for (i, (_, name)) in self.choices[..self.count].iter().enumerate() {
            let area = self.area(i);
            let filled = if self.opens() { active } else { i == chosen };
            canvas.rounded(area, 8, if filled { PANEL_ALT } else { PANEL }, 255);
            canvas.outline(area, 8, if filled { ACCENT } else { BORDER });
            let mut place = area;
            if self.key == "accent" {
                let dot = Rect::new(area.x + area.w / 2 - 12, area.y + 10, 24, 24);
                // One bit off, because the canvas replaces exact accent colors.
                canvas.rounded(dot, 12, SCHEMES[i].primary ^ 1, 255);
                place = Rect::new(area.x, area.y + 40, area.w, 18);
            }
            let name = font::TEXT.shorten(name, area.w - 6);
            canvas.text_centered(&font::TEXT, place, &name, TEXT);
        }
    }
}

/// Everything that can be changed on a page.
fn rows<'a>(bar: &Sidebar<'a>) -> [Option<Row<'a>>; MAX_ROWS] {
    let mut rows = [None; MAX_ROWS];
    let mut y = TOP;
    let entries = pages::visible(bar.pages, bar.page());
    for (row, (key, text)) in rows.iter_mut().zip(entries) {
        let new = Row::new(key, text, y);
        y = new.end();
        *row = Some(new);
    }
    rows
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let wanted = Window::argument().unwrap_or_default();
    let mut window = match Window::open("Settings", WIDTH as usize, HEIGHT as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    let text: Text<8192> = pages::load(pages::SETTINGS, include_str!("pages.txt"));
    let mut bar = Sidebar {
        pages: &text,
        // Some pages need a device.
        shown: |text, page| {
            let needs = pages::property(text, page, "needs");
            needs.is_none_or(|service| service_lookup(service).is_ok())
        },
        selected: 0,
        height: window.canvas().height(),
    };
    let found = bar.titles().position(|page| pages::same(page, &wanted));
    bar.selected = found.unwrap_or(0);
    let (mut active, mut saved) = (0, true);
    loop {
        let rows = rows(&bar);
        draw(&mut window.canvas(), &bar, &rows, active, saved);
        window.present();
        let count = rows.iter().flatten().count();
        let (choices, chosen) = rows[active].map_or((0, 0), |row| (row.count, row.chosen()));
        let opens = rows[active].is_some_and(|row| row.opens());
        let mut page = bar.selected;
        let choice = match window.event(1000) {
            Some(Event::Key(key, _)) => match key {
                KeyCode::Tab => {
                    page = (page + 1) % bar.count();
                    None
                }
                KeyCode::Up => {
                    active = active.saturating_sub(1);
                    None
                }
                KeyCode::Down => {
                    active = (active + 1).min(count.max(1) - 1);
                    None
                }
                KeyCode::Left if choices > 1 => Some((chosen + choices - 1) % choices),
                KeyCode::Right if choices > 1 => Some((chosen + 1) % choices),
                KeyCode::Enter if opens && choices > 0 => Some(0),
                KeyCode::Esc => return 0,
                _ => None,
            },
            Some(Event::Click { x, y, .. }) => {
                page = bar.hit(x, y).unwrap_or(page);
                rows.iter().flatten().enumerate().find_map(|(i, row)| {
                    let hit = (0..row.count).find(|c| row.area(*c).contains(x, y))?;
                    active = i;
                    Some(hit)
                })
            }
            _ => None,
        };
        if page != bar.selected {
            (bar.selected, active, saved) = (page, 0, true);
        } else if let (Some(choice), Some(row)) = (choice, rows[active]) {
            saved = row.choose(choice).is_ok();
            if !saved {
                sound::play(Sound::Exclamation);
            }
        }
    }
}

fn draw(
    canvas: &mut Canvas,
    bar: &Sidebar,
    rows: &[Option<Row>; MAX_ROWS],
    active: usize,
    saved: bool,
) {
    canvas.fill(canvas.clip(), BG);
    bar.draw(canvas);
    canvas.text(&font::TITLE, LEFT, 18, pages::local(bar.page()), TEXT);
    for (i, row) in rows.iter().flatten().enumerate() {
        row.draw(canvas, i == active);
    }
    let hint = match saved {
        true => tr(
            "[Tab] Page   [Up, Down] Setting   [Left, Right] Change",
            "[Tab] Strona   [Góra, Dół] Ustawienie   [Lewo, Prawo] Zmiana",
        ),
        false => tr(
            "This did not work. Is there a disk with /user?",
            "To się nie udało. Czy jest dysk z /user?",
        ),
    };
    canvas.text(&font::TEXT, LEFT, canvas.height() - 28, hint, MUTED);
}
