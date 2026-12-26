//! Large files open for writing. They stay on the disk, so that they can be larger than the memory:
//! only what was written last waits here, at most [`fs::PART`] bytes of it.

use libdelta::delta_abi::errno as code;
use libdelta::{Result, Shm, fs};

/// Files larger than this are not kept in memory.
pub const FROM: usize = 1 << 20;
/// A window of a file that was read.
const WINDOW: usize = 64 * 1024;
/// So many windows are kept, for programs that read several parts of one file in turn.
const WINDOWS: usize = 4;

const EFBIG: isize = -27;

/// The parts of a file that were read last, the newest first: their places and bytes.
pub struct Windows([Option<(usize, Shm)>; WINDOWS]);

impl Windows {
    pub const EMPTY: Self = Self([const { None }; WINDOWS]);

    /// Reads at `place` of a file of `size` bytes, and returns how many bytes. There are fewer than
    /// `out` has only at the end of the file: `dd` counts each read as one block.
    pub fn read(&mut self, path: &str, size: usize, place: usize, out: &mut [u8]) -> Result<usize> {
        let wanted = out.len().min(size.saturating_sub(place));
        let mut done = 0;
        while done < wanted {
            match self.read_some(path, size, place + done, &mut out[done..wanted]) {
                Ok(0) => break,
                Ok(len) => done += len,
                Err(_) if done > 0 => break,
                Err(error) => return Err(error),
            }
        }
        Ok(done)
    }

    /// Reads one part of it at least; `out` ends before the file does.
    fn read_some(
        &mut self,
        path: &str,
        size: usize,
        place: usize,
        out: &mut [u8],
    ) -> Result<usize> {
        // Large reads go straight to the caller.
        if out.len() >= WINDOW {
            let wanted = out.len().min(fs::PART);
            let data = fs::read_part(path, place as u64, wanted)?;
            let len = data.len().min(wanted);
            out[..len].copy_from_slice(&data[..len]);
            return Ok(len);
        }
        let inside = |w: &Option<(usize, Shm)>| {
            w.as_ref()
                .is_some_and(|(start, data)| place >= *start && place - start < data.len())
        };
        match self.0.iter().position(inside) {
            Some(found) => self.0[..=found].rotate_right(1),
            None => {
                let start = place - place % WINDOW;
                let data = fs::read_part(path, start as u64, WINDOW.min(size - start))?;
                self.0.rotate_right(1);
                self.0[0] = Some((start, data));
            }
        }
        let Some((start, data)) = self.0[0].as_ref() else {
            return Ok(0);
        };
        let rest = data.get(place - start..).unwrap_or(&[]);
        let len = rest.len().min(out.len());
        out[..len].copy_from_slice(&rest[..len]);
        Ok(len)
    }

    /// Forgets what was read between two places.
    fn forget(&mut self, from: usize, to: usize) {
        for window in &mut self.0 {
            window.take_if(|(start, _)| from < start.saturating_add(WINDOW) && *start < to);
        }
    }
}

pub struct Large {
    /// With what waits.
    size: usize,
    /// Size on the disk.
    saved: usize,
    /// What waits: `filled` bytes that belong to `start`.
    memory: Option<Shm>,
    start: usize,
    filled: usize,
    windows: Windows,
    /// It was changed on the disk, where it may have more room than it needs now.
    changed: bool,
}

impl Large {
    /// A file of `size` bytes that is on the disk.
    pub fn new(size: usize) -> Self {
        Self {
            size,
            saved: size,
            memory: None,
            start: 0,
            filled: 0,
            windows: Windows::EMPTY,
            changed: false,
        }
    }

    pub fn size(&self) -> usize {
        self.size
    }

    pub fn is_changed(&self) -> bool {
        self.changed
    }

    /// What is not on the disk yet, and its place.
    pub fn waiting(&self) -> (usize, &[u8]) {
        let bytes = self.memory.as_deref().unwrap_or(&[]);
        (self.start, &bytes[..self.filled])
    }

    /// Writes `data` at `place`. Between the end of the file and `place` there will be zeros.
    pub fn write(&mut self, path: &str, place: usize, data: &[u8]) -> Result<()> {
        let end = place.checked_add(data.len()).ok_or(EFBIG)?;
        while self.size < place {
            let count = (place - self.size).min(4096);
            self.add(path, self.size, &[0; 4096][..count])?;
        }
        self.windows.forget(place, end);
        self.add(path, place, data)
    }

    fn add(&mut self, path: &str, mut place: usize, mut data: &[u8]) -> Result<()> {
        while !data.is_empty() {
            // Behind or over what waits, else that goes to the disk first. The next one begins at a
            // whole part.
            let room = fs::PART - self.start % fs::PART;
            let at = match place.checked_sub(self.start) {
                Some(at) if self.filled > 0 && at <= self.filled && at < room => at,
                _ => {
                    self.flush(path)?;
                    self.start = place;
                    0
                }
            };
            let memory = match &mut self.memory {
                Some(memory) => memory,
                none => none.insert(Shm::new(fs::PART)?),
            };
            let room = fs::PART - self.start % fs::PART - at;
            let (now, later) = data.split_at(data.len().min(room));
            memory[at..at + now.len()].copy_from_slice(now);
            self.filled = self.filled.max(at + now.len());
            place += now.len();
            self.size = self.size.max(place);
            data = later;
        }
        Ok(())
    }

    /// Brings what waits to the disk. If that fails, it is lost, except after `EOPNOTSUPP`: some
    /// network drives cannot change a file.
    pub fn flush(&mut self, path: &str) -> Result<()> {
        let Some(memory) = self.memory.as_ref().filter(|_| self.filled > 0) else {
            return Ok(());
        };
        let result = fs::modify(path, self.start as u64, memory, self.filled);
        match result {
            Err(code::EOPNOTSUPP) => return result,
            Ok(()) => {
                self.saved = self.saved.max(self.start + self.filled);
                self.changed = true;
            }
            Err(_) => self.size = self.saved,
        }
        self.filled = 0;
        result
    }

    /// Whether something between two places waits.
    pub fn is_waiting(&self, from: usize, to: usize) -> bool {
        from < self.start + self.filled && self.start < to
    }

    /// Reads what is on the disk.
    pub fn read(&mut self, path: &str, place: usize, out: &mut [u8]) -> Result<usize> {
        self.windows.read(path, self.saved, place, out)
    }

    /// Makes the file shorter, or longer with zeros.
    pub fn resize(&mut self, path: &str, size: usize) -> Result<()> {
        if size >= self.size {
            return self.write(path, size, &[]);
        }
        self.flush(path)?;
        fs::shorten(path, size as u64)?;
        (self.size, self.saved) = (size, size);
        self.changed = true;
        self.windows.forget(size, usize::MAX);
        Ok(())
    }
}
