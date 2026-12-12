//! Switching the computer off, and its power button.

use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use delta_abi::errno;

use crate::{arch, board, crash, smp};

/// Timer ticks between two looks at the button.
const BUTTON_TICKS: u64 = 5;

static OFF: AtomicBool = AtomicBool::new(false);
/// CPUs that wait for the end.
static WAITING: AtomicUsize = AtomicUsize::new(0);
static PRESSED: AtomicBool = AtomicBool::new(false);

/// Switches the computer off. Returns only if nobody knows how.
pub fn off() -> isize {
    if !board::can_power_off() {
        return errno::ENODEV;
    }
    OFF.store(true, Ordering::Release);
    // The next interrupt of each CPU does the rest.
    loop {
        arch::enable_irqs();
        arch::wait_for_interrupt();
    }
}

/// Whether the power button was pressed since the last call.
pub fn button() -> bool {
    PRESSED.swap(false, Ordering::AcqRel)
}

/// Called with every tick of the first CPU.
pub fn watch_button(now: u64) {
    if now.is_multiple_of(BUTTON_TICKS) && board::power_button() {
        PRESSED.store(true, Ordering::Release);
    }
}

/// Called by timer and other interrupts of every CPU, when it holds no locks. Some BIOSes only
/// manage to switch off if the first CPU asks for it while the others do nothing.
pub fn check(cpu: usize) {
    if !OFF.load(Ordering::Acquire) {
        return;
    }
    if cpu != 0 {
        WAITING.fetch_add(1, Ordering::AcqRel);
        loop {
            let _ = arch::save_flags_disable_irqs();
            arch::wait_for_interrupt();
        }
    }
    // Their timers have the same speed, but a CPU may keep interrupts off for a moment.
    for _ in 0..500_000 {
        if WAITING.load(Ordering::Acquire) + 1 >= smp::online() {
            break;
        }
        board::pause();
    }
    board::power_off();
    crash::tell(
        "You can switch the computer off",
        &[
            "Wszystko jest zapisane. Przytrzymaj przycisk zasilania, aby wyłączyć komputer.",
            "Everything is saved. Hold the power button to switch the computer off.",
        ],
    );
    loop {
        arch::wait_for_interrupt();
    }
}
