#![no_std]
#![no_main]

//! Calculator with exact decimal numbers, powered by the Neutron UI framework (`libneutron`).

mod number;

use libdelta::delta_abi::{CLIPBOARD_SIZE, KeyCode};
use libdelta::println;
use libdelta_ui::Text;
use libdelta_ui::client::{self, MenuBar};
use libdelta_ui::i18n::tr;
use libneutron::{AppEvent, NeutronApp, Style, StyleSheet, Tree, Widget};
use number::Number;

const WIDTH: usize = 272;
const HEIGHT: usize = 352;
/// Longest number that can be typed.
const DIGITS: usize = 15;

/// Row by row. `c` clears, `<` removes a digit, and `n` changes the sign.
const KEYS: [char; 20] = [
    'c', '<', '%', '/', '7', '8', '9', '*', '4', '5', '6', '-', '1', '2', '3', '+', 'n', '0', '.',
    '=',
];

/// Declarative Neutron CSS stylesheet for the resizable Calculator window.
const STYLE_CSS: &str = "
.root { display: flex; flex-direction: column; padding: 14px; gap: 12px; background: var(--bg); }
.display { display: flex; flex-direction: row; height: 66px; padding: 10px; background: var(--panel); border-color: var(--border); border-radius: 9px; }
.op { width: 26px; font-size: title; color: var(--accent); align-items: center; }
.value { flex-grow: 1; font-size: title; color: var(--text); align-items: end; }
.keypad { display: grid; grid-template-columns: 4; gap: 6px; flex-grow: 1; }
.key { background: var(--panel); color: var(--accent); border-color: var(--border); border-radius: 8px; font-size: title; transition: 90ms; }
.key:hover { border-color: var(--accent); background: var(--panel-alt); }
.digit { background: var(--panel-alt); color: var(--text); }
.digit:hover { border-color: var(--accent); }
.muted { color: var(--muted); }
.eq { background: var(--accent); color: var(--bg); border-color: var(--accent); }
.eq:hover { background: var(--accent-amber); }
";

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

    fn build_ui(&self, sheet: &StyleSheet, tree: &mut Tree<32>) {
        let root = tree.add(
            None,
            Widget::Container,
            sheet.resolve(Style::default(), &[".root"]),
            None,
        );
        let display = tree.add(
            Some(root),
            Widget::Container,
            sheet.resolve(Style::default(), &[".display"]),
            None,
        );
        let op_str = self.operation.map_or("", label);
        tree.add(
            Some(display),
            Widget::Label(Text::from(op_str)),
            sheet.resolve(Style::default(), &[".op"]),
            None,
        );
        let shown = self.shown();
        tree.add(
            Some(display),
            Widget::Label(Text::from(&*shown)),
            sheet.resolve(Style::default(), &[".value"]),
            None,
        );
        let keypad = tree.add(
            Some(root),
            Widget::Container,
            sheet.resolve(Style::default(), &[".keypad"]),
            None,
        );
        for (i, key) in KEYS.into_iter().enumerate() {
            let (base_sel, hover_sel): (&[&str], &[&str]) = match key {
                '=' => (&[".key", ".eq"], &[".key", ".eq", ".eq:hover"]),
                '0'..='9' | '.' => (&[".key", ".digit"], &[".key", ".digit", ".digit:hover"]),
                'n' => (
                    &[".key", ".digit", ".muted"],
                    &[".key", ".digit", ".digit:hover"],
                ),
                '<' | 'c' | '%' => (&[".key", ".muted"], &[".key", ".muted", ".key:hover"]),
                _ => (&[".key"], &[".key", ".key:hover"]),
            };
            let style = sheet.resolve(Style::default(), base_sel);
            let hover = sheet.resolve(style, hover_sel);
            tree.add(
                Some(keypad),
                Widget::Button {
                    label: Text::from(label(key)),
                    action: i as u32,
                },
                style,
                Some(hover),
            );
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

fn menus(bar: &mut MenuBar) {
    bar.menu(tr("Edit", "Edycja"))
        .item(tr("Copy\tCtrl+C", "Kopiuj\tCtrl+C"), KeyCode::CtrlC, '\0')
        .item(tr("Paste\tCtrl+V", "Wklej\tCtrl+V"), KeyCode::CtrlV, '\0')
        .item(tr("Clear\tC", "Wyczyść\tC"), KeyCode::Char, 'c');
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let mut app = match NeutronApp::<32>::open("Calculator", WIDTH, HEIGHT) {
        Ok(app) => app,
        Err(code) => {
            println!("No window: error {code}");
            return 1;
        }
    };
    app.set_menus(menus);
    let sheet = StyleSheet::parse(STYLE_CSS);
    let mut calculator = Calculator::default();
    calculator.press('c');

    let _ = app.run(
        &mut calculator,
        |calc, tree| calc.build_ui(&sheet, tree),
        |_app, calc, event| {
            match event {
                AppEvent::Action(i) => {
                    if let Some(&key) = KEYS.get(i as usize) {
                        calc.press(key);
                    }
                }
                AppEvent::Key(KeyCode::Char, key) => calc.press(match key {
                    ',' => '.',
                    'C' => 'c',
                    key => key,
                }),
                AppEvent::Key(KeyCode::Enter, _) => calc.press('='),
                AppEvent::Key(KeyCode::Backspace, _) => calc.press('<'),
                AppEvent::Key(KeyCode::CtrlC, _) => {
                    let _ = client::copy(&calc.shown());
                }
                AppEvent::Key(KeyCode::CtrlV, _) => {
                    let mut buffer = [0; CLIPBOARD_SIZE];
                    let text = client::paste(&mut buffer).unwrap_or("");
                    for key in text.trim().chars().take(20) {
                        match key {
                            '0'..='9' | '.' => calc.press(key),
                            ',' => calc.press('.'),
                            _ => {}
                        }
                    }
                }
                AppEvent::Key(KeyCode::Esc, _) => return false,
                AppEvent::Settings | AppEvent::Resize(..) | AppEvent::Key(..) => {}
            }
            true
        },
    );
    0
}
