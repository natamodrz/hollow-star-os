//! Programs made for another system, such as Linux.
//!
//! The kernel does not know their system calls. A program of ours loads the foreign one into its own
//! address space and says with [`delta_abi::FOREIGN_HANDLER`] where its own code lies. A system
//! call from anywhere else goes to its handler, as a signal does, and the handler does the work with
//! usual system calls. So all of it stays in Ring 3, with the rights of the program.

#[cfg(target_arch = "x86_64")]
use core::ops::Range;

#[cfg(target_arch = "x86_64")]
use delta_abi::signal::Frame;
use delta_abi::{FOREIGN_HANDLER, FOREIGN_MAP, FOREIGN_THREAD_POINTER, FOREIGN_UNMAP, errno};

use crate::arch::paging::USER_END;
use crate::proc::{self, Current};
use crate::sched;

/// What a thread has said about foreign code.
#[derive(Clone, Copy)]
pub struct Settings {
    /// `0` = there is no foreign code.
    handler: usize,
    /// Code that uses the system calls of the kernel.
    own: (usize, usize),
    /// Base of `fs` on `x86_64`, with which C libraries find the variables of a thread.
    pub thread_pointer: usize,
}

impl Settings {
    pub const NONE: Self = Self {
        handler: 0,
        own: (0, 0),
        thread_pointer: 0,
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
}

/// `Foreign`: see [`delta_abi::SyscallId::Foreign`].
pub fn control(me: Current, [what, a, b, c]: [usize; 4]) -> Result<usize, isize> {
    let mut settings = sched::foreign();
    match what {
        // TODO(TBA-15): 32-bit programs, with `int 0x80` and `gs`.
        FOREIGN_HANDLER if cfg!(target_arch = "x86") => return Err(errno::ENOSYS),
        FOREIGN_HANDLER => {
            let inside = b < c && c <= USER_END && (b..c).contains(&a);
            if a != 0 && !inside {
                return Err(errno::EINVAL);
            }
            settings.handler = a;
            settings.own = (b, c);
            sched::set_foreign(settings);
        }
        FOREIGN_THREAD_POINTER => {
            if a >= USER_END {
                return Err(errno::EINVAL);
            }
            settings.thread_pointer = a;
            sched::set_foreign(settings);
        }
        FOREIGN_MAP => proc::vm_map_at(me, a, b)?,
        FOREIGN_UNMAP => proc::vm_unmap(me, a, b)?,
        _ => return Err(errno::EINVAL),
    }
    Ok(0)
}

#[cfg(target_arch = "x86_64")]
/// Puts the registers for the handler on the stack of the program, below `sp`. Returns where.
pub fn save(sp: usize, frame: &Frame) -> Option<usize> {
    let at = sp.checked_sub(size_of::<Frame>())? & !15;
    let me = proc::current();
    crate::proc::user::write_value(me.space, at, frame)
        .is_ok()
        .then_some(at)
}
