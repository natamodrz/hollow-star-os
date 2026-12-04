#![no_std]
#![no_main]

//! Calculator with exact decimal numbers.

mod number;

use libdelta::delta_abi::{CLIPBOARD_SIZE, KeyCode};
use libdelta::println;
use libdelta_ui::client::{self, Event, MenuBar, Pointer, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::{ACCENT, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font};
use number::Number;

const WIDTH: i32 = 272;
const HEIGHT: i32 = 352;
const EDGE: i32 = 14;
const COLUMNS: i32 = 4;
const ROWS: i32 = KEYS.len() as i32 / COLUMNS;
const KEYS_TOP: i32 = 94;
/// Longest number that can be typed.
const DIGITS: usize = 15;

/// Row by row. `c` clears, `<` removes a digit, and `n` changes the sign.
const KEYS: [char; 20] = [
    'c', '<', '%', '/', '7', '8', '9', '*', '4', '5', '6', '-', '1', '2', '3', '+', 'n', '0', '.',
    '=',
];

#[derive(Default)]
struct Calculator {
    /// Number that is being typed.
    entry: Text<24>,
    /// Result so far. `None` after an error.
    result: Option<Number>,
    /// What happens with the next number.
    operation: Option<char>,
}

impl Calculator {
    fn press(&mut self, key: char) {
        match key {
            '0'..='9' if self.entry.len() < DIGITS => {
                if &*self.entry == "0" {
                    self.entry.pop();
                }
                self.entry.push(key);
            }
            '.' if !self.entry.contains('.') && self.entry.len() < DIGITS => {
                if self.entry.is_empty() {
                    self.entry.push('0');
                }
                self.entry.push('.');
            }
            '<' => self.entry.pop(),
            'n' => self.change(|value| Number::default().subtract(value)),
            '%' => self.change(|value| value.divide(Number::from(100))),
            'c' => {
                *self = Self {
                    result: Some(Number::default()),
                    ..Self::default()
                }
            }
            '+' | '-' | '*' | '/' | '=' => {
                self.calculate();
                self.operation = Some(key).filter(|key| *key != '=');
            }
            _ => {}
        }
    }

    /// Changes the number on the display.
    fn change(&mut self, with: impl Fn(Number) -> Option<Number>) {
        match Number::parse(&self.entry) {
            Some(value) => {
                let value = with(value).map(Number::text);
                self.entry = value.unwrap_or_default();
            }
            None => self.result = self.result.and_then(with),
        }
    }

    fn calculate(&mut self) {
        let Some(value) = Number::parse(&self.entry) else {
            return;
        };
        self.entry = Text::default();
        self.result = match (self.operation, self.result) {
            (None, _) => Some(value),
            (_, None) => None,
            (Some('+'), Some(result)) => result.add(value),
            (Some('-'), Some(result)) => result.subtract(value),
            (Some('*'), Some(result)) => result.multiply(value),
            (_, Some(result)) => result.divide(value),
        };
    }

    /// What the display shows.
    fn shown(&self) -> Text<24> {
        let mut text = match self.result {
            _ if !self.entry.is_empty() => self.entry,
            Some(result) => result.text(),
            None => Text::from(tr("Error", "Błąd")),
        };
        if tr(false, true) {
            let mut polish = Text::default();
            text.chars().for_each(|c| {
                polish.push(if c == '.' { ',' } else { c });
            });
            text = polish;
        }
        text
    }

    fn draw(&self, canvas: &mut Canvas) {
        canvas.fill(canvas.clip(), BG);
        let display = Rect::new(EDGE, EDGE, canvas.width() - 2 * EDGE, 66);
        canvas.rounded(display, 9, PANEL, 255);
        canvas.outline(display, 9, BORDER);
        let text = self.shown();
        // The last digits stay visible.
        let clip = canvas.clip();
        canvas.set_clip(display.grow(-8));
        let x = display.x + display.w - 14 - font::TITLE.width(&text);
        canvas.text(&font::TITLE, x, display.y + 30, &text, TEXT);
        canvas.set_clip(clip);
        if let Some(operation) = self.operation {
            let area = Rect::new(display.x + 8, display.y + 6, 22, 26);
            canvas.text_centered(&font::TITLE, area, label(operation), ACCENT);
        }
        for (i, key) in KEYS.into_iter().enumerate() {
            let area = key_area(canvas, i);
            let color = match key {
                '=' => ACCENT,
                '0'..='9' | '.' | 'n' => PANEL_ALT,
                _ => PANEL,
            };
            canvas.rounded(area, 8, color, 255);
            canvas.outline(area, 8, BORDER);
            let color = match key {
                '=' => BG,
                '0'..='9' | '.' => TEXT,
                'n' | '<' | 'c' | '%' => MUTED,
                _ => ACCENT,
            };
            canvas.text_centered(&font::TITLE, area, label(key), color);
        }
    }
}

fn label(key: char) -> &'static str {
    match key {
        '.' => tr(".", ","),
        'c' => "C",
        'n' => "+/-",
        '<' => "←",
        '*' => "×",
        '/' => "÷",
        '-' => "–",
        _ => {
            const PLAIN: &str = "0123456789+=%";
            let start = PLAIN.find(key).unwrap_or(0);
            &PLAIN[start..=start]
        }
    }
}

fn key_area(canvas: &Canvas, index: usize) -> Rect {
    let (column, row) = (index as i32 % COLUMNS, index as i32 / COLUMNS);
    let x = |column| EDGE + column * (canvas.width() - 2 * EDGE) / COLUMNS;
    let y = |row| KEYS_TOP + row * (canvas.height() - KEYS_TOP - EDGE / 2) / ROWS;
    let (left, top) = (x(column), y(row));
    Rect::new(left, top, x(column + 1) - left, y(row + 1) - top).grow(-3)
}

fn key_at(canvas: &Canvas, x: i32, y: i32) -> Option<char> {
    let mut keys = KEYS.into_iter().enumerate();
    let hit = keys.find(|(i, _)| key_area(canvas, *i).contains(x, y));
    hit.map(|(_, key)| key)
}

fn menus(bar: &mut MenuBar) {
    bar.menu(tr("Edit", "Edycja"))
        .item(tr("Copy\tCtrl+C", "Kopiuj\tCtrl+C"), KeyCode::CtrlC, '\0')
        .item(tr("Paste\tCtrl+V", "Wklej\tCtrl+V"), KeyCode::CtrlV, '\0')
        .item(tr("Clear\tC", "Wyczyść\tC"), KeyCode::Char, 'c');
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let mut window = match Window::growable("Calculator", WIDTH as usize, HEIGHT as usize) {
        Ok(window) => window,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    window.set_menus(menus);
    let mut calculator = Calculator::default();
    calculator.press('c');
    loop {
        calculator.draw(&mut window.canvas());
        window.present();
        let event = window.event(60_000);
        if let Some(Event::Hover { x, y }) = event {
            window.pointer = Pointer::hand(key_at(&window.canvas(), x, y).is_some());
            continue;
        }
        match event {
            Some(Event::Key(KeyCode::Char, key)) => calculator.press(match key {
                ',' => '.',
                'C' => 'c',
                key => key,
            }),
            Some(Event::Key(KeyCode::Enter, _)) => calculator.press('='),
            Some(Event::Key(KeyCode::Backspace, _)) => calculator.press('<'),
            Some(Event::Key(KeyCode::CtrlC, _)) => {
                let _ = client::copy(&calculator.shown());
            }
            Some(Event::Key(KeyCode::CtrlV, _)) => {
                let mut buffer = [0; CLIPBOARD_SIZE];
                let text = client::paste(&mut buffer).unwrap_or("");
                for key in text.trim().chars().take(20) {
                    match key {
                        '0'..='9' | '.' => calculator.press(key),
                        ',' => calculator.press('.'),
                        _ => {}
                    }
                }
            }
            Some(Event::Key(KeyCode::Esc, _)) => return 0,
            Some(Event::Click { x, y, .. }) => {
                if let Some(key) = key_at(&window.canvas(), x, y) {
                    calculator.press(key);
                }
            }
            _ => {}
        }
    }
}
