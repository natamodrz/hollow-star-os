//! Text of a limited length that is refused, not cut, when it is too long: a cut path would name
//! another file.

use core::fmt;
use core::ops::Deref;

use delta_abi::errno;

use crate::Result;

#[derive(Clone, Copy)]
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

impl<const N: usize> Text<N> {
    pub fn new(text: &str) -> Result<Self> {
        let mut new = Self::default();
        new.add(text)?;
        Ok(new)
    }

    pub fn add(&mut self, text: &str) -> Result<()> {
        let end = self.len + text.len();
        let place = self.bytes.get_mut(self.len..end).ok_or(errno::EINVAL)?;
        place.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }

    pub fn push(&mut self, character: char) -> Result<()> {
        self.add(character.encode_utf8(&mut [0; 4]))
    }

    /// Makes the memory of a password empty.
    pub fn wipe(&mut self) {
        self.bytes.fill(0);
        self.len = 0;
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
        self.add(text).map_err(|_| fmt::Error)
    }
}

/// Folder and name joined with a slash, if there is a folder.
pub fn join<const N: usize>(folder: &str, name: &str) -> Result<Text<N>> {
    let mut path = Text::new(folder)?;
    if !folder.is_empty() && !folder.ends_with('/') && !name.is_empty() {
        path.add("/")?;
    }
    path.add(name)?;
    Ok(path)
}

/// The folder of a path, and its last name.
pub fn split(path: &str) -> (&str, &str) {
    path.rsplit_once('/').unwrap_or(("", path))
}
