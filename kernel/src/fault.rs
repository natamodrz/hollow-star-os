//! CPU exceptions: a faulting program is stopped, a faulting kernel panics.

use core::fmt::Write;

use hal_core::SerialConsole;

use crate::{arch, board, proc};

/// Exit code of a process stopped by exception `n` is `FAULT_EXIT_CODE + n`.
const FAULT_EXIT_CODE: usize = 128;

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

pub fn handle(fault: Fault) -> ! {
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
