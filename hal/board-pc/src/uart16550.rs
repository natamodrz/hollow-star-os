//! NS16550A PC Serial UART (`COM1` 0x3F8) driver.

use hal_core::SerialConsole;

use crate::port::{inb, outb};

pub const COM1_PORT: u16 = 0x3F8;
pub const COM1_IRQ: u8 = 4;
pub const COM2_PORT: u16 = 0x2F8;

const REG_DATA: u16 = 0;
const REG_IER: u16 = 1;
const REG_FCR: u16 = 2;
const REG_LCR: u16 = 3;
const REG_MCR: u16 = 4;
const REG_LSR: u16 = 5;
const REG_SCR: u16 = 7;

const LSR_DATA_READY: u8 = 1 << 0;
const LSR_TX_EMPTY: u8 = 1 << 5;
const TX_SPIN_LIMIT: u32 = 100_000;

/// 16550 serial console driver over legacy PC I/O ports.
pub struct Uart16550 {
    base: u16,
    present: bool,
}

impl Uart16550 {
    pub const fn new(base: u16) -> Self {
        Self {
            base,
            present: false,
        }
    }

    pub fn init(&mut self) {
        // SAFETY: Initializing standard PC COM port registers at `self.base`.
        unsafe {
            outb(self.base + REG_IER, 0x00); // Disable UART interrupts
            outb(self.base + REG_LCR, 0x80); // Enable DLAB (set baud rate divisor)
            outb(self.base + REG_DATA, 0x01); // Divisor low = 1 (115200 baud)
            outb(self.base + REG_IER, 0x00); // Divisor high = 0
            outb(self.base + REG_LCR, 0x03); // 8 bits, no parity, 1 stop bit (8N1)
            outb(self.base + REG_FCR, 0xC7); // Enable FIFO, clear RX/TX, 14-byte threshold
            outb(self.base + REG_MCR, 0x0B); // IRQs enabled, RTS/DSR set

            // Probe scratch register to detect whether a real 16550A is wired on physical HW.
            outb(self.base + REG_SCR, 0x5A);
            let scr = inb(self.base + REG_SCR);
            let lsr = inb(self.base + REG_LSR);
            self.present = scr == 0x5A || lsr != 0xFF;
        }
    }

    pub fn is_present(&self) -> bool {
        self.present
    }

    fn tx_ready(&self) -> bool {
        // SAFETY: Reading UART Line Status Register.
        let lsr = unsafe { inb(self.base + REG_LSR) };
        (lsr & LSR_TX_EMPTY) != 0
    }

    fn write_raw_byte(&self, byte: u8) {
        let mut spins = 0u32;
        while !self.tx_ready() && spins < TX_SPIN_LIMIT {
            spins += 1;
            core::hint::spin_loop();
        }
        // SAFETY: Writing byte to UART transmit holding register.
        unsafe { outb(self.base + REG_DATA, byte) };
    }
}

impl SerialConsole for Uart16550 {
    fn write_byte(&mut self, byte: u8) {
        if byte == b'\n' {
            self.write_raw_byte(b'\r');
        }
        self.write_raw_byte(byte);
    }

    fn read_byte(&mut self) -> Option<u8> {
        if !self.present {
            return None;
        }
        // SAFETY: Reading UART Line Status and Receive Buffer registers.
        unsafe {
            if (inb(self.base + REG_LSR) & LSR_DATA_READY) != 0 {
                Some(inb(self.base + REG_DATA))
            } else {
                None
            }
        }
    }
}
