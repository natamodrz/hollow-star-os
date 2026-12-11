//! Signals between programs (Standard edition): what a signal does to the process that takes it.
//! The state lives in `sched::signal`; the architecture code calls [`next`] before it returns to a
//! program and builds the frame of a handler.

use delta_abi::signal::{self as sig, SIGNALED};
use delta_abi::{KILLED_EXIT_CODE, errno};

use crate::proc::{self, Current};
use crate::sched::{self, signal::Action};

/// A handler to start: signal, code that runs handlers, mask to restore after it.
pub struct Handler {
    pub number: u32,
    pub entry: usize,
    pub mask: u32,
}

/// Whether the calling program has something to do before it goes on: cheap, for every return
/// from the kernel.
pub fn waiting() -> bool {
    sched::doomed() || sched::signal::deliverable() != 0
}

/// For system calls that wait: stops the process here for stop signals and returns whether the
/// call must end with `EINTR`. Signals with `SA_RESTART` do not end it; their handler runs when
/// the call is done.
pub fn interrupted() -> bool {
    interrupted_by(sched::signal::interrupting)
}

/// Like [`interrupted`], for waits with a time limit (`sleep`, `nanosleep`), which every signal
/// ends, `SA_RESTART` or not, as in POSIX.
pub fn interrupted_timed() -> bool {
    interrupted_by(sched::signal::deliverable)
}

fn interrupted_by(signals: fn() -> u32) -> bool {
    loop {
        if sched::doomed() {
            return true;
        }
        if let Some((n, continues)) = sched::signal::take_stop() {
            stop(n, continues);
            continue;
        }
        return signals() != 0;
    }
}

/// The next handler to run before the program goes on. Signals without a handler end or stop the
/// process here, or go away.
pub fn next() -> Option<Handler> {
    loop {
        if sched::doomed() {
            proc::exit(KILLED_EXIT_CODE);
        }
        let Some((number, action)) = sched::signal::take() else {
            // `SignalWait` ended by a signal that went away.
            sched::signal::end_wait();
            return None;
        };
        match action {
            Action::Catch(entry) => {
                let mask = sched::signal::enter_handler(number);
                return Some(Handler {
                    number,
                    entry,
                    mask,
                });
            }
            Action::Stop(continues) => stop(number, continues),
            Action::Ignore => {}
            Action::Terminate => proc::exit(SIGNALED | number as usize),
        }
    }
}

/// Stops the calling process until `CONT` or `KILL`, and tells its parent.
fn stop(n: u32, continues: u32) {
    sched::signal::set_stopped(n, continues);
    proc::tell_parent(proc::current());
    while sched::signal::stopped() && !sched::doomed() {
        sched::block();
    }
}

/// `SignalWait` (`sigsuspend`).
pub fn wait(mask: u32) -> Result<usize, isize> {
    sched::signal::begin_wait(mask);
    loop {
        if sched::doomed() {
            break;
        }
        if let Some((n, continues)) = sched::signal::take_stop() {
            stop(n, continues);
            continue;
        }
        if sched::signal::deliverable() != 0 {
            // The handler's frame restores the old mask.
            return Err(errno::EINTR);
        }
        sched::block();
    }
    sched::signal::end_wait();
    Err(errno::EINTR)
}

/// `SignalSend`: `target` > 0 is a process, < 0 a process group.
pub fn send(me: Current, target: isize, n: usize) -> Result<usize, isize> {
    let n = u32::try_from(n)
        .ok()
        .filter(|n| *n < sig::COUNT)
        .ok_or(errno::EINVAL)?;
    proc::signal(me, target, n).map(|()| 0)
}
