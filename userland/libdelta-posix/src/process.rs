//! Starting other programs (`posix_spawn`, `fork`, `execve`), waiting for them, signals and
//! time.

use core::ffi::{CStr, c_char, c_int, c_long, c_void};
use core::fmt::{self, Write};

use libdelta::delta_abi::{START_INFO_MAX, errno as code};
use libdelta::{Shm, fs, spawn_elf_with, try_wait_pid, uptime_ms, wait_pid};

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
        self.plan.iter().flatten().filter_map(|what| match what {
            Fd::Pipe { id, write } => Some((*id, *write)),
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
/// the descriptors after `actions`. Errors are negative.
///
/// # Safety
/// C arrays and strings as `posix_spawn` takes them; `actions` has `count` steps.
unsafe fn prepare(
    name: *const c_char,
    argv: *const *const c_char,
    envp: *const *const c_char,
    actions: *const Action,
    count: c_int,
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
                let _ = write!(opened, "{fd}=o{}:{};", action.flags, path.as_str());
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
    let start = match unsafe { prepare(name, argv, envp, actions, count) } {
        Ok(start) => start,
        Err(error) => return error as c_int,
    };
    // The new program gets its own ends of the pipes.
    start.pipes().for_each(|(id, write)| pipe::share(id, write));
    files::flush_out();
    let info = &start.info.bytes[..start.info.len];
    match spawn_elf_with(start.name(), &start.program, info) {
        Ok(pid) => {
            remember(pid);
            pid as c_int
        }
        Err(error) => {
            start.pipes().for_each(|(id, write)| pipe::close(id, write));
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
const EAGAIN: isize = -11;
const ECHILD: isize = -10;

/// The status of one that ended, as `<sys/wait.h>` reads it.
fn ended(pid: usize, exit: usize, status: *mut c_int) -> c_int {
    for child in children().iter_mut().filter(|c| **c == pid) {
        *child = 0;
    }
    if !status.is_null() {
        // SAFETY: the caller passes room for the status.
        unsafe { status.write(((exit & 0xFF) << 8) as c_int) };
    }
    pid as c_int
}

/// # Safety
/// `status` is null or has room for a number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int {
    let hang = options & WNOHANG == 0;
    if pid > 0 {
        let pid = pid as usize;
        let result = if hang {
            wait_pid(pid)
        } else {
            try_wait_pid(pid)
        };
        return match result {
            Ok(exit) => ended(pid, exit, status),
            Err(EAGAIN) => 0,
            Err(error) => fail(error),
        };
    }
    // Any child: they are asked in turn.
    loop {
        let mut running = false;
        for child in *children() {
            if child == 0 {
                continue;
            }
            match try_wait_pid(child) {
                Ok(exit) => return ended(child, exit, status),
                Err(EAGAIN) => running = true,
                Err(_) => {
                    for place in children().iter_mut().filter(|c| **c == child) {
                        *place = 0;
                    }
                }
            }
        }
        if !running {
            return fail(ECHILD);
        }
        if !hang {
            return 0;
        }
        libdelta::sleep(5);
    }
}

/// # Safety
/// As [`waitpid`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn wait(status: *mut c_int) -> c_int {
    // SAFETY: the same promise.
    unsafe { waitpid(-1, status, 0) }
}

/// Copies this program. The copy gets 0, this one the process id of the copy. Both have the
/// same descriptors; shared memory is not copied.
#[unsafe(no_mangle)]
pub extern "C" fn fork() -> c_int {
    files::flush_out();
    // The copy gets its own ends of the pipes.
    files::pipe_ends().for_each(|(id, write)| pipe::share(id, write));
    match libdelta::fork() {
        Ok(0) => {
            // The children of the original are not the copy's.
            children().fill(0);
            0
        }
        Ok(pid) => {
            remember(pid);
            pid as c_int
        }
        Err(error) => {
            files::pipe_ends().for_each(|(id, write)| pipe::close(id, write));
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
    let start = match unsafe { prepare(name, argv, envp, core::ptr::null(), 0) } {
        Ok(start) => start,
        Err(error) => return fail(error),
    };
    files::flush_out();
    // The new program gets its own ends of the pipes, and this one lets go of its own.
    start.pipes().for_each(|(id, write)| pipe::share(id, write));
    files::pipe_ends().for_each(|(id, write)| pipe::close(id, write));
    let info = &start.info.bytes[..start.info.len];
    let error = libdelta::exec_elf(start.name(), &start.program, info);
    files::pipe_ends().for_each(|(id, write)| pipe::share(id, write));
    start.pipes().for_each(|(id, write)| pipe::close(id, write));
    fail(error)
}

const SIGNALS: usize = 32;
const SIG_DFL: usize = 0;
const SIG_IGN: usize = 1;
static HANDLERS: Global<[usize; SIGNALS]> = Global::new([SIG_DFL; SIGNALS]);

/// Remembers what to do on a signal. Only [`raise`] and `kill` of itself send them yet.
#[unsafe(no_mangle)]
pub extern "C" fn signal(number: c_int, handler: usize) -> usize {
    let Some(place) = usize::try_from(number)
        .ok()
        .filter(|n| (1..SIGNALS).contains(n))
    else {
        fail(code::EINVAL);
        return usize::MAX;
    };
    // SAFETY: one thread; the reference ends here.
    let handlers = unsafe { HANDLERS.get() };
    core::mem::replace(&mut handlers[place], handler)
}

#[unsafe(no_mangle)]
pub extern "C" fn raise(number: c_int) -> c_int {
    let Some(place) = usize::try_from(number)
        .ok()
        .filter(|n| (1..SIGNALS).contains(n))
    else {
        return fail(code::EINVAL);
    };
    // SAFETY: one thread; the value is copied out.
    match unsafe { HANDLERS.get() }[place] {
        SIG_IGN => 0,
        SIG_DFL => crate::exit(128 + number),
        handler => {
            // SAFETY: C gave this address as a `void (*)(int)`.
            let handler: extern "C" fn(c_int) = unsafe { core::mem::transmute(handler) };
            handler(number);
            0
        }
    }
}

/// Signal 0 asks whether the program runs; any other ends it.
#[unsafe(no_mangle)]
pub extern "C" fn kill(pid: c_int, number: c_int) -> c_int {
    if pid <= 0 {
        return fail(code::EINVAL);
    }
    if pid as usize == libdelta::getpid() {
        return raise(number);
    }
    if number == 0 {
        let mut list = [libdelta::delta_abi::ProcessInfo::default(); 64];
        let count = libdelta::processes(&mut list).unwrap_or(0);
        let found = list[..count].iter().any(|p| p.pid as usize == pid as usize);
        return if found { 0 } else { fail(-3) };
    }
    match libdelta::end_process(pid as usize) {
        Ok(_) => 0,
        Err(error) => fail(error),
    }
}

/// Seconds since 1970 from the clock of the PC, or since the start without one.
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
    let ms = uptime_ms();
    let seconds = if clock == 0 {
        now()
    } else {
        (ms / 1000) as i64
    };
    // SAFETY: the caller passes room for one `struct timespec`.
    unsafe {
        out.write(Timespec {
            tv_sec: seconds,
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
            out.write(Timespec {
                tv_sec: now(),
                tv_nsec: ((uptime_ms() % 1000) * 1000) as c_long,
            });
        }
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn sleep(seconds: u32) -> u32 {
    files::flush_out();
    libdelta::sleep(seconds as usize * 1000);
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn usleep(micro: u32) -> c_int {
    files::flush_out();
    libdelta::sleep((micro as usize).div_ceil(1000));
    0
}

/// # Safety
/// `wanted` points to a `struct timespec`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn nanosleep(wanted: *const Timespec, _left: *mut Timespec) -> c_int {
    if wanted.is_null() {
        return fail(code::EINVAL);
    }
    // SAFETY: the caller passes a `struct timespec`.
    let wanted = unsafe { &*wanted };
    files::flush_out();
    let ms = wanted.tv_sec as usize * 1000 + (wanted.tv_nsec as usize).div_ceil(1_000_000);
    libdelta::sleep(ms);
    0
}
