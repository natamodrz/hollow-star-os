//! Lines of text, with the older ones above.

use libdelta::{Result, vm_allocate};
use libdelta_ui::{Canvas, PANEL, TEXT, mono};

pub const COLUMNS: usize = 80;
pub const ROWS: usize = 25;
const LINES: usize = 400;
const PAGE_SIZE: usize = 4096;

pub struct Screen {
    /// Unused places contain `\0`.
    lines: [[char; COLUMNS]; LINES],
    /// The line that is written now. The one after it is the oldest.
    current: usize,
    column: usize,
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
                if self.column == COLUMNS {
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
        let most = self.finished.saturating_sub(ROWS - 1) as i32;
        self.scrolled = (self.scrolled as i32 + lines).clamp(0, most) as usize;
    }

    /// Draws the last lines, with `margin` pixels around them.
    pub fn draw(&self, canvas: &mut Canvas, margin: i32) {
        canvas.fill(canvas.clip(), PANEL);
        let rows = (canvas.height() - 2 * margin) as usize / mono::HEIGHT;
        for row in 0..rows.min(self.finished + 1) {
            let y = margin + (row * mono::HEIGHT) as i32;
            let above = self.finished.min(rows - 1) - row + self.scrolled;
            let line = &self.lines[(self.current + LINES - above) % LINES];
            let place = |column: usize| margin + (column * mono::WIDTH) as i32;
            for (column, character) in line.iter().enumerate() {
                if !matches!(character, '\0' | ' ') {
                    canvas.mono(place(column), y, *character, TEXT, PANEL);
                }
            }
            if above == 0 && self.column < COLUMNS {
                let under = if line[self.column] == '\0' {
                    ' '
                } else {
                    line[self.column]
                };
                canvas.mono(place(self.column), y, under, PANEL, TEXT);
            }
        }
    }
}
