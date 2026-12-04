//! Lines of text, with the older ones above.

use core::ops::Range;
use libdelta::{Result, vm_allocate};
use libdelta_ui::scroll::{self, View};
use libdelta_ui::{ACCENT, Canvas, Rect, TEXT, font};

/// Longest possible line.
const COLUMNS: usize = 200;
pub const CHARACTER_WIDTH: usize = 8;
pub const LINE_HEIGHT: usize = 17;
/// Between the top of a line and its capital letters.
const ABOVE: i32 = 3;
const BACKGROUND: u32 = 0x0010_1724;
const SELECTION: u32 = 0x0033_4468;
const LINES: usize = 400;
const PAGE_SIZE: usize = 4096;

pub struct Screen {
    /// Unused places contain `\0`.
    lines: [[char; COLUMNS]; LINES],
    /// The line that is written now. The one after it is the oldest.
    current: usize,
    column: usize,
    /// How many columns and rows can be seen.
    size: [usize; 2],
    /// Number of finished lines that still exist.
    finished: usize,
    /// How many lines the view is above the end.
    scrolled: usize,
    /// Start of a character that takes several bytes.
    partial: [u8; 4],
    partial_len: usize,
    /// Where selecting started and where it is now, see [`Screen::position`].
    selection: [usize; 2],
}

impl Screen {
    /// Allocates an empty screen, which is too large for the stack.
    pub fn new() -> Result<&'static mut Self> {
        let memory = vm_allocate(size_of::<Self>().div_ceil(PAGE_SIZE))?;
        // SAFETY: nobody else uses the new pages, and all fields may be zero.
        Ok(unsafe { &mut *memory.cast::<Self>() })
    }

    /// Uses a picture of this size, without its margin.
    pub fn resize(&mut self, width: i32, height: i32) {
        let columns = (width.max(0) as usize / CHARACTER_WIDTH).clamp(10, COLUMNS);
        let rows = (height.max(0) as usize / LINE_HEIGHT).clamp(1, LINES);
        self.size = [columns, rows];
        self.scrolled = 0;
        self.selection = [0; 2];
    }

    pub fn write(&mut self, bytes: &[u8]) {
        self.scrolled = 0;
        for &byte in bytes {
            self.partial[self.partial_len] = byte;
            self.partial_len += 1;
            match core::str::from_utf8(&self.partial[..self.partial_len]) {
                Ok(text) => {
                    let character = text.chars().next();
                    self.partial_len = 0;
                    self.put(character.unwrap_or('?'));
                }
                Err(error) if error.error_len().is_some() || self.partial_len == 4 => {
                    self.partial_len = 0;
                    self.put('?');
                }
                Err(_) => {}
            }
        }
    }

    fn put(&mut self, character: char) {
        match character {
            '\r' => self.column = 0,
            '\n' => self.next_line(),
            '\x08' => self.column = self.column.saturating_sub(1),
            character if character.is_control() => {}
            character => {
                if self.column >= self.size[0] {
                    self.next_line();
                }
                self.lines[self.current][self.column] = character;
                self.column += 1;
            }
        }
    }

    fn next_line(&mut self) {
        self.column = 0;
        self.current = (self.current + 1) % LINES;
        self.finished = (self.finished + 1).min(LINES - 1);
        self.lines[self.current].fill('\0');
        // The selected text moves up.
        let line = Self::position(0, 0) - Self::position(1, 0);
        self.selection = self.selection.map(|place| place.saturating_sub(line));
    }

    /// Positive = towards older lines.
    pub fn scroll(&mut self, lines: i32) {
        let most = self.finished.saturating_sub(self.size[1] - 1) as i32;
        self.scrolled = (self.scrolled as i32 + lines).clamp(0, most) as usize;
    }

    /// Number of a place in the text. Later places have larger numbers.
    const fn position(above: usize, column: usize) -> usize {
        (LINES - above) * (COLUMNS + 1) + column
    }

    /// Selects text up to a point of the picture without its margin.
    pub fn select(&mut self, x: i32, y: i32, start: bool) {
        let last_row = self.finished.min(self.size[1] - 1);
        let row = (y.max(0) as usize / LINE_HEIGHT).min(last_row);
        let column = (x.max(0) as usize + CHARACTER_WIDTH / 2) / CHARACTER_WIDTH;
        let above = last_row - row + self.scrolled;
        let position = Self::position(above, column.min(self.size[0]));
        self.selection[1] = position;
        if start {
            self.selection[0] = position;
        }
    }

    fn selected(&self) -> Range<usize> {
        let [a, b] = self.selection;
        a.min(b)..a.max(b)
    }

    /// Copies the selected text to `buffer`, as much as fits.
    pub fn selected_text<'a>(&self, buffer: &'a mut [u8]) -> &'a str {
        let selected = self.selected();
        let mut len = 0;
        let mut put = |character: char| {
            let mut bytes = [0; 4];
            let bytes = character.encode_utf8(&mut bytes).as_bytes();
            let space = buffer.get_mut(len..len + bytes.len());
            space.is_some_and(|space| {
                space.copy_from_slice(bytes);
                len += bytes.len();
                true
            })
        };
        'lines: for above in (0..=self.finished).rev() {
            let line = &self.lines[(self.current + LINES - above) % LINES];
            let used = line.iter().take_while(|&&c| c != '\0').count();
            for (column, &character) in line[..used].iter().enumerate() {
                if selected.contains(&Self::position(above, column)) && !put(character) {
                    break 'lines;
                }
            }
            // A full line continues in the next one.
            let end = Self::position(above, used);
            if used < self.size[0]
                && selected.contains(&end)
                && selected.end >= Self::position(above, COLUMNS + 1)
                && !put('\n')
            {
                break;
            }
        }
        core::str::from_utf8(&buffer[..len]).unwrap_or_default()
    }

    /// What is visible in a window of this size.
    pub fn view(&self, width: i32, height: i32) -> View {
        let visible = self.size[1] as i32;
        let total = self.finished as i32 + 1;
        View {
            area: Rect::new(width - scroll::WIDTH, 2, scroll::WIDTH, height - 4),
            total,
            visible,
            first: (total - visible).max(0) - self.scrolled as i32,
        }
    }

    /// Draws the last lines, with `margin` pixels around them.
    pub fn draw(&self, canvas: &mut Canvas, margin: i32) {
        canvas.fill(canvas.clip(), BACKGROUND);
        let rows = self.size[1];
        let selected = self.selected();
        for row in 0..rows.min(self.finished + 1) {
            let y = margin + (row * LINE_HEIGHT) as i32;
            let above = self.finished.min(rows - 1) - row + self.scrolled;
            let line = &self.lines[(self.current + LINES - above) % LINES];
            let place = |column: usize| margin + (column * CHARACTER_WIDTH) as i32;
            for (column, character) in line.iter().enumerate().take(self.size[0]) {
                if selected.contains(&Self::position(above, column)) {
                    let (w, h) = (CHARACTER_WIDTH as i32, LINE_HEIGHT as i32);
                    canvas.fill(Rect::new(place(column), y, w, h), SELECTION);
                }
                if !matches!(character, '\0' | ' ') {
                    put(canvas, place(column), y, *character, TEXT);
                }
            }
            if above == 0 && self.column < self.size[0] {
                let cursor = place(self.column);
                let (w, h) = (CHARACTER_WIDTH as i32, LINE_HEIGHT as i32);
                canvas.fill(Rect::new(cursor, y, w, h - 1), ACCENT);
                let under = line[self.column];
                if under != '\0' {
                    put(canvas, cursor, y, under, BACKGROUND);
                }
            }
        }
    }
}

fn put(canvas: &mut Canvas, x: i32, y: i32, character: char, color: u32) {
    let mut bytes = [0; 4];
    let text = character.encode_utf8(&mut bytes);
    canvas.text(&font::MONO, x, y + ABOVE, text, color);
}
