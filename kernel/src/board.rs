//! Board selection bridge connecting `kernel/` to `hal-core` implementations.

use board_pc::PcBoard;
use board_pc::lapic::LocalApic;
use hal_core::{BootInfo, InterruptController, LocalIrq, SerialConsole, Timer};

pub fn init(boot_info: BootInfo) -> PcBoard {
    PcBoard::init(boot_info)
}

pub fn emergency_console() -> impl SerialConsole {
    PcBoard::emergency_console()
}

pub fn irq_handle() -> impl InterruptController {
    PcBoard::irq_handle()
}

pub fn timer_handle() -> impl Timer {
    PcBoard::timer_handle()
}

/// Per-CPU interrupt controller, `None` on single-CPU PCs without one.
pub fn local_irq() -> Option<impl LocalIrq> {
    PcBoard::local_irq()
}

/// Tells the board where its per-CPU interrupt controller is mapped.
///
/// # Safety
///
/// `virt` must be a permanent, uncached mapping of `CpuTopology::local_irq_phys`.
pub unsafe fn set_local_irq_base(virt: usize) {
    // SAFETY: guaranteed by the caller.
    unsafe { LocalApic::set_base(virt) };
}
