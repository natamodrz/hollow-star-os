//! Text with a cursor, shown in lines of limited width.

use core::ops::Range;

use libdelta::{Result, vm_allocate};
use libdelta_ui::font::{self, Font};

pub const LINE_HEIGHT: i32 = 19;
const CAPACITY: usize = 128 * 1024;
const PAGE_SIZE: usize = 4096;

pub struct Document {
    bytes: [u8; CAPACITY],
    len: usize,
    cursor: usize,
    /// Other end of the selected text. The same as `cursor` if none is selected.
    anchor: usize,
    /// All letters have the same width.
    pub mono: bool,
}

impl Document {
    /// Allocates an empty document, which is too large for the stack.
    pub fn new() -> Result<&'static mut Self> {
        let memory = vm_allocate(size_of::<Self>().div_ceil(PAGE_SIZE))?;
        // SAFETY: nobody else uses the new pages, and all fields may be zero.
        Ok(unsafe { &mut *memory.cast::<Self>() })
    }

    /// Returns whether `data` is text that fits.
    pub fn load(&mut self, data: &[u8]) -> bool {
        if data.len() > CAPACITY || core::str::from_utf8(data).is_err() {
            return false;
        }
        self.bytes[..data.len()].copy_from_slice(data);
        self.len = data.len();
        self.cursor = 0;
        self.anchor = 0;
        true
    }

    pub fn font(&self) -> &'static Font {
        if self.mono { &font::MONO } else { &font::TEXT }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    pub fn text(&self) -> &str {
        core::str::from_utf8(self.bytes()).unwrap_or("")
    }

    /// Selected part of the text.
    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    pub fn select_all(&mut self) {
        (self.anchor, self.cursor) = (0, self.len);
    }

    /// Replaces the selected text. Returns whether there was room.
    pub fn insert(&mut self, text: &str) -> bool {
        let Range { start, end } = self.selection();
        let new_end = start + text.len();
        if text.contains('\0') || self.len - (end - start) + text.len() > CAPACITY {
            return false;
        }
        self.bytes.copy_within(end..self.len, new_end);
        self.bytes[start..new_end].copy_from_slice(text.as_bytes());
        self.len = self.len + new_end - end;
        (self.anchor, self.cursor) = (new_end, new_end);
        true
    }

    /// Removes the selected text, or the character before the cursor. Returns whether there was
    /// something to remove.
    pub fn erase(&mut self) -> bool {
        if self.selection().is_empty() {
            self.move_cursor(false);
        }
        !self.selection().is_empty() && self.insert("")
    }

    /// Moves the cursor by one character, and may select it.
    pub fn step(&mut self, forward: bool, select: bool) {
        self.move_cursor(forward);
        if !select {
            self.select_nothing();
        }
    }

    pub fn select_nothing(&mut self) {
        self.anchor = self.cursor;
    }

    fn move_cursor(&mut self, forward: bool) {
        let (before, after) = self.text().split_at(self.cursor);
        if forward {
            self.cursor += after.chars().next().map_or(0, char::len_utf8);
        } else {
            self.cursor -= before.chars().next_back().map_or(0, char::len_utf8);
        }
    }

    /// Moves the cursor up or down.
    pub fn step_line(&mut self, width: i32, rows: isize, select: bool) {
        let (row, x) = self.position(width);
        if let Some(row) = row.checked_add_signed(rows) {
            self.place(width, row, x);
        }
        if !select {
            self.select_nothing();
        }
    }

    /// Moves the cursor to the character closest to a point, and selects the text in between.
    pub fn place(&mut self, width: i32, row: usize, x: i32) {
        let Some(line) = self.lines(width).nth(row) else {
            self.cursor = self.len;
            return;
        };
        let mut cursor = line.start;
        let mut left = 0;
        for character in self.text()[line].chars() {
            let advance = self.font().glyph(character).map_or(0, |g| g.advance);
            if character == '\n' || left + advance / 2 >= x {
                break;
            }
            left += advance;
            cursor += character.len_utf8();
        }
        self.cursor = cursor;
    }

    /// Line of the cursor, and its distance from the left edge.
    pub fn position(&self, width: i32) -> (usize, i32) {
        let lines = self.lines(width).enumerate();
        let line = lines
            .take_while(|(_, line)| line.start <= self.cursor)
            .last();
        let (row, line) = line.unwrap_or((0, 0..0));
        let before = &self.text()[line.start..self.cursor];
        (row, self.font().width(before))
    }

    /// Lines break after spaces, or inside words that are too long.
    pub fn lines(&self, width: i32) -> impl Iterator<Item = Range<usize>> {
        let (text, font) = (self.text(), self.font());
        let mut next = Some(0);
        core::iter::from_fn(move || {
            let start = next?;
            let (mut x, mut space) = (0, None);
            for (i, character) in text[start..].char_indices() {
                let end = start + i + character.len_utf8();
                if character == '\n' {
                    next = Some(end);
                    return Some(start..end);
                }
                x += font.glyph(character).map_or(0, |g| g.advance);
                if character == ' ' {
                    space = Some(end);
                } else if x > width && i > 0 {
                    let end = space.unwrap_or(start + i);
                    next = Some(end);
                    return Some(start..end);
                }
            }
            next = None;
            Some(start..text.len())
        })
    }
}
