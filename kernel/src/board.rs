//! Board selection bridge connecting `kernel/` to `hal-core` implementations.

use board_pc::PcBoard;
use hal_core::{BootInfo, InterruptController, SerialConsole, Timer};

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
