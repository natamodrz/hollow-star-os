//! Intel 8254 Programmable Interval Timer (PIT) driver (`IRQ0`).

use core::sync::atomic::{AtomicU64, Ordering};

use hal_core::Timer;

use crate::port::{io_wait, outb};

const PIT_BASE_HZ: u32 = 1_193_182;
const PIT_CH0_DATA: u16 = 0x40;
const PIT_CMD: u16 = 0x43;

static PIT_TICKS: AtomicU64 = AtomicU64::new(0);
static PIT_FREQ_HZ: AtomicU64 = AtomicU64::new(100);

pub struct Pit8254;

impl Pit8254 {
    pub const fn new() -> Self {
        Self
    }

    /// Called by the kernel IRQ0 handler on every timer tick.
    pub fn on_tick() -> u64 {
        PIT_TICKS.fetch_add(1, Ordering::Relaxed) + 1
    }
}

impl Default for Pit8254 {
    fn default() -> Self {
        Self::new()
    }
}

impl Timer for Pit8254 {
    fn frequency_hz(&self) -> u64 {
        PIT_FREQ_HZ.load(Ordering::Relaxed)
    }

    fn ticks(&self) -> u64 {
        PIT_TICKS.load(Ordering::Acquire)
    }

    fn arm_periodic_hz(&mut self, hz: u32) {
        let clamped_hz = hz.clamp(19, 1000);
        let divisor = (PIT_BASE_HZ / clamped_hz).clamp(1, 65535) as u16;
        PIT_FREQ_HZ.store(u64::from(clamped_hz), Ordering::Release);

        // Channel 0 | lobyte/hibyte | mode 3 (square wave) | binary
        // SAFETY: Programming standard PC 8254 PIT channel 0 ports 0x43 and 0x40.
        unsafe {
            outb(PIT_CMD, 0x36);
            io_wait();
            outb(PIT_CH0_DATA, (divisor & 0xFF) as u8);
            io_wait();
            outb(PIT_CH0_DATA, (divisor >> 8) as u8);
        }
    }

    fn on_irq(&mut self) {
        Self::on_tick();
    }

    fn udelay(&self, micros: u64) {
        for _ in 0..micros {
            io_wait();
        }
    }
}
