//! How much each program and each disk has read and written, for `/proc/<pid>/io` and
//! `/proc/diskstats`.

use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

use libdelta::delta_abi::{
    MSG_VFS_MODIFY, MSG_VFS_READ_FILE, MSG_VFS_READDIR, MSG_VFS_WRITE_AT, MSG_VFS_WRITE_FILE,
    ProcessInfo,
};
use vfs_core::disk::SECTOR;
use vfs_core::proc::{DiskUse, FileUse};
use vfs_core::{MAX_DISKS, MAX_REMOVABLE};

use crate::programs::PROGRAMS;

/// Numbers in [`FileUse`], in its order.
const NUMBERS: usize = 6;
/// Removable disks get a new number whenever they are plugged in, so there is room for old ones.
const DISKS: usize = MAX_DISKS + 2 * MAX_REMOVABLE;

struct Program {
    /// `0` = unused.
    pid: AtomicU64,
    numbers: [AtomicU64; NUMBERS],
}

struct Drive {
    /// The disk server and one more than the number there; `0` = unused.
    server: AtomicUsize,
    number: AtomicUsize,
    /// Requests, sectors and milliseconds, for reading and then for writing.
    numbers: [AtomicU64; 6],
}

/// Only this server's one thread changes the numbers.
static COUNTED: [Program; PROGRAMS] = [const {
    Program {
        pid: AtomicU64::new(0),
        numbers: [const { AtomicU64::new(0) }; NUMBERS],
    }
}; PROGRAMS];
static DRIVES: [Drive; DISKS] = [const {
    Drive {
        server: AtomicUsize::new(0),
        number: AtomicUsize::new(0),
        numbers: [const { AtomicU64::new(0) }; 6],
    }
}; DISKS];

/// Bytes read from and written to all disks so far.
pub fn disk_bytes() -> [u64; 2] {
    [1, 4].map(|which| {
        let sectors = DRIVES.iter().map(|d| d.numbers[which].load(Relaxed));
        sectors.sum::<u64>() * SECTOR as u64
    })
}

/// Counts a request of `pid` that moved `bytes`. `before` is [`disk_bytes`] before it.
pub fn request(pid: u64, tag: u64, bytes: u64, before: [u64; 2]) {
    let after = disk_bytes();
    let [read, written] = [0, 1].map(|i| after[i] - before[i]);
    let more = match tag {
        MSG_VFS_READ_FILE | MSG_VFS_READDIR => [bytes, 0, 1, 0, read, written],
        MSG_VFS_WRITE_FILE | MSG_VFS_WRITE_AT | MSG_VFS_MODIFY => [0, bytes, 0, 1, read, written],
        _ => [0, 0, 0, 0, read, written],
    };
    if more == [0; NUMBERS] {
        return;
    }
    if let Some(program) = place(pid) {
        for (number, more) in program.numbers.iter().zip(more) {
            number.fetch_add(more, Relaxed);
        }
    }
}

/// The place of `pid`, a new one if it has none yet.
fn place(pid: u64) -> Option<&'static Program> {
    let find = |pid: u64| COUNTED.iter().find(|p| p.pid.load(Relaxed) == pid);
    if let Some(known) = find(pid) {
        return Some(known);
    }
    let free = find(0).or_else(|| {
        // Those that have ended do not come back: numbers of programs are used once.
        let mut all = [ProcessInfo::default(); PROGRAMS];
        let count = libdelta::processes(&mut all).ok()?;
        let runs = |pid: u64| all[..count].iter().any(|p| u64::from(p.pid) == pid);
        for ended in COUNTED.iter().filter(|p| !runs(p.pid.load(Relaxed))) {
            ended.pid.store(0, Relaxed);
        }
        find(0)
    })?;
    free.numbers.iter().for_each(|n| n.store(0, Relaxed));
    free.pid.store(pid, Relaxed);
    Some(free)
}

pub fn of_program(pid: u32) -> FileUse {
    let known = COUNTED
        .iter()
        .find(|p| pid != 0 && p.pid.load(Relaxed) == u64::from(pid));
    let numbers = known.map(|p| p.numbers.each_ref().map(|n| n.load(Relaxed)));
    let [chars_read, chars_written, reads, writes, read, written] = numbers.unwrap_or_default();
    FileUse {
        chars_read,
        chars_written,
        reads,
        writes,
        read,
        written,
    }
}

/// Counts a request to a disk that took `ms` milliseconds.
pub fn disk(server: usize, number: usize, write: bool, sectors: usize, ms: u64) {
    let find = |server: usize, number: usize| {
        DRIVES.iter().find(|d| {
            d.server.load(Relaxed) == server && (server == 0 || d.number.load(Relaxed) == number)
        })
    };
    let Some(drive) = find(server, number).or_else(|| find(0, 0)) else {
        return;
    };
    drive.server.store(server, Relaxed);
    drive.number.store(number, Relaxed);
    let numbers = &drive.numbers[if write { 3 } else { 0 }..];
    for (number, more) in numbers.iter().zip([1, sectors as u64, ms]) {
        number.fetch_add(more, Relaxed);
    }
}

pub fn disks(visit: &mut dyn FnMut(DiskUse)) {
    for drive in DRIVES.iter().filter(|d| d.server.load(Relaxed) != 0) {
        let [reads, read, read_ms, writes, written, write_ms] =
            drive.numbers.each_ref().map(|n| n.load(Relaxed));
        visit(DiskUse {
            reads,
            read,
            read_ms,
            writes,
            written,
            write_ms,
        });
    }
}
