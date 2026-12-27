//! `MSG_VFS_WATCH`: programs that want to know about changes of files (`vfs_core::watch`).

use core::fmt::{self, Write};

use libdelta::delta_abi::{
    BATCH_MAKE_DIR, BATCH_REMOVE, BATCH_WRITE, IpcMessage, MSG_COUNTER_TELL, MSG_VFS_BATCH,
    MSG_VFS_MKDIR, MSG_VFS_RENAME, NET_FOLDER, PIPE_COUNTER, PIPE_NOTIFY, SVC_PIPE, VFS_LONG_PATH,
    VfsPacket, WATCH_ADD, WATCH_ADD_FAR, WATCH_CREATE, WATCH_DELETE, WATCH_END, WATCH_FAR,
    WATCH_HAPPENED, WATCH_IS_DIR, WATCH_LOOK, WATCH_MOVED, WATCH_OPEN, WATCH_READ, WATCH_REMOVE,
    WATCH_SIZE, errno,
};
use libdelta::{Result, Shm, port_try_send, process_user, service_lookup, vm_allocate};
use vfs_core::batch::Step;
use vfs_core::watch::{QUIET, Store, Watches, kinds, written};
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

    /// One that is on a network drive if it starts with [`NET_FOLDER`].
    fn anywhere(files: &Files, path: &str) -> Self {
        let far = path.strip_prefix(NET_FOLDER);
        let Some(rest) = far.filter(|rest| rest.is_empty() || rest.starts_with('/')) else {
            return Self::new(files, path);
        };
        let mut whole = Self([0; WHOLE_PATH], 0);
        // As `svc.netfs` writes them. One that is too long matches nothing.
        let _ = write!(
            whole,
            "{WATCH_FAR}{}{}",
            files.user(),
            rest.trim_end_matches('/')
        );
        whole
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.0[..self.1]).unwrap_or("")
    }
}

impl Write for Whole {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.1 + text.len();
        let place = self.0.get_mut(self.1..end).ok_or(fmt::Error)?;
        place.copy_from_slice(text.as_bytes());
        self.1 = end;
        Ok(())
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
    if matches!(what, WATCH_HAPPENED | WATCH_MOVED | WATCH_LOOK) {
        return happened(watches, files, packet, path, what, user == 0);
    }
    watches.check(id, user, pid)?;
    match what {
        WATCH_ADD_FAR => {
            prepare(watches)?;
            let whole = Whole::anywhere(files, path);
            let is_dir = value & WATCH_IS_DIR != 0;
            packet.offset = watches.add(id, whole.as_str(), value, is_dir)? as u64;
        }
        WATCH_ADD => {
            let entry = files.stat(path).map_err(vfs_core::disk::Error::errno)?;
            prepare(watches)?;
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

/// Makes room for a path.
fn prepare(watches: &mut Watches) -> Result<()> {
    if watches.needs_memory() {
        watches.give(memory()?);
    }
    if watches.is_full() {
        forget_lost(watches);
    }
    Ok(())
}

/// What a program did with a file, or what `svc.netfs` (`system`) asks and says.
fn happened(
    watches: &mut Watches,
    files: &mut Files,
    packet: &mut VfsPacket,
    path: &str,
    what: u64,
    system: bool,
) -> Result<()> {
    let value = (packet.offset >> 32) as u32;
    let far = path.starts_with(WATCH_FAR);
    if far && !system || what != WATCH_HAPPENED && !far {
        return Err(errno::EPERM);
    }
    match what {
        _ if !watches.has_paths() => packet.offset = 0,
        WATCH_LOOK => packet.offset = watches.wanted(path).into(),
        WATCH_MOVED => {
            let memory = Shm::open(packet.shm_id as usize)?;
            let mut copy = [0; WHOLE_PATH];
            let target = memory.get(..packet.size as usize).ok_or(errno::EINVAL)?;
            let copy = copy.get_mut(..target.len()).ok_or(errno::EINVAL)?;
            copy.copy_from_slice(target);
            let target = core::str::from_utf8(copy).map_err(|_| errno::EINVAL)?;
            watches.moved(path, target, value & 1 != 0, value & 2 != 0);
        }
        _ => {
            let is_dir = value & WATCH_IS_DIR != 0;
            if far {
                watches.changed(path, value, is_dir);
            } else {
                let whole = Whole::anywhere(files, path);
                watches.changed(whole.as_str(), value & QUIET, is_dir);
            }
        }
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
    if let Some((target, replaced)) = target {
        return watches.moved(name, target.as_str(), is_dir, *replaced);
    }
    let size = before.as_ref().map(|entry| entry.size);
    let kinds = kinds(tag, packet.size, packet.offset, size);
    watches.changed(name, kinds, is_dir || tag == MSG_VFS_MKDIR);
}

/// Whether a program should say what it does with a file (`VFS_WATCHED`).
pub fn is_quiet(watches: &Watches, files: &Files, path: &str) -> bool {
    watches.has_paths() && watches.wanted(Whole::new(files, path).as_str()) & QUIET != 0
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
