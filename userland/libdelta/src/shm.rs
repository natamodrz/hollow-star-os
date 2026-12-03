//! Shared memory that is unmapped when it goes out of scope.

use core::ops::{Deref, DerefMut};

use crate::{Result, shm_allow_port, shm_create, shm_map, shm_unmap};

pub struct Shm {
    id: usize,
    start: *mut u8,
    len: usize,
}

impl Shm {
    /// Creates zeroed memory of at least one byte.
    pub fn new(len: usize) -> Result<Self> {
        let (id, start) = shm_create(len.max(1))?;
        Ok(Self { id, start, len })
    }

    /// Maps memory of another process that waits for our answer.
    pub fn open(id: usize) -> Result<Self> {
        let (start, len) = shm_map(id)?;
        Ok(Self { id, start, len })
    }

    pub fn id(&self) -> usize {
        self.id
    }

    /// Lets the process behind `port` use the memory while we wait for its answer.
    pub fn allow(&self, port: usize) -> Result<()> {
        shm_allow_port(self.id, port)
    }

    /// Hides everything after the first `len` bytes.
    pub fn truncate(&mut self, len: usize) {
        self.len = self.len.min(len);
    }
}

impl Deref for Shm {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        // SAFETY: `start` maps at least `len` bytes until drop. Client and server take turns:
        // one waits for the other's message.
        unsafe { core::slice::from_raw_parts(self.start, self.len) }
    }
}

impl DerefMut for Shm {
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: as in `deref`.
        unsafe { core::slice::from_raw_parts_mut(self.start, self.len) }
    }
}

impl Drop for Shm {
    fn drop(&mut self) {
        // SAFETY: the slices cannot outlive `self`.
        let _ = unsafe { shm_unmap(self.id) };
    }
}
