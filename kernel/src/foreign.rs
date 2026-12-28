//! Programs made for another system, such as Linux.
//!
//! The kernel does not know their system calls. A program of ours loads the foreign one into its own
//! address space and says with [`delta_abi::FOREIGN_HANDLER`] where its own code lies. A system
//! call from anywhere else goes to its handler, as a signal does, and the handler does the work with
//! usual system calls. So all of it stays in Ring 3, with the rights of the program.
//!
//! All of this is off until the system turns it on ([`FOREIGN_SWITCH`]), as an administrator wishes.

#[cfg(target_arch = "x86_64")]
use core::ops::Range;
use core::sync::atomic::{AtomicBool, Ordering};

#[cfg(target_arch = "x86_64")]
use delta_abi::signal::Frame;
use delta_abi::{
    FOREIGN_AREA, FOREIGN_CLOCK, FOREIGN_HANDLER, FOREIGN_MAP, FOREIGN_NAME, FOREIGN_PREFIX,
    FOREIGN_STACK, FOREIGN_SWITCH, FOREIGN_THREAD_POINTER, FOREIGN_UNMAP, FOREIGN_WAIT,
    FOREIGN_WAKE, PROCESS_NAME, errno, vm_prot,
};

use crate::arch;
use crate::arch::paging::{Access, SPACE_END, USER_END};
use crate::irq;
use crate::proc::{self, Current, user};
use crate::sched::{self, MAX_THREADS, ThreadId};
use crate::sync::IrqSpinLock;

/// What a thread has said about foreign code.
#[derive(Clone, Copy)]
pub struct Settings {
    /// `0` = there is no foreign code.
    handler: usize,
    /// Code that uses the system calls of the kernel.
    own: (usize, usize),
    /// The stack of the handler, `0, 0` = that of the foreign code.
    stack: (usize, usize),
    /// Bases of `fs` and `gs` on `x86_64`. C libraries find the variables of a thread with the first.
    pub thread_pointers: [usize; 2],
}

impl Settings {
    pub const NONE: Self = Self {
        handler: 0,
        own: (0, 0),
        stack: (0, 0),
        thread_pointers: [0; 2],
    };

    pub fn is_used(&self) -> bool {
        self.handler != 0
    }

    #[cfg(target_arch = "x86_64")]
    /// The handler for a system call at `ip`, if it is a foreign one.
    pub fn handler_for(&self, ip: usize) -> Option<usize> {
        let own = Range {
            start: self.own.0,
            end: self.own.1,
        };
        (self.handler != 0 && !own.contains(&ip)).then_some(self.handler)
    }

    #[cfg(target_arch = "x86_64")]
    /// Where the stack of the handler starts when foreign code calls with its stack at `sp`. A
    /// signal handler of the program may run on ours, in the middle of a call.
    pub fn stack_for(&self, sp: usize, red_zone: usize) -> usize {
        let (start, end) = self.stack;
        if end != 0 && !(start < sp && sp <= end) {
            end
        } else {
            sp.wrapping_sub(red_zone)
        }
    }
}

/// Whether programs may have foreign code.
static ALLOWED: AtomicBool = AtomicBool::new(false);

fn switch(me: Current, wish: usize) -> Result<usize, isize> {
    if wish <= 1 {
        if proc::user(me, 0) != Ok(0) {
            return Err(errno::EPERM);
        }
        // First the switch, then the look: a program sets its handler and then looks at the switch.
        let before = ALLOWED.swap(wish == 1, Ordering::SeqCst);
        if wish == 0 && sched::any_foreign() {
            ALLOWED.store(before, Ordering::SeqCst);
            return Err(errno::EBUSY);
        }
    }
    Ok(ALLOWED.load(Ordering::SeqCst).into())
}

/// `Foreign`: see [`delta_abi::SyscallId::Foreign`].
pub fn control(me: Current, [what, a, b, c]: [usize; 4]) -> Result<usize, isize> {
    let mut settings = sched::foreign();
    match what {
        // TODO(TBA-15): 32-bit programs, with `int 0x80` and `gs`.
        FOREIGN_HANDLER | FOREIGN_SWITCH if cfg!(target_arch = "x86") => {
            return Err(errno::ENOSYS);
        }
        FOREIGN_SWITCH => return switch(me, a),
        FOREIGN_HANDLER => {
            let inside = b < c && c <= USER_END && (b..c).contains(&a);
            if a != 0 && !inside {
                return Err(errno::EINVAL);
            }
            let old = settings;
            settings.handler = a;
            settings.own = (b, c);
            sched::set_foreign(settings);
            if a != 0 && !ALLOWED.load(Ordering::SeqCst) {
                sched::set_foreign(old);
                return Err(errno::EPERM);
            }
        }
        FOREIGN_THREAD_POINTER => {
            if a >= SPACE_END {
                return Err(errno::EINVAL);
            }
            *settings.thread_pointers.get_mut(b).ok_or(errno::EINVAL)? = a;
            sched::set_foreign(settings);
        }
        FOREIGN_MAP => proc::vm_map_at(me, a, b)?,
        FOREIGN_UNMAP => proc::vm_unmap(me, a, b, c != 0)?,
        FOREIGN_WAIT => wait(me, a, b as u32, c)?,
        FOREIGN_AREA => {
            let Some((area, access)) = me.space.next_area(a) else {
                return Ok(0);
            };
            let rights = match access {
                Access::Execute => vm_prot::RX,
                Access::Turning => vm_prot::RWX,
                Access::ReadOnly => vm_prot::RO,
                _ => vm_prot::RW,
            };
            user::write_value(
                me.space,
                b,
                &[area.start, area.end, rights].map(|n| n as u64),
            )?;
            return Ok(1);
        }
        FOREIGN_CLOCK => {
            let address = arch::CLOCK_ADDRESS.ok_or(errno::ENOSYS)? as u64;
            let halves = [address as u32, (address >> 32) as u32];
            user::write_value(me.space, a, &halves)?;
        }
        FOREIGN_WAKE => return Ok(wake(me.pid, a, b)),
        FOREIGN_STACK => {
            if a > b || b > SPACE_END {
                return Err(errno::EINVAL);
            }
            settings.stack = (a, b);
            sched::set_foreign(settings);
        }
        FOREIGN_NAME if !settings.is_used() => return Err(errno::EPERM),
        FOREIGN_NAME => {
            let mut name = [0; PROCESS_NAME];
            let (prefix, rest) = name.split_at_mut(FOREIGN_PREFIX.len());
            prefix.copy_from_slice(FOREIGN_PREFIX.as_bytes());
            let rest = &mut rest[..b.min(PROCESS_NAME - FOREIGN_PREFIX.len())];
            user::read(me.space, a, rest)?;
            // It is shown in terminals, where other signs could be commands.
            for byte in rest.iter_mut().filter(|b| !matches!(b, b' '..=b'~')) {
                *byte = b'?';
            }
            proc::rename(me, name);
        }
        _ => return Err(errno::EINVAL),
    }
    Ok(0)
}

/// A thread in [`wait`]: its process, the address it waits at, and the thread itself.
type Waiting = Option<(u64, usize, ThreadId)>;
/// By thread. [`wake`] takes a thread out.
static WAITING: IrqSpinLock<[Waiting; MAX_THREADS]> = IrqSpinLock::new([None; MAX_THREADS]);

fn wait(me: Current, address: usize, value: u32, ms: usize) -> Result<(), isize> {
    const ETIMEDOUT: isize = -110;
    let end = (ms != usize::MAX).then(|| {
        let ticks = (ms as u64 * u64::from(irq::TIMER_HZ)).div_ceil(1000);
        irq::timer_ticks() + ticks
    });
    let place = me.thread.slot();
    // First on the list, then the look at the value: a change after that finds us there.
    WAITING.lock()[place] = Some((me.pid, address, me.thread));
    let mut result = match user::read_value::<u32>(me.space, address) {
        Ok(now) if now == value => Ok(()),
        Ok(_) => Err(errno::EAGAIN),
        Err(error) => Err(error),
    };
    while result.is_ok() && WAITING.lock()[place].is_some() {
        if sched::doomed() || crate::signal::interrupted() {
            result = Err(errno::EINTR);
        } else if end.is_some_and(|end| irq::timer_ticks() >= end) {
            result = Err(ETIMEDOUT);
        } else if let Some(end) = end {
            sched::block_until(end);
        } else {
            sched::block();
        }
    }
    // Somebody may have woken us in the last moment, and must not think that another one goes on.
    match WAITING.lock()[place].take() {
        None => Ok(()),
        Some(_) => result,
    }
}

fn wake(pid: u64, address: usize, most: usize) -> usize {
    let mut count = 0;
    while count < most {
        let mut waiting = WAITING.lock();
        let here = |w: &&mut Waiting| w.is_some_and(|(p, a, _)| (p, a) == (pid, address));
        let next = waiting.iter_mut().find(here).and_then(Option::take);
        drop(waiting);
        let Some((_, _, thread)) = next else {
            break;
        };
        sched::wake(thread);
        count += 1;
    }
    count
}

#[cfg(target_arch = "x86_64")]
/// Puts the registers for the handler on the stack of the program, below `sp`. Returns where.
pub fn save(sp: usize, frame: &Frame) -> Option<usize> {
    let at = sp.checked_sub(size_of::<Frame>())? & !15;
    let me = proc::current();
    user::write_value(me.space, at, frame).is_ok().then_some(at)
}
