//! `inotify`: a counter of `svc.pipe` whose list of paths and events is in the file server
//! (`fs/src/watch.rs`), so that copies of a program share it, and changes by all programs count.
//!
//! `IN_ATTRIB` does not come. A small file is written when a program closes it, so its `IN_MODIFY` and
//! `IN_CLOSE_WRITE` come together. The file server does not see when files are opened, read and closed,
//! so this library tells it about files that somebody watches (`files.rs`).

use core::ffi::{c_char, c_int};

use libdelta::delta_abi::{
    COUNTER_NOTIFY, MSG_COUNTER_NEW, MSG_COUNTER_TIMER, PIPE_NOTIFY, WATCH_ADD, WATCH_ADD_FAR,
    WATCH_END, WATCH_IS_DIR, WATCH_OPEN, WATCH_READ, WATCH_REMOVE, WATCH_SIZE, errno as code,
};
use libdelta::{Shm, fs};

use crate::files::{self, EBADF, Fd};
use crate::{events, fail, path, pipe};

const NONBLOCK: c_int = 0o4000;
const CLOEXEC: c_int = 0o2000000;
/// Most events that one `read` gives, in bytes.
const MOST: usize = 64 * 1024;

/// Whether the counter `id` is one of `inotify`.
pub fn is_one(id: u32) -> bool {
    id & PIPE_NOTIFY != 0
}

#[unsafe(no_mangle)]
pub extern "C" fn inotify_init1(flags: c_int) -> c_int {
    if flags & !(NONBLOCK | CLOEXEC) != 0 {
        return fail(code::EINVAL);
    }
    let mut data = [0; 12];
    data[..4].copy_from_slice(&COUNTER_NOTIFY.to_le_bytes());
    let reply = match pipe::call(MSG_COUNTER_NEW, 0, &data) {
        Ok(reply) => reply,
        Err(error) => return fail(error),
    };
    let id = reply.flags;
    if let Err(error) = fs::watch(WATCH_OPEN, id, pipe::word(&reply, 0), "", None) {
        pipe::close(id, false);
        return fail(error);
    }
    let what = Fd::Counter {
        id,
        nonblock: flags & NONBLOCK != 0,
    };
    files::add_or_close(what, flags & CLOEXEC != 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn inotify_init() -> c_int {
    inotify_init1(0)
}

fn list(fd: c_int) -> Result<u32, isize> {
    match files::get(fd) {
        Some(Fd::Counter { id, .. }) if is_one(id) => Ok(id),
        Some(_) => Err(code::EINVAL),
        None => Err(EBADF),
    }
}

/// # Safety
/// `name` is a NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn inotify_add_watch(fd: c_int, name: *const c_char, mask: u32) -> c_int {
    let id = match list(fd) {
        Ok(id) => id,
        Err(error) => return fail(error),
    };
    let Some(path) = path::from_c(name) else {
        return fail(code::ENOENT);
    };
    let path = path.as_str();
    // Those have a server of their own, which tells the file server what programs here change.
    let result = match fs::is_network(path) {
        true => fs::stat(path).and_then(|stat| {
            let folder = if stat.is_dir { WATCH_IS_DIR } else { 0 };
            let mask = mask & !WATCH_IS_DIR | folder;
            fs::watch(WATCH_ADD_FAR, id, mask, path, None)
        }),
        false => fs::watch(WATCH_ADD, id, mask, path, None),
    };
    match result {
        Ok((number, _)) => number as c_int,
        Err(error) => fail(error),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn inotify_rm_watch(fd: c_int, number: c_int) -> c_int {
    match list(fd).and_then(|id| fs::watch(WATCH_REMOVE, id, number as u32, "", None)) {
        Ok(_) => 0,
        Err(error) => fail(error),
    }
}

/// `read` of the counter `id`.
pub fn read(id: u32, nonblock: bool, out: &mut [u8]) -> Result<usize, isize> {
    let memory = Shm::new(out.len().clamp(1, MOST))?;
    let room = out.len().min(MOST);
    loop {
        events::take(id, nonblock, &mut [0; 8])?;
        let (_, len) = fs::watch(WATCH_READ, id, 0, "", Some((&memory, room)))?;
        let len = (len as usize).min(room);
        // Another copy of this program may have been faster.
        if len > 0 {
            out[..len].copy_from_slice(&memory[..len]);
            return Ok(len);
        }
    }
}

/// `FIONREAD`: how many bytes can be read, or -1 if `fd` is something else.
#[unsafe(no_mangle)]
pub extern "C" fn __delta_watch_size(fd: c_int) -> c_int {
    let size = list(fd).and_then(|id| fs::watch(WATCH_SIZE, id, 0, "", None));
    size.map_or(-1, |(_, size)| size as c_int)
}

/// A descriptor of the counter was closed. The list goes with the last one of all programs.
pub fn closed(id: u32) {
    let gone = pipe::call(MSG_COUNTER_TIMER, id, &[]);
    if gone.is_err_and(|error| error == EBADF) {
        let _ = fs::watch(WATCH_END, id, 0, "", None);
    }
}
