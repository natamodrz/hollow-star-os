//! Writing files that may be larger than the memory, such as downloads.

use core::ops::Deref;

use delta_abi::{VFS_LONG_PATH, errno};

use crate::fs::{self, PART};
use crate::{Result, Shm};

const NO_SPACE: isize = -28;
const IS_FOLDER: isize = -21;
/// Behind the name of a file that is not complete.
const ENDING: &str = ".part";
/// Longest name that every file system can have.
const LONGEST_NAME: usize = 118;

/// A file that is written from its start to its end, with only [`PART`] of it in memory.
///
/// A file longer than that is called `<name>.part` until [`NewFile::finish`], which gives it the
/// name and the place of an older one. Without `finish` the older one stays, and nothing of the new
/// one does.
pub struct NewFile {
    path: Path,
    /// Where the contents are until the end.
    part: Path,
    /// Length of the file, if it is known before.
    size: Option<u64>,
    /// Length of `part` on the disk, or 0 as long as everything is in memory.
    room: u64,
    written: u64,
    /// What comes after `written`.
    memory: Shm,
    filled: usize,
}

impl NewFile {
    /// `size`: the length of the whole file, if it is known. Then a disk without space for it is
    /// found out here.
    pub fn new(path: &str, size: Option<u64>) -> Result<Self> {
        if fs::stat(path).is_ok_and(|stat| stat.is_dir) {
            return Err(IS_FOLDER);
        }
        let mut file = Self {
            path: Path::of(&[path])?,
            part: part_of(path, size.is_some())?,
            size,
            room: 0,
            written: 0,
            memory: Shm::new(PART)?,
            filled: 0,
        };
        if size.is_some_and(|size| size > PART as u64) {
            file.make_room()?;
        }
        Ok(file)
    }

    /// The file that is on the disk for now, if there is one.
    pub fn unfinished(&self) -> Option<&str> {
        (self.room > 0).then_some(&*self.part)
    }

    pub fn write(&mut self, mut data: &[u8]) -> Result<()> {
        let end = self.len() + data.len() as u64;
        if self.size.is_some_and(|size| end > size) {
            return Err(errno::EIO);
        }
        while !data.is_empty() {
            if self.filled == PART {
                self.flush()?;
            }
            let (now, later) = data.split_at(data.len().min(PART - self.filled));
            self.memory[self.filled..self.filled + now.len()].copy_from_slice(now);
            self.filled += now.len();
            data = later;
        }
        Ok(())
    }

    /// Puts the file at its place and returns its length. Fails if something of it is missing.
    pub fn finish(mut self) -> Result<u64> {
        let len = self.len();
        if self.size.is_some_and(|size| size != len) {
            return Err(errno::EIO);
        }
        if self.room == 0 {
            fs::write(&self.path, &self.memory[..self.filled])?;
            return Ok(len);
        }
        if self.filled > 0 {
            self.memory.truncate(self.filled);
            self.flush()?;
        }
        match self.size {
            Some(_) => self.rename()?,
            None => self.copy(len)?,
        }
        Ok(len)
    }

    fn len(&self) -> u64 {
        self.written + self.filled as u64
    }

    /// Makes `part` on the disk.
    fn make_room(&mut self) -> Result<()> {
        if let Some(size) = self.size {
            fs::create(&self.part, size)?;
            self.room = size;
            return Ok(());
        }
        // The other half is for `copy`. Longer files do not fit on every file system.
        let mut room = (free_space(&self.part)? / 2).min(u32::MAX.into());
        loop {
            room -= room % PART as u64;
            if room == 0 {
                return Err(NO_SPACE);
            }
            match fs::create(&self.part, room) {
                Ok(()) => {
                    self.room = room;
                    return Ok(());
                }
                // There is no free place of this length in one piece.
                Err(NO_SPACE) => room /= 2,
                Err(error) => return Err(error),
            }
        }
    }

    fn flush(&mut self) -> Result<()> {
        if self.room == 0 {
            self.make_room()?;
        }
        if self.len() > self.room {
            return Err(NO_SPACE);
        }
        fs::write_shared(&self.part, self.written, &self.memory)?;
        self.written += self.filled as u64;
        self.filled = 0;
        Ok(())
    }

    fn rename(&mut self) -> Result<()> {
        if *self.part != *self.path {
            match fs::remove(&self.path) {
                Ok(()) | Err(errno::ENOENT) => {}
                Err(error) => return Err(error),
            }
        }
        // From here on it is the only one, so it stays even after an error.
        self.room = 0;
        match *self.part == *self.path {
            true => Ok(()),
            false => fs::rename(&self.part, &self.path),
        }
    }

    /// Files cannot become shorter, so one whose length was not known is copied.
    fn copy(&self, len: u64) -> Result<()> {
        fs::create(&self.path, len)?;
        let mut done = 0;
        while done < len {
            let count = (len - done).min(PART as u64) as usize;
            let result = fs::read_part(&self.part, done, count).and_then(|data| match data.len() {
                read if read == count => fs::write_shared(&self.path, done, &data),
                _ => Err(errno::EIO),
            });
            if let Err(error) = result {
                let _ = fs::remove(&self.path);
                return Err(error);
            }
            done += count as u64;
        }
        Ok(())
    }
}

impl Drop for NewFile {
    fn drop(&mut self) {
        if let Some(part) = self.unfinished() {
            let _ = fs::remove(part);
        }
    }
}

struct Path {
    bytes: [u8; VFS_LONG_PATH],
    len: usize,
}

impl Path {
    fn of(parts: &[&str]) -> Result<Self> {
        let (mut bytes, mut len) = ([0; _], 0);
        for part in parts {
            let place = bytes.get_mut(len..len + part.len()).ok_or(errno::EINVAL)?;
            place.copy_from_slice(part.as_bytes());
            len += part.len();
        }
        Ok(Self { bytes, len })
    }
}

impl Deref for Path {
    type Target = str;

    fn deref(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

/// Where the contents of `path` are until the end.
fn part_of(path: &str, knows_size: bool) -> Result<Path> {
    let network = fs::is_network(path);
    if network && knows_size {
        // Some servers only take a file under its own name, and paths there are short.
        return Path::of(&[path]);
    }
    let (folder, name) = path.rsplit_once('/').ok_or(errno::EINVAL)?;
    let mut end = name.len().min(LONGEST_NAME - ENDING.len());
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    let home = fs::home();
    let folder = if network { &*home } else { folder };
    Path::of(&[folder, "/", &name[..end], ENDING])
}

/// Free bytes on the partition of `path`.
fn free_space(path: &str) -> Result<u64> {
    let mut free = None;
    fs::partitions(|partition| {
        let rest = path.strip_prefix(partition.path);
        if rest.is_some_and(|rest| rest.starts_with('/')) {
            free = Some(partition.free_bytes);
        }
    })?;
    free.ok_or(errno::ENOENT)
}
