//! Interrupt dispatcher decoupled from PIC/APIC details via `hal-core`.

use core::sync::atomic::{AtomicU64, Ordering};

use hal_core::{InterruptController, LocalIrq, Timer};

use crate::{arch, board, ipc, power, sched, smp};

/// First IRQ line number reserved for PCI MSI (IDT vectors `48..56`).
pub const MSI_FIRST_IRQ: u8 = 16;
pub const MSI_COUNT: u8 = 8;

/// Timer of secondary CPUs. The boot CPU is driven by the board timer (IRQ 0).
pub const VECTOR_LOCAL_TIMER: u8 = 240;
/// Sent by another CPU that made a thread ready or changed page tables.
pub const VECTOR_RESCHEDULE: u8 = 241;

pub const TIMER_HZ: u32 = 100;

static KERNEL_TIMER_TICKS: AtomicU64 = AtomicU64::new(0);

/// Handles an interrupt vector. Interrupts are acknowledged first, because the scheduler may
/// switch to another thread and return here much later.
pub fn handle_vector(vector: u8) {
    match vector {
        VECTOR_LOCAL_TIMER => {
            acknowledge_local();
            power::check(arch::cpu_index());
            sched::on_tick();
        }
        VECTOR_RESCHEDULE => {
            acknowledge_local();
            smp::answer_flush();
            sched::preempt();
        }
        48..=55 => {
            acknowledge_local();
            ipc::irq_fired(vector - 32);
            sched::preempt();
        }
        _ => handle_irq(vector.wrapping_sub(32)),
    }
}

/// Handles hardware IRQ `irq` (`0..=15`).
fn handle_irq(irq: u8) {
    if irq != 0 {
        // Stays masked until the driver has handled the interrupt and acknowledged it.
        board::disable_irq(irq);
        board::irq_handle().end_of_interrupt(irq);
        ipc::irq_fired(irq);
        sched::preempt();
    } else {
        let now = KERNEL_TIMER_TICKS.fetch_add(1, Ordering::Relaxed) + 1;
        arch::show_uptime(now * (1000 / u64::from(TIMER_HZ)));
        board::timer_handle().on_irq();
        board::irq_handle().end_of_interrupt(irq);
        power::watch_button(now);
        power::check(arch::cpu_index());
        sched::ring_alarms(now);
        sched::on_tick();
    }
}

fn acknowledge_local() {
    if let Some(local) = board::local_irq() {
        local.end_of_interrupt();
    }
}

pub fn timer_ticks() -> u64 {
    KERNEL_TIMER_TICKS.load(Ordering::Acquire)
}
