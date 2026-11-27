//! Hardware IRQ dispatcher decoupled from PIC/APIC details via `hal-core`.

use core::sync::atomic::{AtomicU64, Ordering};

use hal_core::{InterruptController, Timer};

use crate::board;

static KERNEL_TIMER_TICKS: AtomicU64 = AtomicU64::new(0);

/// Dispatches hardware IRQ `irq` (`0..=15`) received from IDT vectors `32..=47`.
pub fn handle_irq(irq: u8) {
    if irq == 0 {
        KERNEL_TIMER_TICKS.fetch_add(1, Ordering::Relaxed);
        board::timer_handle().on_irq();
    }
    board::irq_handle().end_of_interrupt(irq);
}

pub fn timer_ticks() -> u64 {
    KERNEL_TIMER_TICKS.load(Ordering::Acquire)
}
