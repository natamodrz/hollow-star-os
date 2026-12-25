//! Remembers which files were changed last, for the driver that keeps a folder the same as one on
//! the computer of a virtual machine (`MSG_VFS_CHANGES`).

use libdelta::delta_abi::{VFS_MAX_PATH, VfsPacket};

/// How many changes are remembered.
const MOST: usize = 32;

#[derive(Clone, Copy)]
struct Change {
    path: [u8; VFS_MAX_PATH],
    len: usize,
    /// Process that made it.
    pid: u64,
}

pub struct Changes {
    /// Change `n` is at `n % MOST`.
    last: [Change; MOST],
    /// Number of the next change.
    next: u64,
    /// Process that asks for the changes. Its own are not remembered: a large file would push out
    /// all others.
    reader: u64,
}

impl Changes {
    pub const fn new() -> Self {
        let none = Change {
            path: [0; VFS_MAX_PATH],
            len: 0,
            pid: 0,
        };
        Self {
            last: [none; MOST],
            next: 0,
            reader: 0,
        }
    }

    pub fn add(&mut self, path: &[u8], pid: u64) {
        if pid == self.reader {
            return;
        }
        let change = &mut self.last[(self.next % MOST as u64) as usize];
        // Of a path that is too long, a folder above it.
        change.len = match path.len() {
            len @ 0..=VFS_MAX_PATH => len,
            _ => path[..VFS_MAX_PATH]
                .iter()
                .rposition(|b| *b == b'/')
                .unwrap_or(0),
        };
        change.path[..change.len].copy_from_slice(&path[..change.len]);
        change.pid = pid;
        self.next += 1;
    }

    /// Answers `request`: the first change from number `offset` on that is inside the folder
    /// `path` and was made by another process than `pid`. `offset` becomes the number to ask for
    /// next. The path is empty if there is none, and the folder itself if some were forgotten.
    pub fn answer(&mut self, request: &mut VfsPacket, pid: u64) {
        self.reader = pid;
        let copy = *request;
        let folder = copy.path_bytes();
        let start = request.offset.min(self.next);
        request.path_len = 0;
        request.offset = self.next;
        if self.next - start > MOST as u64 {
            request.path_len = copy.path_len;
            return;
        }
        for number in start..self.next {
            let change = &self.last[(number % MOST as u64) as usize];
            let path = &change.path[..change.len];
            let rest = path.strip_prefix(folder);
            let inside = rest.is_some_and(|rest| rest.is_empty() || rest[0] == b'/');
            if inside && change.pid != pid {
                request.path = change.path;
                request.path_len = change.len as u16;
                request.offset = number + 1;
                return;
            }
        }
    }
}
