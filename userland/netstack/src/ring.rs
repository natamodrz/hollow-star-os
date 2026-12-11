//! Byte queues of a fixed size.

pub struct Ring<const N: usize> {
    data: [u8; N],
    start: usize,
    len: usize,
}

impl<const N: usize> Ring<N> {
    pub const fn new() -> Self {
        Self {
            data: [0; N],
            start: 0,
            len: 0,
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn free(&self) -> usize {
        N - self.len
    }

    pub fn clear(&mut self) {
        self.start = 0;
        self.len = 0;
    }

    /// Adds as much of `bytes` as fits and returns how much that was.
    pub fn push(&mut self, bytes: &[u8]) -> usize {
        let count = bytes.len().min(self.free());
        for (i, byte) in bytes[..count].iter().enumerate() {
            self.data[(self.start + self.len + i) % N] = *byte;
        }
        self.len += count;
        count
    }

    /// Copies bytes from `offset` on into `out` and returns how many.
    pub fn read_at(&self, offset: usize, out: &mut [u8]) -> usize {
        let count = out.len().min(self.len.saturating_sub(offset));
        for (i, byte) in out[..count].iter_mut().enumerate() {
            *byte = self.data[(self.start + offset + i) % N];
        }
        count
    }

    /// Drops the first `count` bytes.
    pub fn pop(&mut self, count: usize) {
        let count = count.min(self.len);
        self.start = (self.start + count) % N;
        self.len -= count;
        if self.len == 0 {
            self.start = 0;
        }
    }
}

impl<const N: usize> Default for Ring<N> {
    fn default() -> Self {
        Self::new()
    }
}
