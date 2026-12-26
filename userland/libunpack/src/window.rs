//! What was unpacked last. Later parts of a file refer to it, and [`Window::take`] gives it away.

use core::ops::{Deref, DerefMut};

use crate::{Error, Result};

/// Unpacking pauses when so much waits to be taken.
const PART: usize = 64 * 1024;
/// The longest piece that is put in at once after that.
const LONGEST: usize = 512;

/// Memory for a format that refers to the last `history` bytes.
pub fn size(history: usize) -> usize {
    match history {
        0 => 1,
        history => history + PART + LONGEST,
    }
}

pub struct Window<M> {
    ring: M,
    history: usize,
    /// Where the next byte goes.
    next: usize,
    /// Bytes put in since the start, and since [`Self::forget`].
    made: u64,
    known: usize,
    /// The same without a limit, from 0 again after the largest number.
    place: u32,
    /// Bytes that were taken, and those that [`Self::fresh`] has shown.
    taken: u64,
    shown: u64,
}

impl<M: Deref<Target = [u8]>> Window<M> {
    pub fn new(ring: M, history: usize) -> Self {
        Self {
            ring,
            history,
            next: 0,
            made: 0,
            known: 0,
            place: 0,
            taken: 0,
            shown: 0,
        }
    }

    pub fn history(&self) -> usize {
        self.history
    }

    pub fn waiting(&self) -> usize {
        (self.made - self.taken) as usize
    }

    pub fn is_full(&self) -> bool {
        self.waiting() >= PART
    }

    /// Bytes since [`Self::forget`], of which formats look at the lowest bits.
    pub fn place(&self) -> u32 {
        self.place
    }

    /// The next part refers to nothing in front of it.
    pub fn forget(&mut self) {
        self.known = 0;
        self.place = 0;
    }

    /// The byte `distance` + 1 before the next one, or 0 if there is none.
    #[inline]
    pub fn back(&self, distance: usize) -> u8 {
        if distance >= self.known || distance >= self.history {
            return 0;
        }
        self.ring[self.index(distance + 1)]
    }

    /// Place in the ring of the byte `back` before the next one.
    #[inline]
    fn index(&self, back: usize) -> usize {
        match self.next.checked_sub(back) {
            Some(index) => index,
            None => self.next + self.ring.len() - back,
        }
    }

    pub fn take(&mut self, out: &mut [u8]) -> usize {
        let len = out.len().min(self.waiting());
        let start = self.index(self.waiting());
        let first = len.min(self.ring.len() - start);
        out[..first].copy_from_slice(&self.ring[start..start + first]);
        out[first..len].copy_from_slice(&self.ring[..len - first]);
        self.taken += len as u64;
        len
    }

    /// The bytes that were put in since the last call, for checksums.
    pub fn fresh(&mut self) -> [&[u8]; 2] {
        let len = (self.made - self.shown) as usize;
        self.shown = self.made;
        let start = self.index(len);
        let first = len.min(self.ring.len() - start);
        [&self.ring[start..start + first], &self.ring[..len - first]]
    }
}

impl<M: DerefMut<Target = [u8]>> Window<M> {
    #[inline]
    pub fn put(&mut self, byte: u8) {
        self.ring[self.next] = byte;
        self.next += 1;
        if self.next == self.ring.len() {
            self.next = 0;
        }
        self.made += 1;
        self.known = self.known.saturating_add(1);
        self.place = self.place.wrapping_add(1);
    }

    /// Repeats `len` bytes that begin `distance` + 1 before the next one.
    #[inline]
    pub fn repeat(&mut self, distance: usize, len: usize) -> Result<()> {
        if distance >= self.known || distance >= self.history {
            return Err(Error::Damaged);
        }
        let from = self.index(distance + 1);
        let end = self.ring.len();
        if distance >= len && from + len <= end && self.next + len < end {
            self.ring.copy_within(from..from + len, self.next);
            self.next += len;
            self.made += len as u64;
            self.known = self.known.saturating_add(len);
            self.place = self.place.wrapping_add(len as u32);
            return Ok(());
        }
        // The piece may be longer than the distance: then it repeats itself.
        for _ in 0..len {
            self.put(self.back(distance));
        }
        Ok(())
    }
}
