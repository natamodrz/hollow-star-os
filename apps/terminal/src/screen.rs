//! Lines of text, with the older ones above. Programs move the cursor and erase with a few
//! VT100 escape sequences, which `TERMCAP` in `main.rs` lists.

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
    /// How many lines the cursor is above the current one.
    up: usize,
    escape: Escape,
}

/// Part of an escape sequence read so far.
#[derive(Clone, Copy, Default)]
enum Escape {
    #[default]
    None,
    /// After `ESC`.
    Started,
    /// After `ESC [`: numbers separated by `;`.
    Control { numbers: [u16; 4], count: usize },
}

impl Escape {
    /// Number `i` of a control sequence, or `default` if it was left out or is 0.
    fn number(numbers: &[u16; 4], count: usize, i: usize, default: usize) -> usize {
        match numbers[i] {
            n if i >= count || n == 0 => default,
            n => usize::from(n),
        }
    }
}

impl Screen {
    /// Allocates an empty screen, which is too large for the stack.
    pub fn new() -> Result<&'static mut Self> {
        let memory = vm_allocate(size_of::<Self>().div_ceil(PAGE_SIZE))?;
        // SAFETY: nobody else uses the new pages, and all fields may be zero.
        Ok(unsafe { &mut *memory.cast::<Self>() })
    }

    /// Columns and rows that can be seen.
    pub fn size(&self) -> [usize; 2] {
        self.size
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
        match (self.escape, character) {
            (Escape::Started, '[') => {
                self.escape = Escape::Control {
                    numbers: [0; 4],
                    count: 0,
                };
            }
            // Other sequences of two characters are not needed.
            (Escape::Started, _) => self.escape = Escape::None,
            (Escape::Control { mut numbers, count }, '0'..='9') => {
                let i = count.min(numbers.len() - 1);
                let digit = character as u16 - u16::from(b'0');
                numbers[i] = numbers[i].saturating_mul(10).saturating_add(digit);
                self.escape = Escape::Control {
                    numbers,
                    count: count.max(1),
                };
            }
            (Escape::Control { numbers, count }, ';') => {
                self.escape = Escape::Control {
                    numbers,
                    count: (count.max(1) + 1).min(numbers.len()),
                };
            }
            // Private sequences such as `ESC [ ? 2004 h`.
            (Escape::Control { .. }, '?' | '>' | '=') => {}
            (Escape::Control { numbers, count }, _) => {
                self.escape = Escape::None;
                self.control(character, &numbers, count);
            }
            (Escape::None, '\x1b') => self.escape = Escape::Started,
            (Escape::None, '\r') => self.column = 0,
            (Escape::None, '\n') => self.next_line(),
            (Escape::None, '\x08') => self.column = self.column.saturating_sub(1),
            (Escape::None, '\t') => self.column = ((self.column / 8 + 1) * 8).min(self.size[0] - 1),
            (Escape::None, character) if character.is_control() => {}
            (Escape::None, character) => {
                if self.column >= self.size[0] {
                    self.next_line();
                }
                let column = self.column;
                self.cursor_line()[column] = character;
                self.column += 1;
            }
        }
    }

    /// The line `above` lines above the current one.
    fn line(&mut self, above: usize) -> &mut [char; COLUMNS] {
        &mut self.lines[(self.current + LINES - above) % LINES]
    }

    fn cursor_line(&mut self) -> &mut [char; COLUMNS] {
        self.line(self.up)
    }

    /// The end of a control sequence `ESC [ numbers character`.
    fn control(&mut self, character: char, numbers: &[u16; 4], count: usize) {
        let number = |i, default| Escape::number(numbers, count, i, default);
        let last_column = self.size[0] - 1;
        match character {
            'A' => self.up = (self.up + number(0, 1)).min(self.finished),
            'B' => self.up = self.up.saturating_sub(number(0, 1)),
            'C' => self.column = (self.column + number(0, 1)).min(last_column),
            'D' => self.column = self.column.min(last_column).saturating_sub(number(0, 1)),
            'G' => self.column = (number(0, 1) - 1).min(last_column),
            'H' | 'f' => {
                // Rows count from the top of the visible part. A row below the last line
                // there is so far gets new lines first.
                let row = (number(0, 1) - 1).min(self.size[1] - 1);
                while row > self.finished.min(self.size[1] - 1) {
                    self.up = 0;
                    self.next_line();
                }
                self.up = self.finished.min(self.size[1] - 1) - row;
                self.column = (number(1, 1) - 1).min(last_column);
            }
            'K' => {
                let column = self.column.min(COLUMNS);
                let line = self.cursor_line();
                match number(0, 0) {
                    0 => line[column..].fill('\0'),
                    1 => line[..(column + 1).min(COLUMNS)].fill(' '),
                    _ => line.fill('\0'),
                }
            }
            'J' => {
                let rows = match number(0, 0) {
                    0 => {
                        let column = self.column.min(COLUMNS);
                        self.cursor_line()[column..].fill('\0');
                        0..self.up
                    }
                    _ => 0..self.size[1].min(self.finished + 1),
                };
                for above in rows {
                    self.line(above).fill('\0');
                }
            }
            'P' => {
                let (column, count) = (self.column.min(COLUMNS), number(0, 1));
                let line = self.cursor_line();
                let end = (column + count).min(COLUMNS);
                line.copy_within(end.., column);
                line[COLUMNS - (end - column)..].fill('\0');
            }
            // Colors and modes (`m`, `h`, `l`) are not shown yet.
            _ => {}
        }
    }

    fn next_line(&mut self) {
        self.column = 0;
        if self.up > 0 {
            self.up -= 1;
            return;
        }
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
            if above == self.up && self.column < self.size[0] {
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
