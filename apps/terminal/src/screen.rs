//! Lines of text, with the older ones above.

use libdelta::{Result, vm_allocate};
use libdelta_ui::{ACCENT, Canvas, Rect, TEXT, font};

/// Longest possible line.
const COLUMNS: usize = 200;
pub const CHARACTER_WIDTH: usize = 8;
pub const LINE_HEIGHT: usize = 17;
/// Between the top of a line and its capital letters.
const ABOVE: i32 = 3;
const BACKGROUND: u32 = 0x0010_1724;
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
    }

    /// Positive = towards older lines.
    pub fn scroll(&mut self, lines: i32) {
        let most = self.finished.saturating_sub(self.size[1] - 1) as i32;
        self.scrolled = (self.scrolled as i32 + lines).clamp(0, most) as usize;
    }

    /// Draws the last lines, with `margin` pixels around them.
    pub fn draw(&self, canvas: &mut Canvas, margin: i32) {
        canvas.fill(canvas.clip(), BACKGROUND);
        let rows = self.size[1];
        for row in 0..rows.min(self.finished + 1) {
            let y = margin + (row * LINE_HEIGHT) as i32;
            let above = self.finished.min(rows - 1) - row + self.scrolled;
            let line = &self.lines[(self.current + LINES - above) % LINES];
            let place = |column: usize| margin + (column * CHARACTER_WIDTH) as i32;
            for (column, character) in line.iter().enumerate() {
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
