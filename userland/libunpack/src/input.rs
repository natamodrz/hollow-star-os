//! The packed file, byte by byte.

use crate::{Error, Result, Source};

const PART: usize = 16 * 1024;

pub struct Input<S> {
    source: S,
    part: [u8; PART],
    next: usize,
    end: usize,
    /// Bytes in front of `part`.
    before: u64,
}

impl<S: Source> Input<S> {
    pub fn new(source: S) -> Self {
        Self {
            source,
            part: [0; PART],
            next: 0,
            end: 0,
            before: 0,
        }
    }

    pub fn place(&self) -> u64 {
        self.before + self.next as u64
    }

    /// The first `len` bytes of the file, or all if it is shorter. They are not taken.
    pub fn start(&mut self, len: usize) -> Result<&[u8]> {
        while self.end < len {
            let read = self.source.read(&mut self.part[self.end..]);
            match read.map_err(Error::Source)? {
                0 => break,
                more => self.end = (self.end + more).min(PART),
            }
        }
        Ok(&self.part[..self.end.min(len)])
    }

    /// Whether there is something in `part`, after reading more if necessary.
    fn more(&mut self) -> Result<bool> {
        if self.next == self.end {
            self.before += self.end as u64;
            self.next = 0;
            self.end = 0;
            let read = self.source.read(&mut self.part).map_err(Error::Source)?;
            self.end = read.min(PART);
        }
        Ok(self.next < self.end)
    }

    /// `None` at the end of the file.
    #[inline]
    pub fn next(&mut self) -> Result<Option<u8>> {
        if self.next == self.end && !self.more()? {
            return Ok(None);
        }
        let byte = self.part[self.next];
        self.next += 1;
        Ok(Some(byte))
    }

    /// The next eight bytes, if they are in memory. They are not taken: see [`Self::skip`].
    #[inline]
    pub fn eight(&self) -> Option<u64> {
        let bytes = self.part[..self.end].get(self.next..)?.first_chunk()?;
        Some(u64::from_le_bytes(*bytes))
    }

    /// Takes bytes that [`Self::eight`] has shown.
    #[inline]
    pub fn skip(&mut self, count: usize) {
        self.next += count;
    }

    #[inline]
    pub fn byte(&mut self) -> Result<u8> {
        self.next()?.ok_or(Error::Damaged)
    }

    pub fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut out = [0; N];
        for byte in &mut out {
            *byte = self.byte()?;
        }
        Ok(out)
    }

    /// Some of the next bytes, 0 at the end of the file.
    pub fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        if !self.more()? {
            return Ok(0);
        }
        let len = out.len().min(self.end - self.next);
        out[..len].copy_from_slice(&self.part[self.next..self.next + len]);
        self.next += len;
        Ok(len)
    }
}
