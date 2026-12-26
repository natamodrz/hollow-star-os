//! tar: POSIX ustar with the extensions of pax and GNU for long names.

use core::ops::DerefMut;

use crate::{Error, Reader, Result, Source};

const BLOCK: usize = 512;
/// Longest name that is understood.
pub const NAME: usize = 512;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    /// A symbolic link.
    Link,
    /// Another name of a file that came before.
    SameFile,
    /// A device or something else that is no file.
    Other,
}

#[derive(Clone, Copy)]
pub struct Name {
    bytes: [u8; NAME],
    len: usize,
}

impl Name {
    const EMPTY: Self = Self {
        bytes: [0; NAME],
        len: 0,
    };

    /// `None` if it is no UTF-8.
    pub fn as_str(&self) -> Option<&str> {
        core::str::from_utf8(&self.bytes[..self.len]).ok()
    }

    /// Up to the first zero.
    fn add(&mut self, bytes: &[u8]) -> Result<()> {
        let bytes = bytes.split(|b| *b == 0).next().unwrap_or(&[]);
        let end = self.len + bytes.len();
        let place = self.bytes.get_mut(self.len..end).ok_or(Error::Unknown)?;
        place.copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }
}

/// One thing in an archive. [`Archive::read`] gives the contents of a file.
pub struct Member {
    pub kind: Kind,
    pub name: Name,
    /// Where a link leads.
    pub target: Name,
    pub size: u64,
}

pub struct Archive<S, M> {
    reader: Reader<S, M>,
    /// Bytes of the present file that are left, and those behind it up to the next block.
    left: u64,
    padding: usize,
}

impl<S: Source, M: DerefMut<Target = [u8]>> Archive<S, M> {
    pub fn new(reader: Reader<S, M>) -> Self {
        Self {
            reader,
            left: 0,
            padding: 0,
        }
    }

    /// See [`Reader::place`].
    pub fn place(&self) -> u64 {
        self.reader.place()
    }

    /// Reads from the present file, 0 at its end.
    pub fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        let len = out
            .len()
            .min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let len = self.reader.read(&mut out[..len])?;
        if len == 0 && self.left > 0 && !out.is_empty() {
            return Err(Error::Damaged);
        }
        self.left -= len as u64;
        Ok(len)
    }

    fn skip(&mut self) -> Result<()> {
        let mut rest = [0; BLOCK];
        while self.read(&mut rest)? > 0 {}
        let padding = core::mem::take(&mut self.padding);
        self.reader.read_all(&mut rest[..padding])
    }

    /// Goes on to the next file. `None` at the end.
    pub fn next_member(&mut self) -> Result<Option<Member>> {
        let mut member = Member {
            kind: Kind::Other,
            name: Name::EMPTY,
            target: Name::EMPTY,
            size: 0,
        };
        let mut size = None;
        loop {
            self.skip()?;
            let mut head = [0; BLOCK];
            match self.reader.read(&mut head)? {
                // Some programs leave out the empty blocks at the end.
                0 => return Ok(None),
                len => self.reader.read_all(&mut head[len..])?,
            }
            if head == [0; BLOCK] {
                return Ok(None);
            }
            let plain: u64 = head.iter().map(|b| u64::from(*b)).sum();
            let sum: u64 = head[148..156].iter().map(|b| u64::from(*b)).sum();
            if number(&head[148..156])? != plain - sum + 8 * u64::from(b' ') {
                return Err(Error::Damaged);
            }
            self.left = number(&head[124..136])?;
            let kind = head[156];
            if kind == b'x' || kind == b'g' || kind == b'L' || kind == b'K' {
                self.pad();
                match kind {
                    b'x' => self.read_pax(&mut member, &mut size)?,
                    b'L' => self.read_name(&mut member.name)?,
                    b'K' => self.read_name(&mut member.target)?,
                    // For all files, such as a comment of Git.
                    _ => {}
                }
                continue;
            }
            self.left = size.unwrap_or(self.left);
            member.kind = match kind {
                0 | b'0' | b'7' => Kind::File,
                b'1' => Kind::SameFile,
                b'2' => Kind::Link,
                b'5' => Kind::Folder,
                _ => Kind::Other,
            };
            if member.kind != Kind::File && member.kind != Kind::Other {
                self.left = 0;
            }
            self.pad();
            member.size = self.left;
            if member.name.len == 0 {
                if &head[257..263] == b"ustar\0" && head[345] != 0 {
                    member.name.add(&head[345..500])?;
                    member.name.add(b"/")?;
                }
                member.name.add(&head[..100])?;
            }
            if member.target.len == 0 {
                member.target.add(&head[157..257])?;
            }
            return Ok(Some(member));
        }
    }

    fn pad(&mut self) {
        self.padding = (self.left.wrapping_neg() % BLOCK as u64) as usize;
    }

    fn read_name(&mut self, name: &mut Name) -> Result<()> {
        let mut bytes = [0; NAME + 1];
        let len = usize::try_from(self.left).unwrap_or(usize::MAX);
        let bytes = bytes.get_mut(..len).ok_or(Error::Unknown)?;
        self.left = 0;
        self.reader.read_all(bytes)?;
        name.len = 0;
        name.add(bytes)
    }

    /// Lines of `<length> <key>=<value>`.
    fn read_pax(&mut self, member: &mut Member, size: &mut Option<u64>) -> Result<()> {
        while self.left > 0 {
            let mut len = 0;
            let mut digits = 0;
            loop {
                let byte = self.read_byte()?;
                digits += 1;
                match byte {
                    b' ' => break,
                    b'0'..=b'9' if digits < 9 => len = len * 10 + usize::from(byte - b'0'),
                    _ => return Err(Error::Damaged),
                }
            }
            let mut left = len.checked_sub(digits).ok_or(Error::Damaged)?;
            let mut line = [0; NAME + 16];
            let kept = left.min(line.len());
            for byte in &mut line[..kept] {
                *byte = self.read_byte()?;
            }
            left -= kept;
            for _ in 0..left {
                self.read_byte()?;
            }
            let line = &line[..kept];
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            let mut parts = line.splitn(2, |b| *b == b'=');
            let (key, value) = (parts.next().unwrap_or(&[]), parts.next().unwrap_or(&[]));
            let name = match key {
                b"path" => &mut member.name,
                b"linkpath" => &mut member.target,
                b"size" => {
                    let text = core::str::from_utf8(value).ok();
                    let value = text.and_then(|text| text.parse().ok());
                    *size = Some(value.ok_or(Error::Damaged)?);
                    continue;
                }
                _ => continue,
            };
            if left > 0 {
                return Err(Error::Unknown);
            }
            name.len = 0;
            name.add(value)?;
        }
        Ok(())
    }

    fn read_byte(&mut self) -> Result<u8> {
        let mut byte = [0];
        match self.read(&mut byte)? {
            0 => Err(Error::Damaged),
            _ => Ok(byte[0]),
        }
    }
}

/// Octal digits, or a binary number if it is large.
fn number(field: &[u8]) -> Result<u64> {
    if field[0] & 0x80 != 0 {
        let first = u64::from(field[0] & 0x7F);
        return field[1..].iter().try_fold(first, |number, byte| {
            let shifted = number.checked_mul(256).ok_or(Error::Damaged)?;
            Ok(shifted | u64::from(*byte))
        });
    }
    let mut number = 0u64;
    let digits = field.iter().skip_while(|b| **b == b' ');
    for digit in digits.take_while(|b| **b != b' ' && **b != 0) {
        match digit {
            b'0'..=b'7' => number = number * 8 + u64::from(digit - b'0'),
            _ => return Err(Error::Damaged),
        }
    }
    Ok(number)
}
