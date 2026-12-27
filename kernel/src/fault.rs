//! CPU exceptions: a faulting program is stopped, a faulting kernel panics.

use core::fmt::Write;

use hal_core::SerialConsole;

use crate::{arch, board, proc, swap};

/// Exit code of a process stopped by exception `n` is `FAULT_EXIT_CODE + n`.
const FAULT_EXIT_CODE: usize = 128;

const PAGE_FAULT: usize = 14;
/// Bits of the error code of a page fault.
const FAULT_PRESENT: usize = 1;
const FAULT_WRITE: usize = 2;
const FAULT_FETCH: usize = 16;

const NMI: usize = 2;
const DOUBLE_FAULT: usize = 8;
const MACHINE_CHECK: usize = 18;

pub struct Fault {
    pub vector: usize,
    pub error: usize,
    pub ip: usize,
    /// Accessed address, meaningful for page faults (vector 14).
    pub address: usize,
    /// The CPU was running a program, not the kernel.
    pub user: bool,
}

/// Returns if the program can go on: the page was not in memory yet, or it can be used this way.
pub fn handle(fault: Fault) {
    if fault.user && fault.vector == PAGE_FAULT {
        arch::enable_irqs();
        let write = fault.error & FAULT_WRITE != 0;
        let can_go_on = if write || fault.error & FAULT_PRESENT == 0 {
            swap::fault(fault.address, write)
        } else {
            let fetch = fault.error & FAULT_FETCH != 0;
            fetch && proc::current().space.make_executable(fault.address)
        };
        if can_go_on {
            return;
        }
    }
    let hardware = matches!(fault.vector, NMI | DOUBLE_FAULT | MACHINE_CHECK);
    if fault.user && !hardware {
        arch::enable_irqs();
        let mut console = board::log_console();
        let _ = writeln!(
            crate::log::Tee(&mut console).writer(),
            "[proc]   Process {} stopped: exception {} at {:#x}, address {:#x}",
            proc::current().pid,
            fault.vector,
            fault.ip,
            fault.address
        );
        proc::exit(FAULT_EXIT_CODE + fault.vector)
    }
    panic!(
        "CPU exception {}, error {:#x}, at {:#x}, address {:#x}, user mode: {}",
        fault.vector, fault.error, fault.ip, fault.address, fault.user
    )
}
