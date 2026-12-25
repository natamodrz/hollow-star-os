//! Signal state of each thread (processes have one thread): what is pending, blocked, caught,
//! ignored, and whether a stop signal holds it. `crate::signal` decides what to do with them.

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};

use delta_abi::signal::{self as sig, bit};

use super::{EXTRA, ThreadId, current, wake};

/// Signals 1 to 31.
const VALID: u32 = !1;
/// Cannot be caught, ignored or blocked.
const FIXED: u32 = bit(sig::KILL) | bit(sig::STOP);
/// Stop the process unless caught.
pub const STOPS: u32 = bit(sig::STOP) | bit(sig::TSTP) | bit(sig::TTIN) | bit(sig::TTOU);
/// Nothing happens unless caught.
const HARMLESS: u32 = bit(sig::CHLD) | bit(sig::URG) | bit(sig::WINCH) | bit(sig::CONT);

pub struct State {
    pending: AtomicU32,
    blocked: AtomicU32,
    caught: AtomicU32,
    ignored: AtomicU32,
    /// Caught signals that do not interrupt waiting system calls (`SA_RESTART`).
    restart: AtomicU32,
    /// Code of the program that runs handlers.
    entry: AtomicUsize,
    /// The signal that stopped the thread, `0` while it runs.
    stopped: AtomicU32,
    /// The parent has learnt about the stop.
    reported: AtomicBool,
    /// How many `CONT` signals came: a stop taken before one of them does not hold.
    continues: AtomicU32,
    /// Mask to restore after the handler that ends `SignalWait`, if `waiting`.
    after_wait: AtomicU32,
    waiting: AtomicBool,
}

/// What a new process takes over from its parent.
#[derive(Clone, Copy)]
pub struct Inherited {
    blocked: u32,
    ignored: u32,
    caught: u32,
    restart: u32,
    entry: usize,
}

impl Inherited {
    pub const NONE: Self = Self {
        blocked: 0,
        ignored: 0,
        caught: 0,
        restart: 0,
        entry: 0,
    };

    /// For a new program, which has no handlers yet: blocked and ignored signals stay.
    pub fn without_handlers(self) -> Self {
        Self {
            caught: 0,
            restart: 0,
            entry: 0,
            ..self
        }
    }
}

/// What a signal does to the process that takes it.
pub enum Action {
    /// Runs the handler at `entry`.
    Catch(usize),
    /// Stops, unless a `CONT` came after the count of `CONT` signals given here.
    Stop(u32),
    Ignore,
    Terminate,
}

impl State {
    pub const fn new() -> Self {
        Self {
            pending: AtomicU32::new(0),
            blocked: AtomicU32::new(0),
            caught: AtomicU32::new(0),
            ignored: AtomicU32::new(0),
            restart: AtomicU32::new(0),
            entry: AtomicUsize::new(0),
            stopped: AtomicU32::new(0),
            reported: AtomicBool::new(false),
            continues: AtomicU32::new(0),
            after_wait: AtomicU32::new(0),
            waiting: AtomicBool::new(false),
        }
    }

    /// A new thread starts with what its parent gave.
    pub(super) fn start(&self, from: Inherited) {
        self.pending.store(0, Relaxed);
        self.blocked.store(from.blocked, Relaxed);
        self.ignored.store(from.ignored, Relaxed);
        self.caught.store(from.caught, Relaxed);
        self.restart.store(from.restart, Relaxed);
        self.entry.store(from.entry, Relaxed);
        self.stopped.store(0, Relaxed);
        self.reported.store(false, Relaxed);
        self.waiting.store(false, Relaxed);
    }
}

fn state(id: ThreadId) -> &'static State {
    &EXTRA[id.slot()].signals
}

fn mine() -> &'static State {
    state(current())
}

/// What a child of thread `id` inherits (`fork` keeps the handlers).
pub fn inherited(id: ThreadId) -> Inherited {
    let s = state(id);
    Inherited {
        blocked: s.blocked.load(Relaxed),
        ignored: s.ignored.load(Relaxed),
        caught: s.caught.load(Relaxed),
        restart: s.restart.load(Relaxed),
        entry: s.entry.load(Relaxed),
    }
}

/// `SignalSetup` of the calling thread.
pub fn setup(entry: usize, caught: u32, ignored: u32, restart: u32) {
    let s = mine();
    let caught = if entry == 0 {
        0
    } else {
        caught & VALID & !FIXED
    };
    let ignored = ignored & VALID & !FIXED & !caught;
    s.entry.store(entry, Relaxed);
    s.caught.store(caught, Relaxed);
    s.ignored.store(ignored, Relaxed);
    s.restart.store(restart & caught, Relaxed);
    // Signals that are ignored now go away, also those that were waiting.
    s.pending.fetch_and(!ignored, Relaxed);
}

/// A new program in the same process (`exec`): handlers are gone, ignored signals stay.
pub fn forget_handlers() {
    let s = mine();
    s.caught.store(0, Relaxed);
    s.restart.store(0, Relaxed);
    s.entry.store(0, Relaxed);
}

/// `SignalMask` of the calling thread. Returns the previous mask.
pub fn change_mask(how: usize, mask: u32) -> Option<u32> {
    let s = mine();
    let mask = mask & VALID & !FIXED;
    let old = s.blocked.load(Relaxed);
    let new = match how {
        sig::BLOCK => old | mask,
        sig::UNBLOCK => old & !mask,
        sig::SET_MASK => mask,
        _ => return None,
    };
    s.blocked.store(new, Relaxed);
    Some(old)
}

/// `SignalWait`: blocks `mask` until a handler has run, then the old mask comes back.
pub fn begin_wait(mask: u32) {
    let s = mine();
    let old = s.blocked.swap(mask & VALID & !FIXED, Relaxed);
    s.after_wait.store(old, Relaxed);
    s.waiting.store(true, Relaxed);
}

/// The end of `SignalWait` without a handler.
pub fn end_wait() {
    let s = mine();
    if s.waiting.swap(false, Relaxed) {
        s.blocked.store(s.after_wait.load(Relaxed), Relaxed);
    }
}

/// Restores the mask that a handler's frame kept.
/// Blocked signals of the calling thread.
#[cfg(target_arch = "x86_64")]
pub fn mask() -> u32 {
    mine().blocked.load(Relaxed)
}

pub fn set_mask(mask: u32) {
    mine().blocked.store(mask & VALID & !FIXED, Relaxed);
}

/// Sends signal `n` to thread `id` and wakes it. Ignored signals go away at once; `KILL` and
/// `CONT` act at once.
pub fn raise(id: ThreadId, n: u32) {
    if !(1..sig::COUNT).contains(&n) {
        return;
    }
    let s = state(id);
    if n == sig::KILL {
        super::kill(id);
        return;
    }
    if n == sig::CONT {
        s.pending.fetch_and(!STOPS, Relaxed);
        s.continues.fetch_add(1, Relaxed);
        if s.stopped.swap(0, Relaxed) != 0 {
            wake(id);
        }
    }
    if STOPS & bit(n) != 0 {
        s.pending.fetch_and(!bit(sig::CONT), Relaxed);
    }
    let caught = s.caught.load(Relaxed) & bit(n) != 0;
    if s.ignored.load(Relaxed) & bit(n) != 0 || (!caught && HARMLESS & bit(n) != 0) {
        return;
    }
    s.pending.fetch_or(bit(n), Relaxed);
    wake(id);
}

/// Signals of the calling thread that are not blocked.
pub fn deliverable() -> u32 {
    let s = mine();
    s.pending.load(Relaxed) & !s.blocked.load(Relaxed)
}

/// Like [`deliverable`], without those that let waiting system calls go on (`SA_RESTART`).
pub fn interrupting() -> u32 {
    deliverable() & !mine().restart.load(Relaxed)
}

/// Takes the first deliverable signal of the calling thread, with what it does.
pub fn take() -> Option<(u32, Action)> {
    let s = mine();
    let continues = s.continues.load(Relaxed);
    let ready = s.pending.load(Relaxed) & !s.blocked.load(Relaxed);
    if ready == 0 {
        return None;
    }
    let n = ready.trailing_zeros();
    s.pending.fetch_and(!bit(n), Relaxed);
    let action = if s.caught.load(Relaxed) & bit(n) != 0 {
        Action::Catch(s.entry.load(Relaxed))
    } else if STOPS & bit(n) != 0 {
        Action::Stop(continues)
    } else if HARMLESS & bit(n) != 0 || s.ignored.load(Relaxed) & bit(n) != 0 {
        Action::Ignore
    } else {
        Action::Terminate
    };
    Some((n, action))
}

/// Takes a pending stop signal of the calling thread that is not caught: waiting system calls
/// stop without ending.
pub fn take_stop() -> Option<(u32, u32)> {
    let s = mine();
    let continues = s.continues.load(Relaxed);
    let ready = s.pending.load(Relaxed) & !s.blocked.load(Relaxed) & !s.caught.load(Relaxed);
    let stops = ready & STOPS;
    if stops == 0 {
        return None;
    }
    let n = stops.trailing_zeros();
    s.pending.fetch_and(!bit(n), Relaxed);
    Some((n, continues))
}

/// Before handler `n` runs: blocks `n` and returns the mask to restore afterwards.
pub fn enter_handler(n: u32) -> u32 {
    let s = mine();
    let old = s.blocked.fetch_or(bit(n) & !FIXED, Relaxed);
    if s.waiting.swap(false, Relaxed) {
        s.after_wait.load(Relaxed)
    } else {
        old
    }
}

/// Marks the calling thread stopped by `n`, unless a `CONT` came after `continues` of them.
pub fn set_stopped(n: u32, continues: u32) {
    let s = mine();
    s.reported.store(false, Relaxed);
    s.stopped.store(n, Relaxed);
    if s.continues.load(Relaxed) != continues {
        s.stopped.store(0, Relaxed);
    }
}

/// Whether the calling thread is still stopped.
pub fn stopped() -> bool {
    mine().stopped.load(Relaxed) != 0
}

/// Whether a signal has stopped thread `id`.
pub fn is_stopped(id: ThreadId) -> bool {
    state(id).stopped.load(Relaxed) != 0
}

/// The signal that stopped thread `id`, once per stop.
pub fn report_stop(id: ThreadId) -> Option<u32> {
    let s = state(id);
    let n = s.stopped.load(Relaxed);
    (n != 0 && !s.reported.swap(true, Relaxed)).then_some(n)
}
