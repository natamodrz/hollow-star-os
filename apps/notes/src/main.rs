#![no_std]
#![no_main]

//! Text editor. Saves by itself while the user types.

mod text;

use core::fmt::Write;

use libdelta::delta_abi::{CLIPBOARD_SIZE, KeyCode, errno};
use libdelta::{Result, fs, println, uptime_ms};
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::{ACCENT, ACCENT_DIM, BG, BORDER, Canvas, MUTED, PANEL, Rect, TEXT, Text, font};
use text::{Document, LINE_HEIGHT};

const HEADER: i32 = 30;
const MARGIN: i32 = 14;
const SAVE_MS: u64 = 1000;

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    match run() {
        Ok(()) => 0,
        Err(code) => {
            println!("Notes ended: error {code}");
            1
        }
    }
}

struct Notes {
    path: Text<64>,
    document: &'static mut Document,
    /// When the first unsaved change was made.
    changed: Option<u64>,
    status: Text<40>,
    /// First visible line.
    top: usize,
}

fn run() -> Result<()> {
    let path = Window::argument()?;
    let mut window = Window::resizable("Notes", 520, 380)?;
    window.reports_close = true;
    let mut notes = Notes {
        path: Text::default(),
        document: Document::new()?,
        changed: None,
        status: Text::default(),
        top: 0,
    };
    if !path.is_empty() {
        notes.open(&path);
    }
    loop {
        notes.draw(&mut window.canvas());
        window.present();
        loop {
            let event = window.event(250);
            if event == Some(Event::Close) {
                notes.save();
                return Ok(());
            }
            let due = notes.changed.is_some_and(|t| uptime_ms() - t >= SAVE_MS);
            if due {
                notes.save();
            }
            if let Some(event) = event {
                notes.react(event, &window.canvas());
            }
            if due || event.is_some() {
                break;
            }
        }
    }
}

impl Notes {
    /// Shows another file, unless the text here cannot be saved.
    fn open(&mut self, path: &str) {
        if !self.save() {
            return;
        }
        let text = fs::stat(path).and_then(|stat| match stat.is_dir {
            true => Err(errno::EINVAL),
            false => fs::read(path),
        });
        if text.is_ok_and(|text| self.document.load(&text)) {
            self.path = Text::from(path);
            self.status = Text::default();
            self.top = 0;
        } else {
            self.status = Text::from(tr(
                "Not a text, or too long",
                "To nie tekst albo jest za długi",
            ));
        }
    }

    /// Returns whether nothing is left to save.
    fn save(&mut self) -> bool {
        if self.changed.is_none() {
            return true;
        }
        if self.path.is_empty() {
            let note = tr("Note", "Notatka");
            let free = (1..1000).find_map(|number| {
                let mut path = Text::<64>::default();
                let _ = write!(path, "/user/desktop/{note} {number}.txt");
                fs::stat(&path).is_err().then_some(path)
            });
            self.path = free.unwrap_or_default();
        }
        let saved = fs::write(&self.path, self.document.bytes()).is_ok();
        // Tries again later if it failed.
        self.changed = (!saved).then(uptime_ms);
        self.status = Text::from(if saved {
            tr("Saved", "Zapisano")
        } else {
            tr("Cannot be saved here", "Tu nie można zapisać")
        });
        saved
    }

    fn react(&mut self, event: Event, canvas: &Canvas) {
        let width = canvas.width() - 2 * MARGIN;
        let rows = ((canvas.height() - HEADER - MARGIN) / LINE_HEIGHT) as usize;
        if let Event::Drop { path, .. } = event {
            return self.open(&path);
        }
        let document = &mut *self.document;
        let edited = match event {
            Event::Key(KeyCode::Char, ch) => document.insert(ch.encode_utf8(&mut [0; 4])),
            Event::Key(KeyCode::Enter, _) => document.insert("\n"),
            Event::Key(KeyCode::Tab, _) => document.insert("  "),
            Event::Key(KeyCode::Backspace, _) => document.erase(),
            Event::Key(KeyCode::CtrlA, _) => {
                document.select_all();
                return;
            }
            Event::Key(key @ (KeyCode::CtrlC | KeyCode::CtrlX), _) => {
                let text = &document.text()[document.selection()];
                let copied = !text.is_empty() && client::copy(text).is_ok();
                if !copied && !text.is_empty() {
                    self.status = Text::from(tr("Too long to copy", "Za długie, żeby skopiować"));
                }
                // Text that could not be copied stays.
                copied && key == KeyCode::CtrlX && document.erase()
            }
            Event::Key(KeyCode::CtrlV, _) => {
                client::paste(&mut [0; CLIPBOARD_SIZE]).is_ok_and(|text| document.insert(text))
            }
            Event::Key(KeyCode::CtrlS, _) => {
                self.changed.get_or_insert(0);
                self.save();
                return;
            }
            Event::Key(key, _) => {
                match key {
                    KeyCode::Left => document.step(false),
                    KeyCode::Right => document.step(true),
                    KeyCode::Up => document.step_line(width, -1),
                    KeyCode::Down => document.step_line(width, 1),
                    _ => return,
                }
                false
            }
            Event::Click { x, y, .. } | Event::Drag { x, y, .. } => {
                let row = (y - HEADER - 8).max(0) / LINE_HEIGHT;
                document.place(width, self.top + row as usize, x - MARGIN);
                if matches!(event, Event::Click { .. }) {
                    document.select_nothing();
                }
                false
            }
            Event::Scroll(steps) => {
                let last = document.lines(width).count().saturating_sub(1);
                let top = self.top as i32 - i32::from(steps) * 3;
                self.top = top.clamp(0, last as i32) as usize;
                return;
            }
            _ => return,
        };
        if edited {
            self.changed.get_or_insert(uptime_ms());
            self.status = Text::from(tr("Editing", "Edycja"));
        }
        let (row, _) = document.position(width);
        self.top = self.top.clamp((row + 1).saturating_sub(rows), row);
    }

    fn draw(&self, canvas: &mut Canvas) {
        let (w, h) = (canvas.width(), canvas.height());
        canvas.fill(Rect::new(0, 0, w, h), BG);
        canvas.fill(Rect::new(0, 0, w, HEADER), PANEL);
        canvas.fill(Rect::new(0, HEADER - 1, w, 1), BORDER);
        let name = if self.path.is_empty() {
            tr("New note", "Nowa notatka")
        } else {
            &self.path
        };
        canvas.text(&font::TEXT, MARGIN, 10, name, MUTED);
        let x = w - MARGIN - font::TEXT.width(&self.status);
        canvas.text(&font::TEXT, x, 10, &self.status, ACCENT);

        canvas.set_clip(Rect::new(0, HEADER, w, h - HEADER));
        let width = w - 2 * MARGIN;
        let y = |row: usize| HEADER + 8 + (row - self.top) as i32 * LINE_HEIGHT;
        let selection = self.document.selection();
        let visible = (h / LINE_HEIGHT) as usize;
        let lines = self.document.lines(width).enumerate();
        for (row, line) in lines.skip(self.top).take(visible) {
            let text = self.document.text();
            let start = selection.start.clamp(line.start, line.end);
            let end = selection.end.clamp(line.start, line.end);
            if start < end {
                let x = MARGIN + font::TEXT.width(&text[line.start..start]);
                // A selected line break is as wide as a space.
                let w = font::TEXT.width(text[start..end].trim_end_matches('\n'));
                canvas.fill(Rect::new(x, y(row), w.max(4), LINE_HEIGHT), ACCENT_DIM);
            }
            let text = &text[line];
            canvas.text(
                &font::TEXT,
                MARGIN,
                y(row) + 4,
                text.trim_end_matches('\n'),
                TEXT,
            );
        }
        let (row, x) = self.document.position(width);
        if row >= self.top {
            canvas.fill(Rect::new(MARGIN + x, y(row) + 1, 2, 16), ACCENT);
        }
    }
}
