//! `eventfd` and `timerfd` (numbers in `svc.pipe`), and `epoll` over `poll`.
//!
//! The list of an `epoll` descriptor belongs to this program; a program started with `exec` does
//! not get it. `EPOLLET` reports an event again after something new came or after the program has
//! read or written in between.

use core::ffi::{c_int, c_void};
use core::sync::atomic::{AtomicBool, Ordering};

use libdelta::delta_abi::{
    COUNTER_EVENT, COUNTER_SEMAPHORE, COUNTER_TIMER, MSG_COUNTER_ADD, MSG_COUNTER_NEW,
    MSG_COUNTER_TAKE, MSG_COUNTER_TIMER, PIPE_NOW, errno as code,
};
use libdelta::uptime_ms;

use crate::files::{self, EBADF, Fd, MOST};
use crate::info::Timespec;
use crate::socket::{self, POLLERR, POLLHUP, POLLIN, POLLOUT, Pollfd};
use crate::{Global, fail, local, memory, pipe, process};

const NONBLOCK: c_int = 0o4000;
const CLOEXEC: c_int = 0o2000000;

// `eventfd` and `timerfd`.

fn counter(kind: u32, value: u64, flags: c_int) -> c_int {
    let mut data = [0; 12];
    data[..4].copy_from_slice(&kind.to_le_bytes());
    data[4..].copy_from_slice(&value.to_le_bytes());
    let id = match pipe::call(MSG_COUNTER_NEW, 0, &data) {
        Ok(reply) => reply.flags,
        Err(error) => return fail(error),
    };
    let what = Fd::Counter {
        id,
        nonblock: flags & NONBLOCK != 0,
    };
    files::add_or_close(what, flags & CLOEXEC != 0)
}

/// A number that counts up with every `write` and is empty after a `read`.
#[unsafe(no_mangle)]
pub extern "C" fn eventfd(value: u32, flags: c_int) -> c_int {
    const EFD_SEMAPHORE: c_int = 1;
    let kind = match flags & EFD_SEMAPHORE {
        0 => COUNTER_EVENT,
        _ => COUNTER_SEMAPHORE,
    };
    counter(kind, value.into(), flags)
}

/// `read` of a counter.
pub fn take(id: u32, nonblock: bool, out: &mut [u8]) -> Result<usize, isize> {
    let out = out.get_mut(..8).ok_or(code::EINVAL)?;
    let mode = if nonblock { PIPE_NOW as u8 } else { 0 };
    let reply = pipe::call(MSG_COUNTER_TAKE, id, &[mode])?;
    out.copy_from_slice(&reply.data[..8]);
    Ok(8)
}

/// `write` to a counter.
pub fn add(id: u32, nonblock: bool, bytes: &[u8]) -> Result<usize, isize> {
    let mut data = [0; 9];
    data[..8].copy_from_slice(bytes.get(..8).ok_or(code::EINVAL)?);
    if data[..8] == [0xFF; 8] {
        return Err(code::EINVAL);
    }
    data[8] = if nonblock { PIPE_NOW as u8 } else { 0 };
    pipe::call(MSG_COUNTER_ADD, id, &data).map(|_| 8)
}

const CLOCK_REALTIME: c_int = 0;

/// A timer to read and to wait for. The clock is kept as its first value.
#[unsafe(no_mangle)]
pub extern "C" fn timerfd_create(clock: c_int, flags: c_int) -> c_int {
    match clock {
        // `CLOCK_BOOTTIME` is the same as `CLOCK_MONOTONIC` here.
        0 | 1 | 7 => counter(COUNTER_TIMER, clock as u64, flags),
        _ => fail(code::EINVAL),
    }
}

/// `struct itimerspec`.
#[repr(C)]
pub struct Times {
    interval: Timespec,
    value: Timespec,
}

/// Whole milliseconds, not less than asked for.
fn milliseconds(time: &Timespec) -> Option<u64> {
    let nanoseconds = u64::try_from(time.tv_nsec)
        .ok()
        .filter(|n| *n < 1_000_000_000)?;
    let seconds = u64::try_from(time.tv_sec).ok()?;
    seconds
        .checked_mul(1000)?
        .checked_add(nanoseconds.div_ceil(1_000_000))
}

fn time_of(ms: u64) -> Timespec {
    Timespec {
        tv_sec: (ms / 1000) as i64,
        tv_nsec: (ms % 1000 * 1_000_000) as core::ffi::c_long,
    }
}

/// Asks a timer, or sets it. Returns the times before and the clock.
fn timer(fd: c_int, times: Option<(u64, u64)>) -> Result<(Times, c_int), isize> {
    let id = match files::get(fd) {
        Some(Fd::Counter { id, .. }) => id,
        Some(_) => return Err(code::EINVAL),
        None => return Err(EBADF),
    };
    let mut data = [0; 16];
    let mut len = 0;
    if let Some((next, every)) = times {
        data[..8].copy_from_slice(&next.to_le_bytes());
        data[8..].copy_from_slice(&every.to_le_bytes());
        len = data.len();
    }
    let reply = pipe::call(MSG_COUNTER_TIMER, id, &data[..len])?;
    let (next, every) = (pipe::long(&reply, 0), pipe::long(&reply, 8));
    let left = match next {
        0 => 0,
        _ => next.saturating_sub(uptime_ms()).max(1),
    };
    let times = Times {
        interval: time_of(every),
        value: time_of(left),
    };
    Ok((times, c_int::from(reply.data[16])))
}

/// # Safety
/// `new` is valid; `old` is null or has room.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn timerfd_settime(
    fd: c_int,
    flags: c_int,
    new: *const Times,
    old: *mut Times,
) -> c_int {
    const ABSOLUTE: c_int = 1;
    // SAFETY: the caller passes valid times or null.
    let Some(new) = (unsafe { new.as_ref() }) else {
        return fail(code::EINVAL);
    };
    let (Some(value), Some(every)) = (milliseconds(&new.value), milliseconds(&new.interval)) else {
        return fail(code::EINVAL);
    };
    let set = || {
        let (_, clock) = timer(fd, None)?;
        let now = uptime_ms();
        let next = match value {
            0 => 0,
            _ if flags & ABSOLUTE == 0 => now.saturating_add(value),
            _ if clock == CLOCK_REALTIME => {
                let start = process::realtime_ms() - now as i64;
                (value as i64).saturating_sub(start).max(1) as u64
            }
            _ => value,
        };
        timer(fd, Some((next, every)))
    };
    match set() {
        Ok((times, _)) => {
            if !old.is_null() {
                // SAFETY: the caller passes room.
                unsafe { old.write(times) };
            }
            0
        }
        Err(error) => fail(error),
    }
}

/// # Safety
/// `out` has room for the times.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn timerfd_gettime(fd: c_int, out: *mut Times) -> c_int {
    match timer(fd, None) {
        Ok(_) if out.is_null() => fail(code::EINVAL),
        Ok((times, _)) => {
            // SAFETY: the caller passes room.
            unsafe { out.write(times) };
            0
        }
        Err(error) => fail(error),
    }
}

// `epoll`.

const EPOLLRDHUP: u32 = 0x2000;
const EPOLLONESHOT: u32 = 1 << 30;
const EPOLLET: u32 = 1 << 31;
/// How many `epoll` descriptors a program can have.
const LISTS: usize = 8;
/// An `epoll` in another one, and so on.
const DEEPEST: usize = 4;
/// Another thread may change the list while one waits.
const SLICE_MS: u64 = 250;

/// `struct epoll_event`.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Event {
    events: u32,
    data: u64,
}

#[derive(Clone, Copy)]
struct Interest {
    fd: c_int,
    events: u32,
    data: u64,
    /// `EPOLLET`: reported, and neither read nor written since.
    seen: i16,
    /// The number of `svc.pipe` for what had arrived then.
    arrived: u32,
    /// `EPOLLONESHOT`: reported, until `EPOLL_CTL_MOD`.
    off: bool,
}

#[derive(Clone, Copy)]
struct List {
    /// Room for [`MOST`] entries, or null for an unused list.
    entries: *mut Interest,
    count: usize,
    users: usize,
}

static LISTS_OF_ALL: Global<[List; LISTS]> = Global::new(
    [List {
        entries: core::ptr::null_mut(),
        count: 0,
        users: 0,
    }; LISTS],
);
/// Whether some entry has [`EPOLLET`], so that `read` and `write` must tell.
static EDGES: AtomicBool = AtomicBool::new(false);

impl List {
    fn entries(&mut self) -> &mut [Interest] {
        if self.users == 0 {
            return &mut [];
        }
        // SAFETY: a used list has room for `MOST` entries, of which the first `count` are written.
        unsafe { core::slice::from_raw_parts_mut(self.entries, self.count) }
    }
}

fn lists() -> &'static mut [List; LISTS] {
    // SAFETY: as for the table of descriptors: no caller keeps the reference across another call.
    unsafe { LISTS_OF_ALL.get() }
}

#[unsafe(no_mangle)]
pub extern "C" fn epoll_create1(flags: c_int) -> c_int {
    let Some(slot) = lists().iter().position(|list| list.users == 0) else {
        return fail(-24);
    };
    if lists()[slot].entries.is_null() {
        let entries = memory::malloc(MOST * size_of::<Interest>());
        if entries.is_null() {
            return fail(code::ENOMEM);
        }
        lists()[slot].entries = entries.cast();
    }
    (lists()[slot].count, lists()[slot].users) = (0, 1);
    files::add_or_close(Fd::Epoll(slot), flags & CLOEXEC != 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn epoll_create(size: c_int) -> c_int {
    if size <= 0 {
        return fail(code::EINVAL);
    }
    epoll_create1(0)
}

pub fn share(slot: usize) {
    lists()[slot].users += 1;
}

pub fn close(slot: usize) {
    lists()[slot].users -= 1;
}

/// A descriptor was closed.
pub fn forget(fd: c_int) {
    for list in lists() {
        if let Some(place) = list.entries().iter().position(|entry| entry.fd == fd) {
            remove(list, place);
        }
    }
}

fn remove(list: &mut List, place: usize) {
    let last = list.count - 1;
    list.entries().swap(place, last);
    list.count = last;
}

/// The program has read (`POLLIN`) or written (`POLLOUT`) something: the next event is a new one.
pub fn touched(fd: c_int, what: i16) {
    if !EDGES.load(Ordering::Relaxed) {
        return;
    }
    let same = files::get(fd);
    for list in lists() {
        for entry in list.entries() {
            if entry.fd == fd || (same.is_some() && files::get(entry.fd) == same) {
                entry.seen &= !what;
            }
        }
    }
}

/// # Safety
/// `event` is valid, or null for `EPOLL_CTL_DEL`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn epoll_ctl(
    epoll: c_int,
    what: c_int,
    fd: c_int,
    event: *const Event,
) -> c_int {
    const ADD: c_int = 1;
    const DELETE: c_int = 2;
    const CHANGE: c_int = 3;
    let slot = match files::get(epoll) {
        Some(Fd::Epoll(slot)) => slot,
        Some(_) => return fail(code::EINVAL),
        None => return fail(EBADF),
    };
    match files::get(fd) {
        None => return fail(EBADF),
        Some(Fd::Epoll(other)) if other == slot => return fail(code::EINVAL),
        // As on Linux: they are always ready.
        Some(Fd::File(_) | Fd::Memory { .. }) => return fail(code::EPERM),
        Some(_) => {}
    }
    let list = &mut lists()[slot];
    let place = list.entries().iter().position(|entry| entry.fd == fd);
    if what == DELETE {
        return match place {
            Some(place) => {
                remove(list, place);
                0
            }
            None => fail(code::ENOENT),
        };
    }
    // SAFETY: the caller passes a valid event or null.
    let Some(event) = (unsafe { event.as_ref() }) else {
        return fail(code::EFAULT);
    };
    let entry = Interest {
        fd,
        events: event.events,
        data: event.data,
        seen: 0,
        arrived: 0,
        off: false,
    };
    if entry.events & EPOLLET != 0 {
        EDGES.store(true, Ordering::Relaxed);
    }
    match (what, place) {
        (ADD, Some(_)) => return fail(-17),
        // The descriptors are different, so there is always room.
        (ADD, None) => {
            // SAFETY: the list has room for `MOST` entries.
            unsafe { list.entries.add(list.count).write(entry) };
            list.count += 1;
        }
        (CHANGE, Some(place)) => list.entries()[place] = entry,
        (CHANGE, None) => return fail(code::ENOENT),
        _ => return fail(code::EINVAL),
    }
    0
}

/// What `poll` is asked for a list, in the same order.
struct Question {
    fds: [Pollfd; MOST],
    arrived: [u32; MOST],
    count: usize,
}

impl Question {
    const EMPTY: Self = Self {
        fds: [const {
            Pollfd {
                fd: -1,
                events: 0,
                revents: 0,
            }
        }; MOST],
        arrived: [0; MOST],
        count: 0,
    };

    fn of(slot: usize) -> Self {
        let mut question = Self::EMPTY;
        let list = &mut lists()[slot];
        question.count = list.count;
        for (place, entry) in question.fds.iter_mut().zip(list.entries()) {
            // `poll` skips negative ones.
            place.fd = if entry.off { -1 } else { entry.fd };
            place.events = (entry.events & 0xFF) as i16;
        }
        question
    }

    fn ask(&mut self, end: Option<u64>) -> Result<c_int, isize> {
        let count = self.count;
        socket::wait(&mut self.fds[..count], &mut self.arrived[..count], end)
    }

    /// The events of the entry `place` that the program does not know yet.
    fn news(&self, place: usize, entry: &Interest) -> i16 {
        let events = self.fds[place].revents;
        if entry.events & EPOLLET == 0 {
            return events;
        }
        let mut known = entry.seen;
        // Only `svc.pipe` tells whether more has come; else it is better to say it once more.
        if self.arrived[place] != entry.arrived || local::wanted(&self.fds[place]).is_none() {
            known &= !POLLIN;
        }
        events & !known
    }
}

/// Whether an `epoll` descriptor can be read, for `poll`.
pub fn ready(slot: usize) -> bool {
    static DEPTH: Global<usize> = Global::new(0);
    // SAFETY: as for the lists; the reference is not kept.
    let depth = unsafe { *DEPTH.get() };
    if depth == DEEPEST {
        return false;
    }
    // SAFETY: as above.
    unsafe { *DEPTH.get() = depth + 1 };
    let mut question = Question::of(slot);
    let found = question.ask(Some(0)).is_ok_and(|count| count > 0) && {
        let entries = lists()[slot].entries();
        let mut places = entries.iter().enumerate();
        places.any(|(place, entry)| place < question.count && question.news(place, entry) != 0)
    };
    // SAFETY: as above.
    unsafe { *DEPTH.get() = depth };
    found
}

fn wait(slot: usize, out: &mut [Event], end: Option<u64>) -> Result<usize, isize> {
    loop {
        let now = uptime_ms();
        let left = end.map(|end| end.saturating_sub(now));
        let mut question = Question::of(slot);
        let edges = lists()[slot]
            .entries()
            .iter()
            .any(|entry| entry.seen != 0 && !entry.off);
        let slice = now + left.unwrap_or(SLICE_MS).min(SLICE_MS);
        question.ask(Some(if edges { 0 } else { slice }))?;
        let mut count = 0;
        let mut known = false;
        for place in 0..question.count {
            let asked = &question.fds[place];
            let Some(entry) = lists()[slot].entries().get_mut(place) else {
                break;
            };
            if asked.fd != entry.fd || asked.revents == 0 {
                continue;
            }
            if count == out.len() {
                break;
            }
            let news = question.news(place, entry);
            if news == 0 {
                known = true;
                continue;
            }
            let mut events = news as u16 as u32;
            if news & POLLHUP != 0 {
                events |= entry.events & EPOLLRDHUP;
            }
            out[count] = Event {
                events,
                data: entry.data,
            };
            count += 1;
            if entry.events & EPOLLET != 0 {
                entry.seen |= news & (POLLIN | POLLOUT | POLLERR | POLLHUP);
                entry.arrived = question.arrived[place];
            }
            entry.off = entry.events & EPOLLONESHOT != 0;
        }
        if count > 0 || left == Some(0) {
            return Ok(count);
        }
        if known {
            // `poll` would return at once for what the program knows, so only the others can be
            // waited for, and what arrives there is looked for again soon.
            for place in question.fds[..question.count].iter_mut() {
                if place.revents != 0 {
                    place.fd = -1;
                }
            }
            question.ask(Some(now + left.unwrap_or(10).min(10)))?;
        } else if edges {
            question.ask(Some(slice))?;
        }
    }
}

/// For programs whose threads share a list (`lin-compat`): waits at most `ms` milliseconds (without
/// a limit if negative) until something may be new, and takes nothing. It may return too early, so
/// the caller looks with [`epoll_wait`], with a lock around it.
#[unsafe(no_mangle)]
pub extern "C" fn delta_epoll_look(epoll: c_int, ms: c_int) -> c_int {
    let Some(Fd::Epoll(slot)) = files::get(epoll) else {
        return fail(EBADF);
    };
    let left = u64::try_from(ms).unwrap_or(SLICE_MS).min(SLICE_MS);
    let mut question = Question::of(slot);
    let mut slice = left;
    if lists()[slot].entries().iter().any(|entry| entry.seen != 0) {
        if let Err(error) = question.ask(Some(0)) {
            return fail(error);
        }
        let entries = lists()[slot].entries();
        for (place, entry) in entries.iter().enumerate().take(question.count) {
            if question.fds[place].revents == 0 {
                continue;
            }
            if question.news(place, entry) != 0 {
                return 0;
            }
            // `poll` would return at once for what the program knows, as in `wait`.
            question.fds[place].fd = -1;
            slice = left.min(10);
        }
    }
    match question.ask(Some(uptime_ms() + slice)) {
        Ok(_) => 0,
        Err(error) => fail(error),
    }
}

/// # Safety
/// `events` has room for `most` events.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn epoll_wait(
    epoll: c_int,
    events: *mut Event,
    most: c_int,
    timeout_ms: c_int,
) -> c_int {
    let slot = match files::get(epoll) {
        Some(Fd::Epoll(slot)) => slot,
        Some(_) => return fail(code::EINVAL),
        None => return fail(EBADF),
    };
    if most <= 0 || events.is_null() {
        return fail(code::EINVAL);
    }
    // SAFETY: the caller passes the room; events are only numbers.
    let out = unsafe { core::slice::from_raw_parts_mut(events, (most as usize).min(MOST)) };
    let end = (timeout_ms >= 0).then(|| uptime_ms() + timeout_ms as u64);
    match wait(slot, out, end) {
        Ok(count) => count as c_int,
        Err(error) => fail(error),
    }
}

/// `epoll_wait` with other blocked signals meanwhile.
///
/// # Safety
/// As [`epoll_wait`]; `mask` is null or a valid set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn epoll_pwait(
    epoll: c_int,
    events: *mut Event,
    most: c_int,
    timeout_ms: c_int,
    mask: *const c_void,
) -> c_int {
    const SETMASK: c_int = 2;
    let mut old = 0;
    if !mask.is_null() {
        // SAFETY: the caller passes a valid set.
        unsafe { crate::signal::sigprocmask(SETMASK, mask.cast(), &raw mut old) };
    }
    // SAFETY: the caller's promise.
    let result = unsafe { epoll_wait(epoll, events, most, timeout_ms) };
    if !mask.is_null() {
        // SAFETY: `old` is a valid set.
        unsafe { crate::signal::sigprocmask(SETMASK, &raw const old, core::ptr::null_mut()) };
    }
    result
}
