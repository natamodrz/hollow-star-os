//! Hardware-agnostic timer trait (PIT 8254 / HPET / LAPIC Timer).

pub trait Timer {
    fn frequency_hz(&self) -> u64;
    fn ticks(&self) -> u64;
    fn arm_periodic_hz(&mut self, hz: u32);
    fn on_irq(&mut self) {}
    fn udelay(&self, micros: u64);
}
