//! Files that are being written bit by bit. DeltaFS gives them more room than they need, which their
//! program gives back when it closes them. If it was ended before that, this does it.

use core::ops::Deref;

use libdelta::delta_abi::VFS_LONG_PATH;

/// So long after the last change. A file that grows slowly just gets new room.
const LATE_MS: u64 = 30_000;
/// If there are more, the one that waits longest gives its room back early.
const MOST: usize = 8;

pub struct Path {
    bytes: [u8; VFS_LONG_PATH],
    len: usize,
}

impl Deref for Path {
    type Target = str;

    fn deref(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

struct Entry {
    /// The program's account, as `/user` differs.
    user: u32,
    path: Path,
    changed: u64,
}

pub struct Growing {
    /// The one that waits longest comes first.
    files: [Option<Entry>; MOST],
}

impl Growing {
    pub fn new() -> Self {
        Self {
            files: [const { None }; MOST],
        }
    }

    /// Something was written into a file.
    pub fn add(&mut self, user: u32, path: &str, now: u64) {
        let mut entry = Entry {
            user,
            path: Path {
                bytes: [0; VFS_LONG_PATH],
                len: path.len(),
            },
            changed: now,
        };
        let Some(bytes) = entry.path.bytes.get_mut(..path.len()) else {
            return;
        };
        bytes.copy_from_slice(path.as_bytes());
        self.forget(user, path);
        let place = self.files.iter().position(Option::is_none);
        // `take_old` leaves the last place free.
        self.files[place.unwrap_or(MOST - 1)] = Some(entry);
    }

    /// A file is complete, or not there any more.
    pub fn forget(&mut self, user: u32, path: &str) {
        let same = |entry: &Option<Entry>| {
            let entry = entry.as_ref();
            entry.is_some_and(|entry| entry.user == user && *entry.path == *path)
        };
        if let Some(place) = self.files.iter().position(same) {
            self.files[place] = None;
            self.files[place..].rotate_left(1);
        }
    }

    /// A file that has to give its room back now, and its account.
    pub fn take_old(&mut self, now: u64) -> Option<(u32, Path)> {
        let full = self.files[MOST - 1].is_some();
        let old = |entry: &mut Entry| full || now >= entry.changed + LATE_MS;
        let entry = self.files[0].take_if(old)?;
        self.files.rotate_left(1);
        Some((entry.user, entry.path))
    }

    /// Milliseconds until the next one has to.
    pub fn wait_ms(&self, now: u64) -> Option<usize> {
        let first = self.files[0].as_ref()?;
        Some((first.changed + LATE_MS).saturating_sub(now) as usize + 1)
    }
}
