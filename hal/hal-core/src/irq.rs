//! Hardware-agnostic interrupt controller trait (PIC 8259 / IOAPIC / LAPIC).

pub trait InterruptController {
    fn init(&mut self);
    fn enable_irq(&mut self, irq: u8);
    fn disable_irq(&mut self, irq: u8);
    fn end_of_interrupt(&mut self, irq: u8);
}
