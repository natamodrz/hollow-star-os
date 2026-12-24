//! Messages of Wayland: the number of an object, the length with the number of the request or
//! event, then the arguments in words of 4 bytes.

use alloc::vec::Vec;

pub const HEAD: usize = 8;

/// The arguments of a request. Reading past the end gives nothing, and the request is refused.
pub struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data }
    }

    pub fn uint(&mut self) -> Option<u32> {
        let (word, rest) = self.data.split_first_chunk::<4>()?;
        self.data = rest;
        Some(u32::from_ne_bytes(*word))
    }

    pub fn int(&mut self) -> Option<i32> {
        self.uint().map(|value| value as i32)
    }

    /// Text without the zero at its end.
    pub fn text(&mut self) -> Option<&'a str> {
        let len = self.uint()? as usize;
        let padded = len.checked_next_multiple_of(4)?;
        let bytes = self.data.get(..len)?;
        self.data = self.data.get(padded..)?;
        let bytes = bytes.split(|b| *b == 0).next().unwrap_or(&[]);
        Some(core::str::from_utf8(bytes).unwrap_or(""))
    }
}

/// Appends one event to `out`.
pub struct Event<'a> {
    out: &'a mut Vec<u8>,
    start: usize,
}

impl<'a> Event<'a> {
    pub fn new(out: &'a mut Vec<u8>, object: u32, code: u16) -> Self {
        let start = out.len();
        out.extend_from_slice(&object.to_ne_bytes());
        out.extend_from_slice(&u32::from(code).to_ne_bytes());
        Self { out, start }
    }

    pub fn uint(self, value: u32) -> Self {
        self.out.extend_from_slice(&value.to_ne_bytes());
        self
    }

    pub fn int(self, value: i32) -> Self {
        self.uint(value as u32)
    }

    /// Whole pixels as a number with 8 bits after the point.
    pub fn fixed(self, value: i32) -> Self {
        self.int(value.saturating_mul(256))
    }

    pub fn text(self, text: &str) -> Self {
        let this = self.uint(text.len() as u32 + 1);
        this.out.extend_from_slice(text.as_bytes());
        this.out.push(0);
        this.pad()
    }

    pub fn words(self, words: &[u32]) -> Self {
        let this = self.uint(size_of_val(words) as u32);
        words.iter().fold(this, |this, word| this.uint(*word))
    }

    fn pad(self) -> Self {
        while !(self.out.len() - self.start).is_multiple_of(4) {
            self.out.push(0);
        }
        self
    }
}

impl Drop for Event<'_> {
    /// Now the length is known.
    fn drop(&mut self) {
        let len = (self.out.len() - self.start) as u32;
        let place = &mut self.out[self.start + 4..self.start + HEAD];
        let code = u32::from_ne_bytes([place[0], place[1], place[2], place[3]]);
        place.copy_from_slice(&(len << 16 | code).to_ne_bytes());
    }
}
