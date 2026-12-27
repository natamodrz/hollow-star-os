//! The bytes in a pipe. Most pipes never hold more than a few, so only those that do get much memory.

use libdelta::delta_abi::{PIPE_SIZE, PIPE_WHOLE};
use libdelta::vm_allocate;

const PAGE: usize = 4096;

type Large = &'static mut [u8; PIPE_SIZE];

/// Large buffers of pipes that are gone, for the next ones.
pub struct Spare([Option<Large>; crate::MOST]);

impl Spare {
    pub const EMPTY: Self = Self([const { None }; crate::MOST]);

    fn take(&mut self) -> Option<Large> {
        if let Some(large) = self.0.iter_mut().find_map(Option::take) {
            return Some(large);
        }
        let start = vm_allocate(PIPE_SIZE / PAGE).ok()?;
        // SAFETY: these pages are new, zeroed and never given back, and nothing else points to them.
        Some(unsafe { &mut *start.cast::<[u8; PIPE_SIZE]>() })
    }

    pub fn give(&mut self, large: Large) {
        if let Some(free) = self.0.iter_mut().find(|place| place.is_none()) {
            *free = Some(large);
        }
    }
}

pub struct Buffer {
    small: [u8; PIPE_WHOLE],
    large: Option<Large>,
    /// There was no memory for a large one.
    narrow: bool,
    start: usize,
    len: usize,
}

impl Buffer {
    pub const EMPTY: Self = Self {
        small: [0; PIPE_WHOLE],
        large: None,
        narrow: false,
        start: 0,
        len: 0,
    };

    pub fn len(&self) -> usize {
        self.len
    }

    /// How many bytes still fit.
    pub fn room(&self) -> usize {
        let size = if self.narrow { PIPE_WHOLE } else { PIPE_SIZE };
        size - self.len
    }

    /// How many of `len` bytes can be written now: few of them only together, so that those of
    /// several writers do not mix.
    fn fitting(&self, len: usize) -> usize {
        let room = self.room();
        if room < len.min(PIPE_WHOLE) {
            0
        } else {
            len.min(room)
        }
    }

    /// Makes room for as many of `len` bytes as can be written now, and returns how many.
    pub fn prepare(&mut self, len: usize, spare: &mut Spare) -> usize {
        let count = self.fitting(len);
        if self.large.is_some() || self.narrow || self.len + count <= PIPE_WHOLE {
            return count;
        }
        let Some(large) = spare.take() else {
            self.narrow = true;
            return self.fitting(len);
        };
        self.copy(&mut large[..self.len]);
        self.large = Some(large);
        self.start = 0;
        count
    }

    fn bytes(&self) -> &[u8] {
        match &self.large {
            Some(large) => &large[..],
            None => &self.small,
        }
    }

    /// Adds bytes that [`Self::prepare`] has made room for.
    pub fn put(&mut self, data: &[u8]) {
        let bytes: &mut [u8] = match &mut self.large {
            Some(large) => &mut large[..],
            None => &mut self.small,
        };
        let size = bytes.len();
        let end = (self.start + self.len) % size;
        let (first, rest) = data.split_at(data.len().min(size - end));
        bytes[end..end + first.len()].copy_from_slice(first);
        bytes[..rest.len()].copy_from_slice(rest);
        self.len += data.len();
    }

    /// Takes the last bytes back.
    pub fn take_back(&mut self, count: usize) {
        self.len -= count.min(self.len);
    }

    /// Copies the first bytes and leaves them here.
    pub fn copy(&self, out: &mut [u8]) {
        self.copy_from(0, out);
    }

    /// As [`Self::copy`], without the first `skip` bytes.
    pub fn copy_from(&self, skip: usize, out: &mut [u8]) {
        let bytes = self.bytes();
        let start = (self.start + skip) % bytes.len();
        let count = out.len().min(bytes.len() - start);
        let (first, rest) = out.split_at_mut(count);
        first.copy_from_slice(&bytes[start..start + count]);
        rest.copy_from_slice(&bytes[..rest.len()]);
    }

    /// Takes the first bytes out.
    pub fn drop_first(&mut self, count: usize) {
        self.len -= count;
        self.start = match self.len {
            // The next ones are in one piece.
            0 => 0,
            _ => (self.start + count) % self.bytes().len(),
        };
    }

    /// The pipe is gone.
    pub fn release(&mut self, spare: &mut Spare) {
        if let Some(large) = self.large.take() {
            spare.give(large);
        }
        (self.start, self.len, self.narrow) = (0, 0, false);
    }
}
