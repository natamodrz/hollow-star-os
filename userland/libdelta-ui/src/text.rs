//! Short text without a heap.

use core::fmt;
use core::ops::Deref;

/// Holds up to `N` bytes. Longer text is cut off.
#[derive(Debug, Clone, Copy)]
pub struct Text<const N: usize> {
    bytes: [u8; N],
    len: usize,
}

impl<const N: usize> Default for Text<N> {
    fn default() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }
}

impl<const N: usize> PartialEq for Text<N> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<const N: usize> Eq for Text<N> {}

impl<const N: usize> From<&str> for Text<N> {
    fn from(text: &str) -> Self {
        let mut new = Self::default();
        new.push_str(text);
        new
    }
}

impl<const N: usize> Text<N> {
    pub fn push_str(&mut self, text: &str) {
        for character in text.chars() {
            if !self.push(character) {
                break;
            }
        }
    }

    /// Returns whether there was room.
    pub fn push(&mut self, character: char) -> bool {
        let end = self.len + character.len_utf8();
        let place = self.bytes.get_mut(self.len..end);
        let fits = place.map(|place| character.encode_utf8(place)).is_some();
        if fits {
            self.len = end;
        }
        fits
    }

    pub fn pop(&mut self) {
        self.len -= self.chars().next_back().map_or(0, char::len_utf8);
    }
}

impl<const N: usize> Deref for Text<N> {
    type Target = str;

    fn deref(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl<const N: usize> fmt::Write for Text<N> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.push_str(text);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_text_between_characters() {
        let mut text = Text::<6>::from("Zażółć");
        assert_eq!(&*text, "Zażó");
        assert!(!text.push('x'));
        text.pop();
        assert_eq!(&*text, "Zaż");
    }
}
