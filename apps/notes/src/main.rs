#![no_std]
#![no_main]

//! Text editor. Saves by itself while the user types.

mod text;

use core::fmt::Write;

use libdelta::delta_abi::{
    ARROW_SHIFT, CLIPBOARD_SIZE, KeyCode, LAUNCH_FOLDER, SPECIAL_KEY_CHARS, errno,
};
use libdelta::{Result, clock, fs, println, uptime_ms};
use libdelta_ui::client::{self, Event, MenuBar, Pointer, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::scroll::{self, ScrollBar, View};
use libdelta_ui::{
    ACCENT, ACCENT_DIM, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
    settings,
};
use text::{Document, LINE_HEIGHT};

const HEADER: i32 = 30;
const MARGIN: i32 = 14;
const SAVE_MS: u64 = 1000;
const PICKER_COLS: usize = 13;
const PICKER_CELL: i32 = 28;
const PICKER_PAD: i32 = 8;
// Items of the menus that have no key.
const OPEN: char = 'o';
const DATE: char = 'd';
const SYMBOLS: char = 's';
const NORMAL: char = 'n';
const MONO: char = 'm';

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

fn menus(bar: &mut MenuBar) {
    bar.menu(tr("File", "Plik"))
        .item(
            tr("New note\tCtrl+N", "Nowa notatka\tCtrl+N"),
            KeyCode::CtrlN,
            '\0',
        )
        .item(tr("Open…", "Otwórz…"), KeyCode::MenuAction, OPEN)
        .item(tr("Save\tCtrl+S", "Zapisz\tCtrl+S"), KeyCode::CtrlS, '\0');
    bar.menu(tr("Edit", "Edycja"))
        .item(tr("Cut\tCtrl+X", "Wytnij\tCtrl+X"), KeyCode::CtrlX, '\0')
        .item(tr("Copy\tCtrl+C", "Kopiuj\tCtrl+C"), KeyCode::CtrlC, '\0')
        .item(tr("Paste\tCtrl+V", "Wklej\tCtrl+V"), KeyCode::CtrlV, '\0')
        .item(
            tr("Select all\tCtrl+A", "Zaznacz wszystko\tCtrl+A"),
            KeyCode::CtrlA,
            '\0',
        )
        .item(
            tr("Date and time", "Data i godzina"),
            KeyCode::MenuAction,
            DATE,
        )
        .item(tr("Symbols…", "Symbole…"), KeyCode::MenuAction, SYMBOLS);
    bar.menu(tr("View", "Widok"))
        .item(
            tr("Normal letters", "Zwykłe litery"),
            KeyCode::MenuAction,
            NORMAL,
        )
        .item(
            tr("Letters of the same width", "Litery równej szerokości"),
            KeyCode::MenuAction,
            MONO,
        );
}

struct Notes {
    path: Text<64>,
    document: &'static mut Document,
    /// When the first unsaved change was made.
    changed: Option<u64>,
    /// The user knows that it cannot be saved.
    told: bool,
    status: Text<40>,
    /// First visible line.
    top: usize,
    bar: ScrollBar,
    /// Active cell in the special character picker when open.
    picker: Option<usize>,
}

fn run() -> Result<()> {
    let path = Window::argument()?;
    let mut window = Window::resizable("Notes", 520, 380)?;
    window.reports_close = true;
    window.set_menus(menus);
    let mut notes = Notes {
        path: Text::default(),
        document: Document::new()?,
        changed: None,
        told: false,
        status: Text::default(),
        top: 0,
        bar: ScrollBar::default(),
        picker: None,
    };
    notes.read_settings();
    if !path.is_empty() {
        notes.open(&path);
    }
    loop {
        notes.draw(&mut window.canvas());
        window.present();
        loop {
            let (width, height) = {
                let c = window.canvas();
                (c.width(), c.height())
            };
            let event = window.event_over(250, |x, y| match () {
                () if notes.picker_hit(width, height, x, y).is_some()
                    || Notes::symbols_button(width).contains(x, y) =>
                {
                    Pointer::Hand
                }
                () if y >= HEADER && x < width - scroll::WIDTH => Pointer::Text,
                () => Pointer::Arrow,
            });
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
    fn read_settings(&mut self) {
        self.document.mono = settings::get(&settings::load(), "notes_font") == Some("mono");
    }

    /// Does what an item of a menu says.
    fn choose(&mut self, item: char) {
        match item {
            OPEN => {
                let _ = client::open_path(LAUNCH_FOLDER, "/user/desktop");
            }
            DATE => {
                if let Some(time) = clock() {
                    let all = settings::load();
                    let time = settings::local_time(time, settings::timezone(&all));
                    let mut text = Text::<32>::default();
                    let (day, month, year) = (time.day, time.month, time.year);
                    let (hour, minute) = (time.hour, time.minute);
                    let _ = write!(text, "{day:02}.{month:02}.{year} {hour:02}:{minute:02}");
                    if self.document.insert(&text) {
                        self.changed.get_or_insert(uptime_ms());
                    }
                }
            }
            SYMBOLS => {
                self.picker = match self.picker {
                    Some(_) => None,
                    None => Some(0),
                };
            }
            _ => {
                let value = if item == MONO { "mono" } else { "text" };
                let new = settings::set(&settings::load(), "notes_font", value);
                // The other programs get to know it too, and so do we.
                let _ = settings::save(&new).and_then(|()| client::settings_changed());
                self.document.mono = item == MONO;
            }
        }
    }

    /// Starts an empty note, unless the text here cannot be saved.
    fn start_new(&mut self) {
        if self.save() {
            self.document.load(b"");
            (self.path, self.status, self.top) = Default::default();
        }
    }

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
        let result = fs::write(&self.path, self.document.bytes());
        let saved = result.is_ok();
        let failed = tr("Cannot be saved here", "Tu nie można zapisać");
        // Once, because it is tried again and again.
        if let Err(code) = result
            && !self.told
        {
            let _ = client::show_error(&self.path, code);
        }
        self.told = !saved;
        // Tries again later if it failed.
        self.changed = (!saved).then(uptime_ms);
        self.status = Text::from(if saved {
            tr("Saved", "Zapisano")
        } else {
            failed
        });
        saved
    }

    fn symbols_button(width: i32) -> Rect {
        let label = tr("Symbols", "Symbole");
        let w = font::TEXT.width(label) + 16;
        Rect::new(width - MARGIN - w, 4, w, HEADER - 8)
    }

    fn picker_hint() -> &'static str {
        tr(
            "[Arrows] Pick  [Enter] Insert  [Esc] Close",
            "[Strzałki] Wybierz  [Enter] Wstaw  [Esc] Zamknij",
        )
    }

    fn picker_rect(width: i32, height: i32) -> Rect {
        let rows = SPECIAL_KEY_CHARS.len().div_ceil(PICKER_COLS) as i32;
        let grid_w = PICKER_COLS as i32 * PICKER_CELL;
        let w = grid_w.max(font::TEXT.width(Self::picker_hint())) + 2 * PICKER_PAD;
        let h = rows * PICKER_CELL + 2 * PICKER_PAD + 20;
        let x = (width - MARGIN - w).max(MARGIN);
        let y = (HEADER + 6).min((height - h - 6).max(HEADER));
        Rect::new(x, y, w, h)
    }

    fn picker_grid_x(area: Rect) -> i32 {
        area.x + (area.w - PICKER_COLS as i32 * PICKER_CELL) / 2
    }

    fn picker_hit(&self, width: i32, height: i32, x: i32, y: i32) -> Option<usize> {
        self.picker?;
        let area = Self::picker_rect(width, height);
        let gx = x - Self::picker_grid_x(area);
        let gy = y - (area.y + PICKER_PAD);
        if gx < 0 || gy < 0 {
            return None;
        }
        let col = gx / PICKER_CELL;
        let row = gy / PICKER_CELL;
        if col >= PICKER_COLS as i32 {
            return None;
        }
        let index = row as usize * PICKER_COLS + col as usize;
        (index < SPECIAL_KEY_CHARS.len()).then_some(index)
    }

    fn insert_symbol(&mut self, index: usize) {
        if let Some(&(_, ch)) = SPECIAL_KEY_CHARS.get(index)
            && self.document.insert(ch.encode_utf8(&mut [0; 4]))
        {
            self.changed.get_or_insert(uptime_ms());
            self.status = Text::from(tr("Editing", "Edycja"));
        }
        self.picker = None;
    }

    fn react(&mut self, event: Event, canvas: &Canvas) {
        let (w, h) = (canvas.width(), canvas.height());
        let width = w - 2 * MARGIN;
        let rows = ((h - HEADER - MARGIN) / LINE_HEIGHT) as usize;
        if let Event::Drop { path, .. } = event {
            return self.open(&path);
        }
        match event {
            Event::Key(KeyCode::MenuAction, item) => return self.choose(item),
            Event::Key(KeyCode::CtrlN, _) => return self.start_new(),
            Event::Settings => return self.read_settings(),
            Event::Click { x, y, buttons: 1 } if Self::symbols_button(w).contains(x, y) => {
                self.picker = if self.picker.is_some() { None } else { Some(0) };
                return;
            }
            _ => {}
        }
        if let Some(sel) = self.picker {
            let count = SPECIAL_KEY_CHARS.len();
            match event {
                Event::Key(KeyCode::Esc, _) => {
                    self.picker = None;
                    return;
                }
                Event::Key(KeyCode::Left, _) => {
                    self.picker = Some((sel + count - 1) % count);
                    return;
                }
                Event::Key(KeyCode::Right, _) => {
                    self.picker = Some((sel + 1) % count);
                    return;
                }
                Event::Key(KeyCode::Up, _) => {
                    self.picker = Some(sel.saturating_sub(PICKER_COLS));
                    return;
                }
                Event::Key(KeyCode::Down, _) => {
                    self.picker = Some((sel + PICKER_COLS).min(count - 1));
                    return;
                }
                Event::Key(KeyCode::Enter, _) => return self.insert_symbol(sel),
                Event::Click { x, y, buttons: 1 } => {
                    if let Some(hit) = self.picker_hit(w, h, x, y) {
                        return self.insert_symbol(hit);
                    }
                    if Self::picker_rect(w, h).contains(x, y) {
                        return;
                    }
                    self.picker = None;
                }
                _ => {}
            }
        }
        let view = self.view(canvas);
        if let Some(top) = self.bar.react(&event, &view) {
            self.top = top as usize;
            return;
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
            Event::Key(key, ch) => {
                let select = ch == char::from(ARROW_SHIFT);
                match key {
                    KeyCode::Left => document.step(false, select),
                    KeyCode::Right => document.step(true, select),
                    KeyCode::Up => document.step_line(width, -1, select),
                    KeyCode::Down => document.step_line(width, 1, select),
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

    fn view(&self, canvas: &Canvas) -> View {
        let (w, h) = (canvas.width(), canvas.height() - HEADER);
        let lines = self.document.lines(w - 2 * MARGIN).count() as i32;
        let area = Rect::new(w - scroll::WIDTH, HEADER + 2, scroll::WIDTH, h - 4);
        let visible = (h - MARGIN) / LINE_HEIGHT;
        View {
            area,
            total: lines,
            visible,
            first: self.top as i32,
        }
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
        let button = Self::symbols_button(w);
        canvas.rounded(
            button,
            6,
            if self.picker.is_some() {
                ACCENT
            } else {
                PANEL_ALT
            },
            255,
        );
        if self.picker.is_none() {
            canvas.outline(button, 6, BORDER);
        }
        canvas.text_centered(
            &font::TEXT,
            button,
            tr("Symbols", "Symbole"),
            if self.picker.is_some() { BG } else { TEXT },
        );
        let x = button.x - 10 - font::TEXT.width(&self.status);
        canvas.text(&font::TEXT, x, 10, &self.status, ACCENT);

        canvas.set_clip(Rect::new(0, HEADER, w, h - HEADER));
        let width = w - 2 * MARGIN;
        let y = |row: usize| HEADER + 8 + (row - self.top) as i32 * LINE_HEIGHT;
        let selection = self.document.selection();
        let letters = self.document.font();
        let visible = (h / LINE_HEIGHT) as usize;
        let lines = self.document.lines(width).enumerate();
        for (row, line) in lines.skip(self.top).take(visible) {
            let text = self.document.text();
            let start = selection.start.clamp(line.start, line.end);
            let end = selection.end.clamp(line.start, line.end);
            if start < end {
                let x = MARGIN + letters.width(&text[line.start..start]);
                // A selected line break is as wide as a space.
                let w = letters.width(text[start..end].trim_end_matches('\n'));
                canvas.fill(Rect::new(x, y(row), w.max(4), LINE_HEIGHT), ACCENT_DIM);
            }
            let text = &text[line];
            canvas.text(
                letters,
                MARGIN,
                y(row) + 4,
                text.trim_end_matches('\n'),
                TEXT,
            );
        }
        self.view(canvas).draw(canvas, self.bar.held());
        let (row, x) = self.document.position(width);
        if row >= self.top {
            canvas.fill(Rect::new(MARGIN + x, y(row) + 1, 2, 16), ACCENT);
        }
        if let Some(sel) = self.picker {
            let panel = Self::picker_rect(w, h);
            let grid_x = Self::picker_grid_x(panel);
            canvas.rounded(panel, 10, PANEL, 255);
            canvas.outline(panel, 10, BORDER);
            for (i, &(_, ch)) in SPECIAL_KEY_CHARS.iter().enumerate() {
                let col = (i % PICKER_COLS) as i32;
                let row = (i / PICKER_COLS) as i32;
                let cell = Rect::new(
                    grid_x + col * PICKER_CELL,
                    panel.y + PICKER_PAD + row * PICKER_CELL,
                    PICKER_CELL - 2,
                    PICKER_CELL - 2,
                );
                let active = i == sel;
                if active {
                    canvas.rounded(cell, 6, ACCENT, 255);
                } else {
                    canvas.rounded(cell, 6, PANEL_ALT, 255);
                }
                let mut buf = [0u8; 4];
                let glyph = ch.encode_utf8(&mut buf);
                canvas.text_centered(&font::TEXT, cell, glyph, if active { BG } else { TEXT });
            }
            canvas.text(
                &font::TEXT,
                panel.x + PICKER_PAD,
                panel.y + panel.h - 20,
                Self::picker_hint(),
                MUTED,
            );
        }
    }
}
