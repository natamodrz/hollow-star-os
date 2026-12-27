//! Starting other programs (`posix_spawn`, `fork`, `execve`), waiting for them, signals and
//! time.

use core::ffi::{CStr, c_char, c_int, c_long, c_void};
use core::fmt::{self, Write};
use core::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use libdelta::delta_abi::{
    START_INFO_MAX, SyscallId, WAIT_NO_HANG, WAIT_UNTRACED, errno as code, signal,
};
use libdelta::{Shm, fs, net, spawn_elf_with, uptime_ms};

use crate::files::{self, Fd, MOST};
use crate::info::{self, Timespec};
use crate::path::Path;
use crate::{Global, fail, pipe};

/// The start information of a new program, as the kernel takes it.
struct Info {
    bytes: [u8; START_INFO_MAX],
    len: usize,
}

impl Write for Info {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        let place = self.bytes.get_mut(self.len..end).ok_or(fmt::Error)?;
        place.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

impl Info {
    fn zero(&mut self) -> fmt::Result {
        self.write_str("\0")
    }
}

/// One step of `posix_spawn_file_actions_t`, as in `src/c/spawn.c`.
#[repr(C)]
pub struct Action {
    /// 1 close, 2 dup2, 3 open.
    kind: c_int,
    fd: c_int,
    new: c_int,
    flags: c_int,
    path: *const c_char,
}

const CHILDREN: usize = 32;
static STARTED: Global<[usize; CHILDREN]> = Global::new([0; CHILDREN]);

fn children() -> &'static mut [usize; CHILDREN] {
    // SAFETY: one thread; no caller keeps the reference across another call.
    unsafe { STARTED.get() }
}

/// Strings of a null-terminated C array.
///
/// # Safety
/// `list` is null or ends with a null pointer, and its strings end with zero.
unsafe fn strings<'a>(list: *const *const c_char) -> impl Iterator<Item = &'a CStr> {
    let mut place = list;
    core::iter::from_fn(move || {
        if place.is_null() {
            return None;
        }
        // SAFETY: the caller promises a null-terminated array.
        let item = unsafe { *place };
        if item.is_null() {
            return None;
        }
        // SAFETY: as above.
        place = unsafe { place.add(1) };
        // SAFETY: strings end with zero.
        Some(unsafe { CStr::from_ptr(item) })
    })
}

/// A program ready to start: its code, its start information and the descriptors it gets.
struct Start {
    program: Shm,
    info: Info,
    plan: [Option<Fd>; MOST],
    file: Path,
}

impl Start {
    /// The ends of pipes that the program gets.
    fn pipes(&self) -> impl Iterator<Item = (u32, bool)> + '_ {
        files::ends_of(self.plan)
    }

    /// The sockets that the program gets.
    fn sockets(&self) -> impl Iterator<Item = u32> + '_ {
        self.plan.iter().flatten().filter_map(|what| match what {
            Fd::Socket { id, .. } => Some(*id),
            _ => None,
        })
    }

    /// The name of the process, like `Hello.hsapp`.
    fn name(&self) -> &str {
        let short = self.file.as_str().trim_end_matches("/exec");
        short.rsplit('/').next().unwrap_or("program")
    }
}

/// Reads the program `name` and writes its start information: `argv`, `envp`, the folder and
/// the descriptors after `actions`. Errors are negative. `stays` says that this program goes on and
/// uses its open files at the same time.
///
/// # Safety
/// C arrays and strings as `posix_spawn` takes them; `actions` has `count` steps.
unsafe fn prepare(
    name: *const c_char,
    argv: *const *const c_char,
    envp: *const *const c_char,
    actions: *const Action,
    count: c_int,
    stays: bool,
) -> Result<Start, isize> {
    let path = crate::path::from_c(name).ok_or(code::ENOENT)?;
    let mut file = path;
    if fs::stat(path.as_str()).is_ok_and(|s| s.is_dir) {
        file = path.join("exec").ok_or(code::EINVAL)?;
    }
    let program = fs::read(file.as_str())?;
    // What each descriptor of the new program is.
    let (mut plan, mut private) = files::current_plan();
    let mut opened = Info {
        bytes: [0; START_INFO_MAX],
        len: 0,
    };
    let actions = match usize::try_from(count) {
        // SAFETY: the caller passes `count` steps.
        Ok(count) if count > 0 && !actions.is_null() => unsafe {
            core::slice::from_raw_parts(actions, count)
        },
        _ => &[],
    };
    for action in actions {
        let (fd, new) = (action.fd as usize, action.new as usize);
        if fd >= MOST || (action.kind == 2 && new >= MOST) {
            return Err(files::EBADF);
        }
        match action.kind {
            1 => plan[fd] = None,
            2 => {
                plan[new] = plan[fd];
                private[new] = false;
            }
            3 => {
                plan[fd] = None;
                // SAFETY: the path ends with zero.
                let path = unsafe { CStr::from_ptr(action.path) }
                    .to_str()
                    .unwrap_or("");
                let path = info::current().join(path).unwrap_or(info::current());
                let _ = write!(
                    opened,
                    "{fd}=o{}:{};",
                    action.flags,
                    files::Name(path.as_str())
                );
            }
            _ => return Err(code::EINVAL),
        }
    }
    // Descriptors with `FD_CLOEXEC` stay here.
    for (what, private) in plan.iter_mut().zip(private) {
        if private {
            *what = None;
        }
    }
    files::settle_all();
    if stays {
        files::share_files(&plan);
    }
    let mut info = Info {
        bytes: [0; START_INFO_MAX],
        len: 0,
    };
    let written = (|| -> fmt::Result {
        // SAFETY: the caller passes C arrays of strings.
        for argument in unsafe { strings(argv) } {
            info.write_str(argument.to_str().map_err(|_| fmt::Error)?)?;
            info.zero()?;
        }
        info.zero()?;
        // SAFETY: as above.
        for variable in unsafe { strings(envp) } {
            let variable = variable.to_str().map_err(|_| fmt::Error)?;
            if !variable.starts_with("DELTA_FDS=") && !variable.starts_with("PWD=") {
                info.write_str(variable)?;
                info.zero()?;
            }
        }
        write!(info, "PWD={}", info::current().as_str())?;
        info.zero()?;
        info.write_str("DELTA_FDS=")?;
        files::describe(&plan, &mut info);
        let opened = core::str::from_utf8(&opened.bytes[..opened.len]).map_err(|_| fmt::Error)?;
        info.write_str(opened)?;
        info.zero()?;
        info.zero()
    })();
    if written.is_err() {
        return Err(-7);
    }
    Ok(Start {
        program,
        info,
        plan,
        file,
    })
}

/// Starts the program `name` with `argv` and `envp` and the descriptors after `actions`.
/// Returns its process number, or a negative error.
///
/// # Safety
/// C arrays and strings as `posix_spawn` takes them; `actions` has `count` steps.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __delta_spawn(
    name: *const c_char,
    argv: *const *const c_char,
    envp: *const *const c_char,
    actions: *const Action,
    count: c_int,
) -> c_int {
    // SAFETY: the caller keeps the promises of `prepare`.
    let start = match unsafe { prepare(name, argv, envp, actions, count, true) } {
        Ok(start) => start,
        Err(error) => return error as c_int,
    };
    // The new program gets its own ends of the pipes, and its own uses of the sockets.
    start.pipes().for_each(|(id, write)| pipe::share(id, write));
    start.sockets().for_each(|id| {
        let _ = net::share(id);
    });
    files::flush_out();
    let info = &start.info.bytes[..start.info.len];
    match spawn_elf_with(start.name(), &start.program, info) {
        Ok(pid) => {
            start
                .pipes()
                .for_each(|(id, write)| pipe::give(id, write, pid));
            remember(pid);
            pid as c_int
        }
        Err(error) => {
            start.pipes().for_each(|(id, write)| pipe::close(id, write));
            start.sockets().for_each(|id| {
                let _ = net::close(id);
            });
            error as c_int
        }
    }
}

fn remember(pid: usize) {
    if let Some(free) = children().iter_mut().find(|c| **c == 0) {
        *free = pid;
    }
}

const WNOHANG: c_int = 1;
const WUNTRACED: c_int = 2;
const EAGAIN: isize = -11;
const ECHILD: isize = -10;

/// The status of one that ended, as `<sys/wait.h>` reads it.
fn ended(pid: usize, exit: usize, status: *mut c_int) -> c_int {
    for child in children().iter_mut().filter(|c| **c == pid) {
        *child = 0;
    }
    if !status.is_null() {
        let value = if exit & signal::SIGNALED != 0 {
            exit & 0x7F
        } else if exit & signal::STOPPED != 0 {
            (exit & 0xFF) << 8 | 0x7F
        } else {
            (exit & 0xFF) << 8
        };
        // SAFETY: the caller passes room for the status.
        unsafe { status.write(value as c_int) };
    }
    pid as c_int
}

/// # Safety
/// `status` is null or has room for a number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int {
    let mut flags = 0;
    if options & WNOHANG != 0 {
        flags |= WAIT_NO_HANG;
    }
    if options & WUNTRACED != 0 {
        flags |= WAIT_UNTRACED;
    }
    // Groups are not told apart: 0 and -group wait for any child, as -1 does.
    let target = pid.max(0) as usize;
    files::settle_shared();
    let mut found = 0usize;
    let args = [target, flags, &raw mut found as usize, 0];
    // SAFETY: the kernel writes one number to `found`.
    match unsafe { libdelta::syscall(SyscallId::WaitPid, args) } {
        Ok(exit) => ended(if pid > 0 { pid as usize } else { found }, exit, status),
        Err(EAGAIN) => 0,
        Err(code::ENOENT | code::EPERM) => fail(ECHILD),
        Err(error) => fail(error),
    }
}

/// # Safety
/// As [`waitpid`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wait(status: *mut c_int) -> c_int {
    // SAFETY: the same promise.
    unsafe { waitpid(-1, status, 0) }
}

unsafe extern "C" {
    /// `src/c/stdio.c`: no other thread uses a `FILE` any more.
    fn __delta_streams_forked();
}

/// Copies this program. The copy gets 0, this one the process id of the copy. Both have the
/// same descriptors, and share the memory of `MAP_SHARED`; other shared memory is not copied.
#[unsafe(no_mangle)]
pub extern "C" fn fork() -> c_int {
    files::flush_out();
    files::share_all();
    crate::memory::before_fork();
    // The copy gets its own ends of the pipes.
    files::pipe_ends().for_each(|(id, write)| pipe::share(id, write));
    files::sockets().for_each(|id| {
        let _ = net::share(id);
    });
    match libdelta::fork() {
        Ok(0) => {
            // Everything that asks `svc.pipe` comes after this.
            pipe::forked();
            // The children of the original are not the copy's.
            children().fill(0);
            // Before anything else gets memory, as it needs the same addresses.
            crate::memory::forked();
            files::forked();
            crate::pthread::forked();
            // SAFETY: the copy has one thread, and it is here.
            unsafe { __delta_streams_forked() };
            0
        }
        Ok(pid) => {
            files::pipe_ends().for_each(|(id, write)| pipe::give(id, write, pid));
            remember(pid);
            pid as c_int
        }
        Err(error) => {
            crate::memory::fork_failed();
            files::pipe_ends().for_each(|(id, write)| pipe::close(id, write));
            files::sockets().for_each(|id| {
                let _ = net::close(id);
            });
            fail(error)
        }
    }
}

/// Like [`fork`]: the copy has its own memory, which is all that differs from `vfork`.
#[unsafe(no_mangle)]
pub extern "C" fn vfork() -> c_int {
    fork()
}

/// Replaces this program by `name`, keeping the process id and the descriptors without
/// `FD_CLOEXEC`. Returns only on errors.
///
/// # Safety
/// C strings and arrays as `execve` takes them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn execve(
    name: *const c_char,
    argv: *const *const c_char,
    envp: *const *const c_char,
) -> c_int {
    // SAFETY: the caller passes C strings and arrays.
    let start = match unsafe { prepare(name, argv, envp, core::ptr::null(), 0, false) } {
        Ok(start) => start,
        Err(error) => return fail(error),
    };
    files::flush_out();
    // The new program gets its own ends of the pipes, and this one lets go of its own.
    start.pipes().for_each(|(id, write)| pipe::share(id, write));
    files::pipe_ends().for_each(|(id, write)| pipe::close(id, write));
    start.sockets().for_each(|id| {
        let _ = net::share(id);
    });
    files::sockets().for_each(|id| {
        let _ = net::close(id);
    });
    let info = &start.info.bytes[..start.info.len];
    let error = libdelta::exec_elf(start.name(), &start.program, info);
    files::pipe_ends().for_each(|(id, write)| pipe::share(id, write));
    start.pipes().for_each(|(id, write)| pipe::close(id, write));
    files::sockets().for_each(|id| {
        let _ = net::share(id);
    });
    start.sockets().for_each(|id| {
        let _ = net::close(id);
    });
    fail(error)
}

/// Seconds since 1970 from the clock of the PC, or since the start without one.
/// Milliseconds since 1970. The clock chip only has whole seconds, so its time is tied to the
/// uptime clock: the time moves on smoothly inside a second and never goes back, which waits
/// with a deadline (`pthread_cond_timedwait`, `sem_timedwait`) need. The clock chip is read
/// again every second, and a change of the clock (settings, NTP) is followed when the two differ
/// by more than a second.
pub fn realtime_ms() -> i64 {
    const UNSET: i64 = i64::MIN;
    static OFFSET: AtomicI64 = AtomicI64::new(UNSET);
    static CHECKED: AtomicU64 = AtomicU64::new(0);
    let up = uptime_ms();
    let mut offset = OFFSET.load(Ordering::Relaxed);
    if offset == UNSET || up.saturating_sub(CHECKED.load(Ordering::Relaxed)) >= 1000 {
        CHECKED.store(up, Ordering::Relaxed);
        let chip = now().saturating_mul(1000);
        let guess = offset.wrapping_add(up as i64);
        // The chip shows the second that began; the time may be up to a second further.
        if offset == UNSET || guess < chip - 1000 || guess > chip + 2000 {
            offset = chip - up as i64;
            OFFSET.store(offset, Ordering::Relaxed);
        }
    }
    offset + up as i64
}

pub fn now() -> i64 {
    let Some(clock) = libdelta::clock() else {
        return (uptime_ms() / 1000) as i64;
    };
    let (year, month, day) = (
        i64::from(clock.year),
        i64::from(clock.month),
        i64::from(clock.day),
    );
    // Days since 1970 of the civil date (proleptic Gregorian).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let of_era = y - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let of_era_days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    let days = era * 146_097 + of_era_days - 719_468;
    days * 86400
        + i64::from(clock.hour) * 3600
        + i64::from(clock.minute) * 60
        + i64::from(clock.second)
}

/// # Safety
/// `out` is null or has room for one number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn time(out: *mut i64) -> i64 {
    let now = now();
    if !out.is_null() {
        // SAFETY: the caller passes room for one number.
        unsafe { out.write(now) };
    }
    now
}

/// `CLOCK_REALTIME` (0) is the clock of the PC, others count from the start.
///
/// # Safety
/// `out` has room for a `struct timespec`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn clock_gettime(clock: c_int, out: *mut Timespec) -> c_int {
    if out.is_null() {
        return fail(code::EINVAL);
    }
    let ms = if clock == 0 {
        realtime_ms().max(0) as u64
    } else {
        uptime_ms()
    };
    // SAFETY: the caller passes room for one `struct timespec`.
    unsafe {
        out.write(Timespec {
            tv_sec: (ms / 1000) as i64,
            tv_nsec: ((ms % 1000) * 1_000_000) as c_long,
        });
    }
    0
}

/// # Safety
/// `out` is null or has room for a `struct timeval`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gettimeofday(out: *mut Timespec, _zone: *mut c_void) -> c_int {
    if !out.is_null() {
        // SAFETY: `struct timeval` has the same layout, with microseconds.
        unsafe {
            let ms = realtime_ms().max(0);
            out.write(Timespec {
                tv_sec: ms / 1000,
                tv_nsec: ((ms % 1000) * 1000) as c_long,
            });
        }
    }
    0
}

/// Ends early when a signal is caught (`SIGALRM`, Ctrl+C in a shell that waits): returns the
/// seconds that were left.
#[unsafe(no_mangle)]
pub extern "C" fn sleep(seconds: u32) -> u32 {
    files::flush_out();
    libdelta::sleep_or_signal(seconds as usize * 1000).div_ceil(1000) as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn usleep(micro: u32) -> c_int {
    files::flush_out();
    match libdelta::sleep_or_signal((micro as usize).div_ceil(1000)) {
        0 => 0,
        _ => fail(code::EINTR),
    }
}

/// # Safety
/// `wanted` points to a `struct timespec`, `left` is null or can be written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nanosleep(wanted: *const Timespec, left: *mut Timespec) -> c_int {
    if wanted.is_null() {
        return fail(code::EINVAL);
    }
    // SAFETY: the caller passes a `struct timespec`.
    let wanted = unsafe { &*wanted };
    if wanted.tv_sec < 0 || !(0..1_000_000_000).contains(&wanted.tv_nsec) {
        return fail(code::EINVAL);
    }
    files::flush_out();
    let ms = (wanted.tv_sec as u64)
        .saturating_mul(1000)
        .saturating_add((wanted.tv_nsec as u64).div_ceil(1_000_000));
    let ms = usize::try_from(ms).unwrap_or(usize::MAX);
    match libdelta::sleep_or_signal(ms) {
        0 => 0,
        rest => {
            if !left.is_null() {
                // SAFETY: the caller passes a writable `struct timespec`.
                unsafe {
                    left.write(Timespec {
                        tv_sec: (rest / 1000) as i64,
                        tv_nsec: (rest % 1000 * 1_000_000) as c_long,
                    })
                };
            }
            fail(code::EINTR)
        }
    }
}
