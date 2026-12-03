//! Dual 8259A Programmable Interrupt Controller (PIC) driver for PC/netbooks.
//!
//! Remaps legacy hardware IRQs `0..=15` to IDT vectors `32..=47` (`0x20..=0x2F`)
//! so they never collide with protected/long-mode CPU exceptions `0..=31`.

use hal_core::InterruptController;

use crate::port::{inb, io_wait, outb};

pub const PIC1_CMD: u16 = 0x20;
pub const PIC1_DATA: u16 = 0x21;
pub const PIC2_CMD: u16 = 0xA0;
pub const PIC2_DATA: u16 = 0xA1;

pub const PIC1_VECTOR_BASE: u8 = 0x20;
pub const PIC2_VECTOR_BASE: u8 = 0x28;

const ICW1_INIT: u8 = 0x10;
const ICW1_ICW4: u8 = 0x01;
const ICW4_8086: u8 = 0x01;
const PIC_EOI: u8 = 0x20;

#[derive(Default)]
pub struct Pic8259;

impl Pic8259 {
    pub const fn new() -> Self {
        Self
    }
}

impl InterruptController for Pic8259 {
    fn init(&mut self) {
        // SAFETY: Remapping standard master/slave 8259A PICs at I/O ports 0x20..0x21, 0xA0..0xA1.
        unsafe {
            outb(PIC1_CMD, ICW1_INIT | ICW1_ICW4);
            io_wait();
            outb(PIC2_CMD, ICW1_INIT | ICW1_ICW4);
            io_wait();

            outb(PIC1_DATA, PIC1_VECTOR_BASE);
            io_wait();
            outb(PIC2_DATA, PIC2_VECTOR_BASE);
            io_wait();

            outb(PIC1_DATA, 0x04); // Slave PIC at IRQ2 (bit 2)
            io_wait();
            outb(PIC2_DATA, 0x02); // Slave cascade identity 2
            io_wait();

            outb(PIC1_DATA, ICW4_8086);
            io_wait();
            outb(PIC2_DATA, ICW4_8086);
            io_wait();

            // Mask everything except IRQ2, which forwards the slave's IRQs.
            outb(PIC1_DATA, !(1 << 2));
            outb(PIC2_DATA, 0xFF);
        }
    }

    fn enable_irq(&mut self, irq: u8) {
        let (port, bit) = mask_bit(irq);
        // SAFETY: changes only the mask bit of this IRQ.
        unsafe { outb(port, inb(port) & !bit) };
    }

    fn disable_irq(&mut self, irq: u8) {
        let (port, bit) = mask_bit(irq);
        // SAFETY: changes only the mask bit of this IRQ.
        unsafe { outb(port, inb(port) | bit) };
    }

    fn end_of_interrupt(&mut self, irq: u8) {
        // SAFETY: Sending Non-Specific EOI to slave (if irq >= 8) and master 8259A PIC.
        unsafe {
            if irq >= 8 {
                outb(PIC2_CMD, PIC_EOI);
            }
            outb(PIC1_CMD, PIC_EOI);
            let _ = inb(PIC1_CMD);
        }
    }
}

fn mask_bit(irq: u8) -> (u16, u8) {
    if irq < 8 {
        (PIC1_DATA, 1 << irq)
    } else {
        (PIC2_DATA, 1 << (irq & 7))
    }
}
