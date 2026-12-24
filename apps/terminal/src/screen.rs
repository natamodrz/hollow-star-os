//! Text of the window, with the older lines above. Programs move the cursor, erase and choose
//! colors with the escape sequences of xterm that programs from Linux use.

use core::ops::Range;
use libdelta::{Result, vm_allocate};
use libdelta_ui::scroll::{self, View};
use libdelta_ui::{ACCENT, Canvas, Rect, TEXT, font};

use crate::style::{self, Cell, Style};

/// Longest possible line.
const COLUMNS: usize = 200;
pub const CHARACTER_WIDTH: usize = 8;
pub const LINE_HEIGHT: usize = 17;
/// Between the top of a line and its capital letters.
const ABOVE: i32 = 3;
const BACKGROUND: u32 = 0x0010_1724;
const SELECTION: u32 = 0x0033_4468;
/// Lines that are kept.
const LINES: usize = 1000;
/// Most lines that can be seen.
const ROWS: usize = 120;
const PAGE_SIZE: usize = 4096;

type Line = [Cell; COLUMNS];

/// Where a program writes.
#[derive(Clone, Copy, Default)]
struct Cursor {
    row: usize,
    /// One past the last column after a character there: the next one starts a new line.
    column: usize,
    style: Style,
    /// Characters stand for lines and corners (`ESC ( 0`).
    drawing: bool,
}

pub struct Screen {
    lines: [Line; LINES],
    /// The screen of programs that fill it, such as editors. What was there before comes back.
    other: [Line; ROWS],
    /// Whether [`Self::other`] is used.
    full: bool,
    /// Number of lines above the first one of the screen since the start.
    top: usize,
    /// The first line that can still be looked at.
    oldest: usize,
    cursor: Cursor,
    /// Cursor of the usual screen while the other one is used.
    usual: Cursor,
    /// Cursor kept by `ESC 7`.
    kept: Cursor,
    /// How many columns and rows can be seen.
    size: [usize; 2],
    /// First row that scrolls, and the one after the last.
    region: [usize; 2],
    /// How many lines the view is above the end.
    scrolled: usize,
    /// Start of a character that takes several bytes.
    partial: [u8; 4],
    partial_len: usize,
    /// Where selecting started and where it is now, see [`Screen::position`].
    selection: [u64; 2],
    escape: Escape,
    hidden_cursor: bool,
    /// New characters move the rest of the line.
    inserts: bool,
    /// The program wants `ESC O A` for arrow keys instead of `ESC [ A`.
    pub application_keys: bool,
    /// The program wants to know what was pasted.
    pub marks_paste: bool,
    /// What the program wants to know about the mouse.
    pub mouse: Mouse,
    /// Answers for the program, as if they were typed.
    answer: libdelta_ui::Text<32>,
}

/// Which moves of the mouse a program wants to know.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd)]
pub enum Follow {
    #[default]
    Nothing,
    Buttons,
    /// Also moves with a button held.
    Drags,
    Moves,
}

#[derive(Clone, Copy, Default)]
pub struct Mouse {
    pub follow: Follow,
    /// The program reads positions as decimal numbers (`ESC [ <`), not as single bytes.
    pub decimal: bool,
}

/// Most numbers in a control sequence.
const NUMBERS: usize = 16;

/// Part of an escape sequence read so far.
#[derive(Clone, Copy, Default)]
enum Escape {
    #[default]
    None,
    /// After `ESC`.
    Started,
    /// After `ESC (`: which characters follow. After other signs the next one is left out.
    Characters { first: bool },
    /// After `ESC ]` and similar: text for the terminal, until `BEL` or `ESC \`.
    Text { ending: bool },
    /// After `ESC [`: numbers separated by `;`, and `?` or another sign before them.
    Control {
        numbers: [u16; NUMBERS],
        count: usize,
        sign: char,
    },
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

    /// What the program asked for, to be typed.
    pub fn take_answer(&mut self) -> libdelta_ui::Text<32> {
        core::mem::take(&mut self.answer)
    }

    /// Uses a picture of this size, without its margin.
    pub fn resize(&mut self, width: i32, height: i32) {
        let columns = (width.max(0) as usize / CHARACTER_WIDTH).clamp(10, COLUMNS);
        let rows = (height.max(0) as usize / LINE_HEIGHT).clamp(1, ROWS);
        let old = self.size[1];
        self.size = [columns, rows];
        self.region = [0, rows];
        self.scrolled = 0;
        self.selection = [0; 2];
        let can_come_back = (self.top - self.oldest).min(LINES - ROWS);
        let cursor = match self.full {
            true => &mut self.usual,
            false => &mut self.cursor,
        };
        if rows > old {
            // Older lines come back, and the rest is empty.
            let back = (rows - old).min(can_come_back);
            self.top -= back;
            cursor.row += back;
            for row in old + back..rows {
                self.lines[(self.top + row) % LINES].fill(Cell::default());
            }
        } else if cursor.row >= rows {
            let away = cursor.row + 1 - rows;
            self.top += away;
            cursor.row -= away;
        }
        self.cursor.row = self.cursor.row.min(rows - 1);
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
            (Escape::Text { ending: true }, '\\') | (Escape::Text { .. }, '\x07') => {
                self.escape = Escape::None;
            }
            (Escape::Text { .. }, _) => {
                self.escape = Escape::Text {
                    ending: character == '\x1b',
                };
            }
            (_, '\x1b') => self.escape = Escape::Started,
            (Escape::Started, _) => self.after_escape(character),
            (Escape::Characters { first }, _) => {
                self.escape = Escape::None;
                if first {
                    self.cursor.drawing = character == '0';
                }
            }
            (
                Escape::Control {
                    numbers,
                    count,
                    sign,
                },
                _,
            ) => self.in_control(character, numbers, count, sign),
            (Escape::None, '\r') => self.cursor.column = 0,
            (Escape::None, '\n' | '\x0b' | '\x0c') => {
                self.cursor.column = 0;
                self.down();
            }
            (Escape::None, '\x08') => {
                self.cursor.column = self.column().saturating_sub(1);
            }
            (Escape::None, '\t') => {
                self.cursor.column = ((self.cursor.column / 8 + 1) * 8).min(self.size[0] - 1);
            }
            (Escape::None, character) if character.is_control() => {}
            (Escape::None, character) => self.show(character),
        }
    }

    /// Writes a visible character at the cursor.
    fn show(&mut self, character: char) {
        if self.cursor.column >= self.size[0] {
            self.cursor.column = 0;
            self.down();
        }
        let character = match self.cursor.drawing {
            true => style::line_character(character),
            false => character,
        };
        let Cursor {
            row, column, style, ..
        } = self.cursor;
        let inserts = self.inserts;
        let line = self.line(row);
        if inserts {
            line.copy_within(column..COLUMNS - 1, column + 1);
        }
        line[column] = Cell::new(character, style);
        self.cursor.column += 1;
    }

    fn after_escape(&mut self, character: char) {
        self.escape = Escape::None;
        match character {
            '[' => {
                self.escape = Escape::Control {
                    numbers: [0; NUMBERS],
                    count: 0,
                    sign: '\0',
                };
            }
            ']' | 'P' | '^' | '_' | 'X' => self.escape = Escape::Text { ending: false },
            '(' => self.escape = Escape::Characters { first: true },
            ')' | '*' | '+' | '#' | '%' | ' ' => self.escape = Escape::Characters { first: false },
            '7' => self.kept = self.cursor,
            '8' => self.go_back(),
            'D' => self.down(),
            'E' => {
                self.cursor.column = 0;
                self.down();
            }
            'M' => {
                if self.cursor.row == self.region[0] {
                    self.move_down(self.region[0], 1);
                } else {
                    self.cursor.row = self.cursor.row.saturating_sub(1);
                }
            }
            'c' => self.start_again(),
            _ => {}
        }
    }

    /// The cursor goes where `ESC 7` kept it.
    fn go_back(&mut self) {
        self.cursor = self.kept;
        self.cursor.row = self.cursor.row.min(self.size[1] - 1);
        self.cursor.column = self.cursor.column.min(self.size[0]);
    }

    /// `ESC c`, which `reset` sends.
    fn start_again(&mut self) {
        self.use_other(false);
        self.cursor = Cursor::default();
        self.kept = self.cursor;
        self.region = [0, self.size[1]];
        self.hidden_cursor = false;
        self.inserts = false;
        self.application_keys = false;
        self.marks_paste = false;
        self.erase_rows(0..self.size[1]);
    }

    fn in_control(
        &mut self,
        character: char,
        mut numbers: [u16; NUMBERS],
        count: usize,
        sign: char,
    ) {
        let (numbers, count, sign) = match character {
            '0'..='9' => {
                let i = count.saturating_sub(1).min(NUMBERS - 1);
                let digit = character as u16 - u16::from(b'0');
                numbers[i] = numbers[i].saturating_mul(10).saturating_add(digit);
                (numbers, count.max(1), sign)
            }
            ';' | ':' => (numbers, (count.max(1) + 1).min(NUMBERS), sign),
            '?' | '>' | '=' | '<' | '!' | ' ' | '"' | '$' | '\'' => (numbers, count, character),
            _ => {
                self.escape = Escape::None;
                match sign {
                    '\0' => self.control(character, &numbers, count.max(1)),
                    '?' => {
                        for number in &numbers[..count] {
                            self.private_mode(*number, character);
                        }
                    }
                    _ => {}
                }
                return;
            }
        };
        self.escape = Escape::Control {
            numbers,
            count,
            sign,
        };
    }

    /// `ESC [ ? mode h` switches something on, and with `l` off.
    fn private_mode(&mut self, mode: u16, character: char) {
        let on = match character {
            'h' => true,
            'l' => false,
            _ => return,
        };
        match mode {
            1 => self.application_keys = on,
            25 => self.hidden_cursor = !on,
            47 | 1047 | 1049 => self.use_other(on),
            1000 | 1002 | 1003 => {
                self.mouse.follow = match mode {
                    _ if !on => Follow::Nothing,
                    1000 => Follow::Buttons,
                    1002 => Follow::Drags,
                    _ => Follow::Moves,
                };
            }
            1006 => self.mouse.decimal = on,
            2004 => self.marks_paste = on,
            _ => {}
        }
    }

    /// Changes between the usual screen and the one of programs that fill it.
    fn use_other(&mut self, on: bool) {
        if on == self.full {
            return;
        }
        self.full = on;
        self.selection = [0; 2];
        self.scrolled = 0;
        self.region = [0, self.size[1]];
        if on {
            self.usual = self.cursor;
            self.cursor.row = self.cursor.row.min(self.size[1] - 1);
            self.other.as_flattened_mut().fill(Cell::default());
        } else {
            self.cursor = self.usual;
        }
    }

    /// A row of the screen.
    fn line(&mut self, row: usize) -> &mut Line {
        match self.full {
            true => &mut self.other[row],
            false => &mut self.lines[(self.top + row) % LINES],
        }
    }

    /// The line `number`, counted from the start of the usual screen, or from the first row of the
    /// other one.
    fn line_at(&self, number: usize) -> &Line {
        match self.full {
            true => &self.other[number % ROWS],
            false => &self.lines[number % LINES],
        }
    }

    /// Lines above the screen that still exist.
    fn older(&self) -> usize {
        match self.full {
            true => 0,
            false => (self.top - self.oldest).min(LINES - ROWS),
        }
    }

    /// Number of the first row of the screen for [`Self::line_at`].
    fn first(&self) -> usize {
        if self.full { 0 } else { self.top }
    }

    /// Where the cursor is seen.
    fn column(&self) -> usize {
        self.cursor.column.min(self.size[0] - 1)
    }

    fn empty(&self) -> Cell {
        Cell::empty(self.cursor.style)
    }

    fn erase_rows(&mut self, rows: Range<usize>) {
        let empty = self.empty();
        for row in rows {
            self.line(row).fill(empty);
        }
    }

    /// The cursor goes one line down, and at the end of the region the text goes up.
    fn down(&mut self) {
        if self.cursor.row + 1 == self.region[1] {
            self.move_up(self.region[0], 1);
        } else if self.cursor.row + 1 < self.size[1] {
            self.cursor.row += 1;
        }
    }

    /// Lines from row `from` to the end of the region go up by `count`.
    fn move_up(&mut self, from: usize, count: usize) {
        let end = self.region[1];
        let count = count.min(end - from);
        if from == 0 && end == self.size[1] && !self.full {
            // They stay as older lines.
            self.top += count;
        } else {
            self.remove_lines(from, count);
            return;
        }
        self.erase_rows(end - count..end);
    }

    /// Lines from row `from` to the end of the region go down by `count`.
    fn move_down(&mut self, from: usize, count: usize) {
        let end = self.region[1];
        let count = count.min(end - from);
        for row in (from + count..end).rev() {
            let line = *self.line(row - count);
            *self.line(row) = line;
        }
        self.erase_rows(from..from + count);
    }

    /// The end of a control sequence `ESC [ numbers character`.
    fn control(&mut self, character: char, numbers: &[u16; NUMBERS], count: usize) {
        // Number `i`, at least 1.
        let number = |i: usize| usize::from(numbers[i]).max(1);
        let [columns, rows] = self.size;
        let (row, column) = (self.cursor.row, self.column());
        // Moves up and down stay inside the region if they start there.
        let [first, last] = match self.region[0]..self.region[1] {
            region if region.contains(&row) => [region.start, region.end - 1],
            _ => [0, rows - 1],
        };
        let empty = self.empty();
        match character {
            'A' | 'F' => self.cursor.row = row.saturating_sub(number(0)).max(first),
            'B' | 'E' | 'e' => self.cursor.row = (row + number(0)).min(last),
            'C' | 'a' => self.cursor.column = (column + number(0)).min(columns - 1),
            'D' => self.cursor.column = column.saturating_sub(number(0)),
            'G' | '`' => self.cursor.column = (number(0) - 1).min(columns - 1),
            'd' => self.cursor.row = (number(0) - 1).min(rows - 1),
            'H' | 'f' => {
                self.cursor.row = (number(0) - 1).min(rows - 1);
                self.cursor.column = (number(1) - 1).min(columns - 1);
            }
            'K' => {
                let line = self.line(row);
                match numbers[0] {
                    0 => line[column..].fill(empty),
                    1 => line[..=column].fill(empty),
                    _ => line.fill(empty),
                }
            }
            'J' => match numbers[0] {
                0 => {
                    self.line(row)[column..].fill(empty);
                    self.erase_rows(row + 1..rows);
                }
                1 => {
                    self.line(row)[..=column].fill(empty);
                    self.erase_rows(0..row);
                }
                // The older lines too.
                3 if !self.full => {
                    self.oldest = self.top;
                    self.selection = [0; 2];
                }
                _ => self.erase_rows(0..rows),
            },
            'L' if self.in_region() => self.move_down(row, number(0)),
            'M' if self.in_region() => self.remove_lines(row, number(0)),
            'S' => self.move_up(self.region[0], number(0)),
            'T' => self.move_down(self.region[0], number(0)),
            '@' => {
                let end = (column + number(0)).min(COLUMNS);
                let line = self.line(row);
                line.copy_within(column..COLUMNS - (end - column), end);
                line[column..end].fill(empty);
            }
            'P' => {
                let end = (column + number(0)).min(COLUMNS);
                let line = self.line(row);
                line.copy_within(end.., column);
                line[COLUMNS - (end - column)..].fill(empty);
            }
            'X' => self.line(row)[column..(column + number(0)).min(COLUMNS)].fill(empty),
            'r' => {
                let end = match numbers[1] {
                    0 => rows,
                    n => usize::from(n).min(rows),
                };
                let start = number(0) - 1;
                if start + 1 < end {
                    self.region = [start, end];
                    self.cursor.row = 0;
                    self.cursor.column = 0;
                }
            }
            's' => self.kept = self.cursor,
            'u' => self.go_back(),
            'h' | 'l' if numbers[0] == 4 => self.inserts = character == 'h',
            'm' => self.cursor.style.change(&numbers[..count]),
            'n' if numbers[0] == 5 => self.answers(format_args!("\x1b[0n")),
            'n' if numbers[0] == 6 => {
                self.answers(format_args!("\x1b[{};{}R", row + 1, column + 1));
            }
            // A VT100 with more.
            'c' => self.answers(format_args!("\x1b[?1;2c")),
            _ => {}
        }
        if matches!(character, 'E' | 'F' | 'L' | 'M') {
            self.cursor.column = 0;
        }
    }

    fn in_region(&self) -> bool {
        (self.region[0]..self.region[1]).contains(&self.cursor.row)
    }

    /// Like [`Self::move_up`], but the lines never become older ones.
    fn remove_lines(&mut self, from: usize, count: usize) {
        let end = self.region[1];
        let count = count.min(end - from);
        for row in from..end - count {
            let line = *self.line(row + count);
            *self.line(row) = line;
        }
        self.erase_rows(end - count..end);
    }

    fn answers(&mut self, text: core::fmt::Arguments) {
        let _ = core::fmt::Write::write_fmt(&mut self.answer, text);
    }

    /// Positive = towards older lines.
    pub fn scroll(&mut self, lines: i32) {
        let most = self.older() as i32;
        self.scrolled = (self.scrolled as i32 + lines).clamp(0, most) as usize;
    }

    /// Whether a program that fills the screen has it. It gets keys instead of scrolling.
    pub fn is_full(&self) -> bool {
        self.full
    }

    /// Number of a place in the text. Later places have larger numbers.
    const fn position(line: usize, column: usize) -> u64 {
        // The first number means that nothing is selected.
        (line as u64 + 1) * (COLUMNS as u64 + 1) + column as u64
    }

    /// Selects text up to a point of the picture without its margin.
    pub fn select(&mut self, x: i32, y: i32, start: bool) {
        let row = (y.max(0) as usize / LINE_HEIGHT).min(self.size[1] - 1);
        let column = (x.max(0) as usize + CHARACTER_WIDTH / 2) / CHARACTER_WIDTH;
        let line = self.first() + row - self.scrolled;
        let position = Self::position(line, column.min(self.size[0]));
        self.selection[1] = position;
        if start {
            self.selection[0] = position;
        }
    }

    /// Selects everything, also the older lines.
    pub fn select_all(&mut self) {
        let start = self.first() - self.older();
        let end = self.first() + self.size[1] - 1;
        self.selection = [Self::position(start, 0), Self::position(end, self.size[0])];
    }

    fn selected(&self) -> Range<u64> {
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
        let first = self.first();
        'lines: for number in first - self.older()..first + self.size[1] {
            let line = self.line_at(number);
            let used = COLUMNS - line.iter().rev().take_while(|c| c.is_unused()).count();
            for (column, cell) in line[..used].iter().enumerate() {
                if selected.contains(&Self::position(number, column)) && !put(cell.character()) {
                    break 'lines;
                }
            }
            // A full line continues in the next one.
            if used < self.size[0]
                && selected.contains(&Self::position(number, used))
                && selected.end >= Self::position(number + 1, 0)
                && !put('\n')
            {
                break;
            }
        }
        let text = core::str::from_utf8(&buffer[..len]).unwrap_or_default();
        // Empty rows below the text.
        match text.ends_with("\n\n") {
            true => text.trim_end_matches('\n'),
            false => text,
        }
    }

    /// What is visible in a window of this size.
    pub fn view(&self, width: i32, height: i32) -> View {
        let visible = self.size[1] as i32;
        let older = self.older() as i32;
        View {
            area: Rect::new(width - scroll::WIDTH, 2, scroll::WIDTH, height - 4),
            total: older + visible,
            visible,
            first: older - self.scrolled as i32,
        }
    }

    /// Draws the last lines, with `margin` pixels around them.
    pub fn draw(&self, canvas: &mut Canvas, margin: i32) {
        canvas.fill(canvas.clip(), BACKGROUND);
        let selected = self.selected();
        let (w, h) = (CHARACTER_WIDTH as i32, LINE_HEIGHT as i32);
        let place = |column: usize| margin + column as i32 * w;
        for row in 0..self.size[1] {
            let y = margin + row as i32 * h;
            let number = self.first() + row - self.scrolled;
            let line = &self.line_at(number)[..self.size[0]];
            for (column, cell) in line.iter().enumerate() {
                let area = Rect::new(place(column), y, w, h);
                let (color, behind) = cell.colors(TEXT, BACKGROUND);
                if selected.contains(&Self::position(number, column)) {
                    canvas.fill(area, SELECTION);
                } else if behind != BACKGROUND {
                    canvas.fill(area, behind);
                }
                draw_cell(canvas, area, *cell, color);
            }
            if row == self.cursor.row + self.scrolled && !self.hidden_cursor {
                let column = self.column();
                let area = Rect::new(place(column), y, w, h - 1);
                canvas.fill(area, ACCENT);
                draw_cell(canvas, area, line[column], BACKGROUND);
            }
        }
    }
}

fn draw_cell(canvas: &mut Canvas, area: Rect, cell: Cell, color: u32) {
    let character = cell.character();
    if cell.is_underlined() {
        canvas.fill(Rect::new(area.x, area.y + 15, area.w, 1), color);
    }
    if character == ' ' || style::draw_line(canvas, area, character, color) {
        return;
    }
    let mut bytes = [0; 4];
    let text = character.encode_utf8(&mut bytes);
    canvas.text(&font::MONO, area.x, area.y + ABOVE, text, color);
    if cell.is_bold() {
        canvas.text(&font::MONO, area.x + 1, area.y + ABOVE, text, color);
    }
}
