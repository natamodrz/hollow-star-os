//! `MSG_VFS_WATCH`: programs that want to know about changes of files (`vfs_core::watch`).

use libdelta::delta_abi::{
    BATCH_MAKE_DIR, BATCH_REMOVE, BATCH_WRITE, IpcMessage, MSG_COUNTER_TELL, MSG_VFS_BATCH,
    MSG_VFS_CREATE, MSG_VFS_MKDIR, MSG_VFS_MODIFY, MSG_VFS_REMOVE, MSG_VFS_RENAME, MSG_VFS_SHORTEN,
    MSG_VFS_WRITE_AT, MSG_VFS_WRITE_FILE, PIPE_COUNTER, PIPE_NOTIFY, SVC_PIPE, VFS_LONG_PATH,
    VfsPacket, WATCH_ADD, WATCH_CLOSE_WRITE, WATCH_CREATE, WATCH_DELETE, WATCH_END, WATCH_MODIFY,
    WATCH_OPEN, WATCH_READ, WATCH_REMOVE, WATCH_SIZE, errno,
};
use libdelta::{Result, Shm, port_try_send, process_user, service_lookup, vm_allocate};
use vfs_core::batch::Step;
use vfs_core::watch::{Store, Watches};
use vfs_core::{Entry, WHOLE_PATH};

use crate::{Files, PAGE};

/// Steps of a batch about which it is known whether their file was there before.
const STEPS: usize = 4096;

/// What a request will change, as far as somebody watches it.
pub enum Plan {
    Nothing,
    One {
        path: Whole,
        before: Option<Entry>,
        /// The new path of `MSG_VFS_RENAME`, and whether something is there already.
        target: Option<(Whole, bool)>,
    },
    /// One bit for each step whose file was there before.
    Many([u64; STEPS / 64]),
}

/// A copy of a path from [`vfs_core::Vfs::whole_path`].
pub struct Whole([u8; WHOLE_PATH], usize);

impl Whole {
    fn new(files: &Files, path: &str) -> Self {
        let mut buffer = [0; WHOLE_PATH];
        let whole = files.whole_path(path, &mut buffer);
        let mut copy = Self([0; WHOLE_PATH], whole.len().min(WHOLE_PATH));
        copy.0[..copy.1].copy_from_slice(&whole.as_bytes()[..copy.1]);
        copy
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.0[..self.1]).unwrap_or("")
    }
}

fn memory() -> Result<&'static mut Store> {
    let start = vm_allocate(size_of::<Store>().div_ceil(PAGE))?.cast::<Store>();
    const { assert!(align_of::<Store>() <= PAGE) };
    // SAFETY: fresh memory of at least this size at the start of a page, used nowhere else and never
    // freed. All of it is zero, which is `Store::EMPTY`: it has only numbers.
    Ok(unsafe { &mut *start })
}

/// Answers `MSG_VFS_WATCH` of the process `pid` of `user`.
pub fn answer(
    watches: &mut Watches,
    files: &mut Files,
    packet: &mut VfsPacket,
    path: &str,
    (user, pid): (u32, u64),
) -> Result<()> {
    let id = (packet.offset & 0xFF) as usize;
    let what = packet.offset >> 8 & 0xFF;
    let value = (packet.offset >> 32) as u32;
    if what == WATCH_OPEN {
        return watches.open(id, value, user, pid);
    }
    watches.check(id, user, pid)?;
    match what {
        WATCH_ADD => {
            let entry = files.stat(path).map_err(vfs_core::disk::Error::errno)?;
            if watches.needs_memory() {
                watches.give(memory()?);
            }
            if watches.is_full() {
                forget_lost(watches);
            }
            let whole = Whole::new(files, path);
            packet.offset = watches.add(id, whole.as_str(), value, entry.is_dir)? as u64;
        }
        WATCH_REMOVE => watches.remove(id, value as i32)?,
        WATCH_READ => {
            let mut memory = Shm::open(packet.shm_id as usize)?;
            let len = memory.len().min(packet.size as usize);
            packet.size = watches.read(id, &mut memory[..len])? as u32;
        }
        WATCH_SIZE => packet.size = watches.bytes(id) as u32,
        WATCH_END => watches.end(id),
        _ => return Err(errno::EINVAL),
    }
    Ok(())
}

/// Lists of programs that ended without a word.
fn forget_lost(watches: &mut Watches) {
    let lost = |pid: u64| process_user(pid as usize).is_err();
    loop {
        let list = watches.users().find(|(_, pid)| lost(*pid));
        let Some((id, _)) = list else {
            return;
        };
        watches.end(id);
    }
}

/// Makes the counters of programs with new events ready. Returns whether `svc.pipe` had no time for
/// all, so that this must be done again soon.
pub fn tell(watches: &mut Watches) -> bool {
    loop {
        let list = watches.untold().next();
        let Some((id, serial)) = list else {
            return false;
        };
        let mut message = IpcMessage::new(MSG_COUNTER_TELL);
        message.flags = id as u32 | PIPE_COUNTER | PIPE_NOTIFY;
        message.data[..4].copy_from_slice(&serial.to_le_bytes());
        message.len = 4;
        // `svc.pipe` never asks this server, but it can be busy.
        if service_lookup(SVC_PIPE)
            .and_then(|port| port_try_send(port, &message))
            .is_err()
        {
            return true;
        }
        watches.told(id);
    }
}

/// What must be known before a request is done.
pub fn plan(
    watches: &Watches,
    files: &mut Files,
    tag: u64,
    packet: &VfsPacket,
    path: &str,
) -> Plan {
    if !watches.has_paths() {
        return Plan::Nothing;
    }
    if tag == MSG_VFS_BATCH {
        let mut there = [0; STEPS / 64];
        each_step(files, packet, path, |files, number, _, path, _| {
            let whole = Whole::new(files, path);
            if number < STEPS && watches.is_watched(whole.as_str()) && files.stat(path).is_ok() {
                there[number / 64] |= 1 << (number % 64);
            }
        });
        return Plan::Many(there);
    }
    let whole = Whole::new(files, path);
    let target = (tag == MSG_VFS_RENAME)
        .then(|| Shm::open(packet.shm_id as usize).ok())
        .flatten()
        .and_then(|memory| {
            let mut copy = [0; VFS_LONG_PATH];
            let target = memory.get(..packet.size as usize)?;
            let copy = copy.get_mut(..target.len())?;
            copy.copy_from_slice(target);
            let target = core::str::from_utf8(copy).ok()?;
            Some((Whole::new(files, target), files.stat(target).is_ok()))
        });
    let other = target
        .as_ref()
        .is_some_and(|(target, _)| watches.is_watched(target.as_str()));
    if !other && !watches.is_watched(whole.as_str()) {
        return Plan::Nothing;
    }
    Plan::One {
        path: whole,
        before: files.stat(path).ok(),
        target,
    }
}

/// Tells the programs what the request has done.
pub fn done(
    watches: &mut Watches,
    files: &mut Files,
    tag: u64,
    packet: &VfsPacket,
    path: &str,
    plan: &Plan,
) {
    let new = |before: bool| if before { 0 } else { WATCH_CREATE };
    let (name, before, target) = match plan {
        Plan::Nothing => return,
        Plan::Many(there) => {
            each_step(files, packet, path, |files, number, kind, path, len| {
                let word = there.get(number / 64).copied().unwrap_or(u64::MAX);
                let before = word >> (number % 64) & 1 != 0;
                let kinds = match kind {
                    BATCH_REMOVE if before => WATCH_DELETE,
                    BATCH_REMOVE => 0,
                    BATCH_MAKE_DIR => new(before),
                    _ => new(before) | written(before, len),
                };
                let whole = Whole::new(files, path);
                watches.changed(whole.as_str(), kinds, kind == BATCH_MAKE_DIR);
            });
            return;
        }
        Plan::One {
            path,
            before,
            target,
        } => (path.as_str(), before, target),
    };
    let is_dir = before.as_ref().is_some_and(|entry| entry.is_dir);
    let there = before.is_some();
    let size = before.as_ref().map_or(0, |entry| entry.size);
    let kinds = match tag {
        MSG_VFS_WRITE_FILE => new(there) | written(there, packet.size as usize),
        MSG_VFS_CREATE if there => WATCH_MODIFY,
        MSG_VFS_CREATE => WATCH_CREATE,
        MSG_VFS_WRITE_AT if packet.offset + u64::from(packet.size) >= size => {
            WATCH_MODIFY | WATCH_CLOSE_WRITE
        }
        MSG_VFS_WRITE_AT | MSG_VFS_MODIFY => WATCH_MODIFY,
        // The end of many changes; the size stays.
        MSG_VFS_SHORTEN if packet.offset == u64::MAX => WATCH_CLOSE_WRITE,
        MSG_VFS_SHORTEN => WATCH_MODIFY,
        MSG_VFS_MKDIR => return watches.changed(name, new(there), true),
        MSG_VFS_REMOVE => WATCH_DELETE,
        MSG_VFS_RENAME => {
            if let Some((target, replaced)) = target {
                watches.moved(name, target.as_str(), is_dir, *replaced);
            }
            return;
        }
        _ => return,
    };
    watches.changed(name, kinds, is_dir);
}

/// Files are written as a whole when a program closes them. An empty new one was only opened.
fn written(before: bool, len: usize) -> u32 {
    match before || len > 0 {
        true => WATCH_MODIFY | WATCH_CLOSE_WRITE,
        false => 0,
    }
}

/// Calls `act` with the number of each step of `MSG_VFS_BATCH`, its kind (`BATCH_*`), its
/// path and how much it writes.
fn each_step(
    files: &mut Files,
    packet: &VfsPacket,
    path: &str,
    mut act: impl FnMut(&mut Files, usize, u32, &str, usize),
) {
    let Ok(memory) = Shm::open(packet.shm_id as usize) else {
        return;
    };
    let Some(data) = memory.get(..packet.offset as usize) else {
        return;
    };
    let batch = files.steps(path, data, &|_, _| true);
    let mut number = 0;
    let _ = batch.each(|step| {
        let (kind, inside, len) = match step {
            Step::Write(path, data) => (BATCH_WRITE, path, data.len()),
            Step::MakeDir(path) => (BATCH_MAKE_DIR, path, 0),
            Step::Remove(path) => (BATCH_REMOVE, path, 0),
        };
        let mut whole = [0; WHOLE_PATH];
        let mount = batch.mount.as_bytes();
        let end = mount.len() + 1 + inside.len();
        if let Some(room) = whole.get_mut(..end) {
            room[..mount.len()].copy_from_slice(mount);
            room[mount.len()] = b'/';
            room[mount.len() + 1..].copy_from_slice(inside.as_bytes());
            act(
                files,
                number,
                kind,
                core::str::from_utf8(room).unwrap_or(""),
                len,
            );
        }
        number += 1;
        Ok(())
    });
}
