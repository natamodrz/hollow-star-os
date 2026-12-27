//! Signals and process groups. The kernel keeps which signals are caught, ignored and blocked;
//! this file keeps the handlers. The kernel starts [`__delta_signal_entry`] on the program's
//! stack, which calls the handler and gives the saved registers back with `SignalReturn`.

use core::arch::global_asm;
use core::ffi::{c_int, c_ulong};

use libdelta::delta_abi::signal::{self as sig, bit};
use libdelta::delta_abi::{SyscallId, errno as code};

use crate::{Global, fail};

const SIG_DFL: usize = 0;
const SIG_IGN: usize = 1;
const SIG_ERR: usize = usize::MAX;
// As in `include/signal.h`.
const SA_RESTART: c_int = 0x1000_0000;
const SA_NODEFER: c_int = 0x4000_0000;
const SA_RESETHAND: c_int = 0x8000_0000_u32 as c_int;

/// `struct sigaction` of `include/signal.h`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Action {
    handler: usize,
    mask: c_ulong,
    flags: c_int,
}

const DEFAULT: Action = Action {
    handler: SIG_DFL,
    mask: 0,
    flags: 0,
};

static ACTIONS: Global<[Action; sig::COUNT as usize]> = Global::new([DEFAULT; sig::COUNT as usize]);

fn actions() -> &'static mut [Action; sig::COUNT as usize] {
    // SAFETY: programs in C have one thread. A handler may run while `sigaction` writes an entry,
    // but every entry holds plain numbers, and no caller keeps the reference.
    unsafe { ACTIONS.get() }
}

unsafe extern "C" {
    /// Below: the code that the kernel starts for a signal.
    fn __delta_signal_entry();
}

#[cfg(target_arch = "x86_64")]
global_asm!(
    ".global __delta_signal_entry",
    "__delta_signal_entry:",
    // rdi = signal, rsi = saved registers, which lie at the stack pointer.
    "    mov rbx, rsi",
    "    and rsp, -16",
    "    call {dispatch}",
    "    mov rdi, rbx",
    "    mov eax, {back}",
    "    int 0x80",
    "    ud2",
    dispatch = sym __delta_signal_dispatch,
    back = const SyscallId::SignalReturn as usize,
);

#[cfg(target_arch = "x86")]
global_asm!(
    ".global __delta_signal_entry",
    "__delta_signal_entry:",
    // eax = signal, edx = saved registers, which lie at the stack pointer.
    "    mov ebx, edx",
    "    and esp, -16",
    "    sub esp, 12",
    "    push eax",
    "    call {dispatch}",
    "    mov eax, {back}",
    "    int 0x80",
    "    ud2",
    dispatch = sym __delta_signal_dispatch,
    back = const SyscallId::SignalReturn as usize,
);

/// How many handlers have run: `poll` and `select` end with `EINTR` when it changes.
static HANDLED: Global<usize> = Global::new(0);

pub fn handled() -> usize {
    // SAFETY: programs in C have one thread; handlers only add.
    unsafe { core::ptr::read_volatile(HANDLED.get()) }
}

/// Runs the handler of signal `number`; the kernel has blocked the signal meanwhile.
extern "C" fn __delta_signal_dispatch(number: c_int) {
    // SAFETY: as in `handled`.
    unsafe { *HANDLED.get() += 1 };
    let Some(action) = actions().get(number as usize).copied() else {
        return;
    };
    if action.flags & SA_RESETHAND != 0 {
        actions()[number as usize] = DEFAULT;
        tell_kernel();
    }
    let mut block = low(action.mask);
    if action.flags & SA_NODEFER != 0 {
        mask(sig::UNBLOCK, bit(number as u32));
        block &= !bit(number as u32);
    }
    if block != 0 {
        mask(sig::BLOCK, block);
    }
    if action.handler > SIG_IGN {
        // SAFETY: C gave this address as a `void (*)(int)`.
        let handler: extern "C" fn(c_int) = unsafe { core::mem::transmute(action.handler) };
        handler(number);
    }
}

fn syscall(id: SyscallId, args: [usize; 4]) -> Result<usize, isize> {
    // SAFETY: the arguments are numbers, or addresses that the callers checked.
    unsafe { libdelta::syscall(id, args) }
}

/// Gives the kernel the caught and ignored signals.
fn tell_kernel() {
    let (mut caught, mut ignored, mut restart) = (0, 0, 0);
    for (n, action) in actions().iter().enumerate().skip(1) {
        match action.handler {
            SIG_DFL => {}
            SIG_IGN => ignored |= bit(n as u32),
            _ => caught |= bit(n as u32),
        }
        if action.flags & SA_RESTART != 0 {
            restart |= bit(n as u32);
        }
    }
    let entry = __delta_signal_entry as *const () as usize;
    let args = [entry, caught as usize, ignored as usize, restart as usize];
    let _ = syscall(SyscallId::SignalSetup, args);
}

fn mask(how: usize, mask: u32) -> u32 {
    syscall(SyscallId::SignalMask, [how, mask as usize, 0, 0]).unwrap_or(0) as u32
}

/// Holds all signals back until [`unblock`] gets the result.
pub fn block_all() -> u32 {
    mask(sig::BLOCK, u32::MAX)
}

pub fn unblock(before: u32) {
    mask(sig::SET_MASK, before);
}

/// Signals of a `sigset_t`, which is 32 bits wide on `x86` and 64 on `x86_64`.
#[allow(clippy::unnecessary_cast)]
fn low(set: c_ulong) -> u32 {
    set as u32
}

fn valid(number: c_int) -> Option<usize> {
    usize::try_from(number)
        .ok()
        .filter(|n| (1..sig::COUNT as usize).contains(n))
}

/// # Safety
/// `new` and `old` are null or point to a `struct sigaction`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sigaction(number: c_int, new: *const Action, old: *mut Action) -> c_int {
    let Some(n) = valid(number) else {
        return fail(code::EINVAL);
    };
    let before = actions()[n];
    if !new.is_null() {
        if n == sig::KILL as usize || n == sig::STOP as usize {
            return fail(code::EINVAL);
        }
        // SAFETY: the caller passes a `struct sigaction`.
        actions()[n] = unsafe { new.read() };
        tell_kernel();
    }
    if !old.is_null() {
        // SAFETY: as above.
        unsafe { old.write(before) };
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn signal(number: c_int, handler: usize) -> usize {
    let new = Action {
        handler,
        mask: 0,
        flags: SA_RESTART,
    };
    let mut old = DEFAULT;
    // SAFETY: both point to local values.
    match unsafe { sigaction(number, &new, &mut old) } {
        0 => old.handler,
        _ => SIG_ERR,
    }
}

/// # Safety
/// `set` and `old` are null or point to a `sigset_t`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sigprocmask(how: c_int, set: *const c_ulong, old: *mut c_ulong) -> c_int {
    let previous = if set.is_null() {
        mask(sig::BLOCK, 0)
    } else {
        // SAFETY: the caller passes a `sigset_t`.
        let set = low(unsafe { set.read() });
        match syscall(SyscallId::SignalMask, [how as usize, set as usize, 0, 0]) {
            Ok(previous) => previous as u32,
            Err(error) => return fail(error),
        }
    };
    if !old.is_null() {
        // SAFETY: as above.
        unsafe { old.write(c_ulong::from(previous)) };
    }
    0
}

/// # Safety
/// `set` points to a `sigset_t`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sigsuspend(set: *const c_ulong) -> c_int {
    // SAFETY: the caller passes a `sigset_t`.
    let set = unsafe { set.read() } as usize;
    let result = syscall(SyscallId::SignalWait, [set, 0, 0, 0]);
    fail(result.err().unwrap_or(code::EINTR))
}

#[unsafe(no_mangle)]
pub extern "C" fn pause() -> c_int {
    let blocked = c_ulong::from(mask(sig::BLOCK, 0));
    // SAFETY: a local value.
    unsafe { sigsuspend(&blocked) }
}

/// `pid` > 0: one process; 0: the caller's group; -1: also the caller's group; < -1: group
/// `-pid`.
#[unsafe(no_mangle)]
pub extern "C" fn kill(pid: c_int, number: c_int) -> c_int {
    if number != 0 && valid(number).is_none() {
        return fail(code::EINVAL);
    }
    let target = if pid == -1 { 0 } else { pid as isize };
    match libdelta::send_signal(target, number as u32) {
        Ok(_) => 0,
        Err(error) => fail(error),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn killpg(group: c_int, number: c_int) -> c_int {
    if group <= 0 {
        return fail(code::EINVAL);
    }
    kill(-group, number)
}

/// Nobody reads what this program writes: as on other systems it ends without a word, unless it
/// handles or ignores `SIGPIPE`. Then it gets `EPIPE`.
pub fn nobody_reads() {
    let _ = libdelta::send_signal(libdelta::getpid() as isize, sig::PIPE);
}

/// The handler runs before the kernel returns from sending.
#[unsafe(no_mangle)]
pub extern "C" fn raise(number: c_int) -> c_int {
    kill(libdelta::getpid() as c_int, number)
}

#[unsafe(no_mangle)]
pub extern "C" fn getpgid(pid: c_int) -> c_int {
    match libdelta::process_group(pid.max(0) as usize) {
        Ok(group) => group as c_int,
        Err(error) => fail(error),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn getpgrp() -> c_int {
    getpgid(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn setpgid(pid: c_int, group: c_int) -> c_int {
    if pid < 0 || group < 0 {
        return fail(code::EINVAL);
    }
    match libdelta::set_process_group(pid as usize, group as usize) {
        Ok(_) => 0,
        Err(error) => fail(error),
    }
}

/// A new group led by the caller (sessions are not separate yet).
#[unsafe(no_mangle)]
pub extern "C" fn setsid() -> c_int {
    match setpgid(0, 0) {
        0 => libdelta::getpid() as c_int,
        error => error,
    }
}

// Timers of `SIGALRM` (`SignalAlarm`, 10 ms steps).

/// `struct timeval` of `include/sys/time.h`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Timeval {
    seconds: i64,
    /// `long`, as wide as a pointer on both targets.
    micros: isize,
}

/// `struct itimerval` of `include/sys/time.h`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Itimerval {
    interval: Timeval,
    value: Timeval,
}

const ITIMER_REAL: c_int = 0;
const ITIMER_VIRTUAL: c_int = 1;
const ITIMER_PROF: c_int = 2;
const SIGVTALRM: c_int = 26;
const SIGPROF: c_int = 27;

/// The interval of the running `ITIMER_REAL` timer, which the kernel does not give back.
static INTERVAL: Global<usize> = Global::new(0);

#[derive(Clone, Copy)]
struct SoftTimer {
    deadline_ms: u64,
    interval_ms: u64,
}

static SOFT_TIMERS: Global<[SoftTimer; 2]> = Global::new(
    [SoftTimer {
        deadline_ms: 0,
        interval_ms: 0,
    }; 2],
);

fn soft_index(which: c_int) -> Option<(usize, c_int)> {
    match which {
        ITIMER_VIRTUAL => Some((0, SIGVTALRM)),
        ITIMER_PROF => Some((1, SIGPROF)),
        _ => None,
    }
}

/// Checks soft `ITIMER_VIRTUAL`/`ITIMER_PROF` timers and raises their signal if expired.
pub fn check_soft_timers() {
    let now = libdelta::uptime_ms();
    // SAFETY: single-process POSIX state.
    let timers = unsafe { &mut *SOFT_TIMERS.get() };
    for (i, sig) in [(0, SIGVTALRM), (1, SIGPROF)] {
        if timers[i].deadline_ms != 0 && now >= timers[i].deadline_ms {
            timers[i].deadline_ms = if timers[i].interval_ms > 0 {
                now.saturating_add(timers[i].interval_ms)
            } else {
                0
            };
            raise(sig);
        }
    }
}

/// Starts the timer (`first_ms = 0` stops it) and returns the ms left of the old one.
fn alarm_ms(first_ms: usize, every_ms: usize) -> usize {
    // SAFETY: programs in C have one thread.
    unsafe { *INTERVAL.get() = if first_ms > 0 { every_ms } else { 0 } };
    syscall(SyscallId::SignalAlarm, [first_ms, every_ms, 0, 0]).unwrap_or(0)
}

fn to_ms(time: &Timeval) -> usize {
    (time.seconds.max(0) as usize)
        .saturating_mul(1000)
        .saturating_add((time.micros.max(0) as usize).div_ceil(1000))
}

fn from_ms(ms: usize) -> Timeval {
    Timeval {
        seconds: (ms / 1000) as i64,
        micros: (ms % 1000 * 1000) as isize,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn alarm(seconds: u32) -> u32 {
    alarm_ms(seconds as usize * 1000, 0).div_ceil(1000) as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn ualarm(micros: u32, interval: u32) -> u32 {
    let ms = |us: u32| (us as usize).div_ceil(1000);
    (alarm_ms(ms(micros), ms(interval)) * 1000) as u32
}

/// # Safety
/// `old` is null or can be written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getitimer(which: c_int, old: *mut Itimerval) -> c_int {
    if old.is_null() {
        return fail(code::EINVAL);
    }
    if let Some((idx, _)) = soft_index(which) {
        check_soft_timers();
        let now = libdelta::uptime_ms();
        // SAFETY: single-process POSIX state; `old` is writable.
        unsafe {
            let t = (*SOFT_TIMERS.get())[idx];
            let left = t.deadline_ms.saturating_sub(now) as usize;
            let every = if left > 0 { t.interval_ms as usize } else { 0 };
            old.write(Itimerval {
                interval: from_ms(every),
                value: from_ms(left),
            });
        }
        return 0;
    }
    if which != ITIMER_REAL {
        return fail(code::EINVAL);
    }
    let left = syscall(SyscallId::SignalAlarm, [0, 0, 1, 0]).unwrap_or(0);
    // SAFETY: programs in C have one thread; the caller passes a writable value.
    unsafe {
        let every = if left > 0 { *INTERVAL.get() } else { 0 };
        old.write(Itimerval {
            interval: from_ms(every),
            value: from_ms(left),
        });
    }
    0
}

/// Supports `ITIMER_REAL` (kernel alarm), plus `ITIMER_VIRTUAL` and `ITIMER_PROF`.
///
/// # Safety
/// `new` can be read, `old` is null or can be written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setitimer(
    which: c_int,
    new: *const Itimerval,
    old: *mut Itimerval,
) -> c_int {
    if new.is_null() {
        return fail(code::EINVAL);
    }
    // SAFETY: the caller passes a readable value.
    let new = unsafe { new.read() };
    if let Some((idx, _)) = soft_index(which) {
        let now = libdelta::uptime_ms();
        // SAFETY: single-process POSIX state.
        let prev = unsafe {
            let timers = &mut *SOFT_TIMERS.get();
            let prev = timers[idx];
            let first = to_ms(&new.value) as u64;
            let every = to_ms(&new.interval) as u64;
            timers[idx] = SoftTimer {
                deadline_ms: if first > 0 {
                    now.saturating_add(first)
                } else {
                    0
                },
                interval_ms: if first > 0 { every } else { 0 },
            };
            prev
        };
        if !old.is_null() {
            let left = prev.deadline_ms.saturating_sub(now) as usize;
            let every = if left > 0 {
                prev.interval_ms as usize
            } else {
                0
            };
            // SAFETY: `old` is writable.
            unsafe {
                old.write(Itimerval {
                    interval: from_ms(every),
                    value: from_ms(left),
                });
            }
        }
        return 0;
    }
    if which != ITIMER_REAL {
        return fail(code::EINVAL);
    }
    // SAFETY: as above.
    let every_before = unsafe { *INTERVAL.get() };
    let left = alarm_ms(to_ms(&new.value), to_ms(&new.interval));
    if !old.is_null() {
        let every = if left > 0 { every_before } else { 0 };
        // SAFETY: the caller passes a writable value.
        unsafe {
            old.write(Itimerval {
                interval: from_ms(every),
                value: from_ms(left),
            })
        };
    }
    0
}
