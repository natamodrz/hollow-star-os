//! Memory that programs share: `memfd_create` and `shm_open`. This server owns the `Shm`, so that
//! every program that got the descriptor can map it, whoever made it.

use libdelta::delta_abi::errno;
use libdelta::{
    Result, process_user, shm_allow_process, shm_create, shm_grow, shm_map_at, shm_unmap,
    shm_unmap_at,
};

const EFBIG: isize = -27;
pub const NAME: usize = 64;
const MAPPERS: usize = 32;
const PAGE: usize = 4096;
/// As the kernel allows for one region.
const LARGEST: u64 = 128 * 1024 * 1024;

const SEAL_SEAL: u32 = 1;
const SEAL_SHRINK: u32 = 2;
const SEAL_GROW: u32 = 4;
const SEAL_WRITE: u32 = 8 | 16;

/// The pages, as this server has them mapped.
struct Pages {
    shm: usize,
    start: *mut u8,
    count: usize,
}

pub struct Memory {
    pages: Option<Pages>,
    size: usize,
    place: u64,
    seals: u32,
    /// Descriptors, also those on their way.
    pub users: u32,
    /// Processes that have mapped it, and how often.
    mappers: [(u32, u32); MAPPERS],
    name: [u8; NAME],
    pub name_len: usize,
    pub owner: u32,
}

impl Memory {
    pub const EMPTY: Self = Self {
        pages: None,
        size: 0,
        place: 0,
        seals: 0,
        users: 0,
        mappers: [(0, 0); MAPPERS],
        name: [0; NAME],
        name_len: 0,
        owner: 0,
    };

    pub fn new(name: &[u8], owner: u32, sealable: bool) -> Self {
        let mut memory = Self {
            users: 1,
            owner,
            name_len: name.len(),
            seals: if sealable { 0 } else { SEAL_SEAL },
            ..Self::EMPTY
        };
        memory.name[..name.len()].copy_from_slice(name);
        memory
    }

    pub fn name(&self) -> &[u8] {
        &self.name[..self.name_len]
    }

    pub fn mapped(&self) -> bool {
        self.mappers.iter().any(|(_, count)| *count > 0)
    }

    /// How often it is mapped.
    pub fn maps(&self) -> u32 {
        self.mappers.iter().map(|(_, count)| count).sum()
    }

    pub fn used(&self) -> bool {
        self.users > 0 || self.name_len > 0 || self.mapped()
    }

    /// Gives the pages back if nobody has the memory any more.
    pub fn end_unless_used(&mut self) {
        if !self.used() {
            if let Some(pages) = &self.pages {
                // SAFETY: the only mapping here, and nothing points to it.
                let _ = unsafe { shm_unmap(pages.shm) };
            }
            *self = Self::EMPTY;
        }
    }

    /// Forgets processes that ended without a word.
    pub fn sweep(&mut self) {
        for (pid, count) in self.mappers.iter_mut().filter(|(_, count)| *count > 0) {
            if process_user(*pid as usize).is_err() {
                *count = 0;
            }
        }
        self.end_unless_used();
    }

    /// Lets a process map the memory. Returns the number of the `Shm`, the size and
    /// how many pages there are.
    pub fn map(&mut self, pid: u32) -> Result<(u32, u64, u32)> {
        let Some(pages) = &self.pages else {
            return Err(errno::EINVAL);
        };
        let known = |m: &(u32, u32)| m.0 == pid && m.1 > 0;
        let place = self.mappers.iter().position(known);
        let place = place.or_else(|| self.mappers.iter().position(|m| m.1 == 0));
        let place = place.ok_or(errno::ENOMEM)?;
        shm_allow_process(pages.shm, pid as usize)?;
        self.mappers[place] = (pid, self.mappers[place].1 + 1);
        Ok((pages.shm as u32, self.size as u64, pages.count as u32))
    }

    pub fn unmap(&mut self, pid: u32) {
        let mut known = self.mappers.iter_mut().filter(|m| m.0 == pid && m.1 > 0);
        if let Some((_, count)) = known.next() {
            *count -= 1;
        }
        self.end_unless_used();
    }

    pub fn size(&self) -> u64 {
        self.size as u64
    }

    pub fn resize(&mut self, size: u64) -> Result<()> {
        if size > LARGEST {
            return Err(EFBIG);
        }
        let size = size as usize;
        let against = match size.cmp(&self.size) {
            core::cmp::Ordering::Less => SEAL_SHRINK,
            core::cmp::Ordering::Equal => return Ok(()),
            core::cmp::Ordering::Greater => SEAL_GROW,
        };
        if self.seals & against != 0 {
            return Err(errno::EPERM);
        }
        let count = size.div_ceil(PAGE);
        match &mut self.pages {
            None => {
                let (shm, start) = shm_create(count * PAGE)?;
                self.pages = Some(Pages { shm, start, count });
            }
            Some(pages) if count > pages.count => {
                shm_grow(pages.shm, count * PAGE)?;
                let start = shm_map_at(pages.shm, 0, 0)?;
                // SAFETY: from here on only the new mapping is used.
                let _ = unsafe { shm_unmap_at(pages.shm, pages.start) };
                (pages.start, pages.count) = (start, count);
            }
            Some(pages) if size < self.size => {
                // What comes back after growing is empty.
                // SAFETY: the old size is within the pages.
                unsafe { pages.start.add(size).write_bytes(0, self.size - size) };
            }
            Some(_) => {}
        }
        self.size = size;
        Ok(())
    }

    /// `lseek`.
    pub fn seek(&mut self, whence: u32, offset: i64) -> Result<u64> {
        let base = match whence {
            0 => 0,
            1 => self.place as i64,
            2 => self.size as i64,
            _ => return Err(errno::EINVAL),
        };
        let place = base.checked_add(offset).ok_or(errno::EINVAL)?;
        self.place = u64::try_from(place).map_err(|_| errno::EINVAL)?;
        Ok(self.place)
    }

    pub fn seal(&mut self, more: u32) -> Result<u32> {
        if more != 0 && self.seals & SEAL_SEAL != 0 {
            return Err(errno::EPERM);
        }
        self.seals |= more;
        Ok(self.seals)
    }

    /// Reads from the common place on.
    pub fn read(&mut self, out: &mut [u8]) -> usize {
        let place = self.place.min(self.size as u64) as usize;
        let count = out.len().min(self.size - place);
        if let Some(pages) = &self.pages {
            // SAFETY: `place + count` is within the size, and so within the pages. Programs may
            // write there at the same time, so no reference to the bytes is made.
            unsafe {
                out.as_mut_ptr()
                    .copy_from_nonoverlapping(pages.start.add(place), count)
            };
        }
        self.place += count as u64;
        count
    }

    /// Writes from the common place on; the memory grows if it must.
    pub fn write(&mut self, data: &[u8]) -> Result<usize> {
        if self.seals & SEAL_WRITE != 0 {
            return Err(errno::EPERM);
        }
        let end = self.place.checked_add(data.len() as u64).ok_or(EFBIG)?;
        if end > self.size as u64 {
            self.resize(end)?;
        }
        if let Some(pages) = &self.pages {
            // SAFETY: as in `read`; `end` is within the size now.
            unsafe {
                pages
                    .start
                    .add(self.place as usize)
                    .copy_from_nonoverlapping(data.as_ptr(), data.len())
            };
        }
        self.place = end;
        Ok(data.len())
    }
}
