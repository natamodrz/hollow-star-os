//! Tells `svc.vfs` what changes on network drives, as it has the lists of programs that want to know
//! (`inotify`). Changes that other computers make are not heard of here.

use core::fmt::Write;

use libdelta::delta_abi::{
    MSG_VFS_CREATE, MSG_VFS_MKDIR, MSG_VFS_MODIFY, MSG_VFS_REMOVE, MSG_VFS_RENAME, MSG_VFS_SHORTEN,
    MSG_VFS_STAT, MSG_VFS_WRITE_AT, MSG_VFS_WRITE_FILE, NET_FOLDER, VFS_LONG_PATH, VFS_WATCHED,
    VfsPacket, WATCH_FAR, WATCH_HAPPENED, WATCH_IS_DIR, WATCH_LOOK, WATCH_MOVED,
};
use libdelta::{Shm, fs};
use netdrive::text::Text;
use netdrive::{Drive, Entry};
use vfs_core::watch::{QUIET, kinds};

use crate::user_of;

type Path = Text<VFS_LONG_PATH>;

/// The file that is being written from its start to its end, and its size.
#[derive(Default)]
pub struct Growing(Path, u64);

/// A request about a path that somebody watches.
pub struct News {
    path: Path,
    wanted: u32,
    before: Option<Entry>,
    /// The new path of `MSG_VFS_RENAME`, and whether something is there already.
    target: Option<(Path, bool)>,
}

/// As `svc.vfs` knows it, without `/` at its end or twice.
fn far(user: u32, path: &[u8]) -> Option<Path> {
    let path = core::str::from_utf8(path).ok()?.strip_prefix(NET_FOLDER)?;
    let mut far = Path::default();
    write!(far, "{WATCH_FAR}{user}").ok()?;
    let mut parts = path.split('/').filter(|part| !part.is_empty());
    parts.try_for_each(|part| write!(far, "/{part}")).ok()?;
    Some(far)
}

/// The path on the drive, behind `net:<user>/<drive>/`.
fn inside(far: &str) -> &str {
    far.splitn(3, '/').nth(2).unwrap_or("")
}

impl News {
    /// Before the request is done.
    pub fn new(drive: &mut dyn Drive, tag: u64, sender: u64, packet: &VfsPacket) -> Option<Self> {
        let asks = match tag {
            MSG_VFS_STAT | MSG_VFS_WRITE_AT | MSG_VFS_MODIFY | MSG_VFS_SHORTEN => false,
            MSG_VFS_WRITE_FILE | MSG_VFS_CREATE | MSG_VFS_MKDIR | MSG_VFS_REMOVE
            | MSG_VFS_RENAME => true,
            _ => return None,
        };
        let user = user_of(sender).ok()?;
        let path = far(user, packet.path_bytes())?;
        let look = |path: &str| {
            let answer = fs::watch(WATCH_LOOK, 0, 0, path, None);
            answer.map_or(0, |(wanted, _)| wanted as u32)
        };
        let mut wanted = look(&path);
        let target = match tag {
            MSG_VFS_RENAME => {
                let memory = Shm::open(packet.shm_id as usize).ok()?;
                let target = far(user, memory.get(..packet.size as usize)?)?;
                wanted |= look(&target);
                Some(target)
            }
            _ => None,
        };
        if wanted == 0 {
            return None;
        }
        // In the middle of a file nothing else is asked: FTP would have to begin again.
        let before = asks.then(|| drive.stat(inside(&path)).ok()).flatten();
        let target = target.map(|target| {
            let replaced = drive.stat(inside(&target)).is_ok();
            (target, replaced)
        });
        Some(Self {
            path,
            wanted,
            before,
            target,
        })
    }

    /// After the request went well.
    pub fn tell(self, tag: u64, asked: &VfsPacket, reply: &mut VfsPacket, growing: &mut Growing) {
        if self.wanted & QUIET != 0 {
            reply.flags |= VFS_WATCHED;
        }
        if tag == MSG_VFS_STAT {
            return;
        }
        let is_dir = self.before.as_ref().is_some_and(|entry| entry.is_dir);
        if let Some((target, replaced)) = &self.target {
            let value = u32::from(is_dir) | u32::from(*replaced) << 1;
            if let Ok(mut memory) = Shm::new(target.len()) {
                memory[..target.len()].copy_from_slice(target.as_bytes());
                let memory = Some((&memory, target.len()));
                let _ = fs::watch(WATCH_MOVED, 0, value, &self.path, memory);
            }
            return;
        }
        let mut size = self.before.map(|entry| entry.size);
        match tag {
            MSG_VFS_CREATE => *growing = Growing(self.path, asked.offset),
            // Not known: then its end does not come here.
            MSG_VFS_WRITE_AT if *growing.0 == *self.path => size = Some(growing.1),
            MSG_VFS_WRITE_AT => size = Some(u64::MAX),
            _ => {}
        }
        let kinds = kinds(tag, asked.size, asked.offset, size);
        let folder = match is_dir || tag == MSG_VFS_MKDIR {
            true => WATCH_IS_DIR,
            false => 0,
        };
        if kinds != 0 {
            let _ = fs::watch(WATCH_HAPPENED, 0, kinds | folder, &self.path, None);
        }
    }
}
