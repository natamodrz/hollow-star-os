#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! Serial port server (`svc.uart`) for 16550 UARTs. Runs in Ring 3 and can reach only the I/O ports
//! of its own device.

use core::arch::asm;

use libdelta::delta_abi::{
    IPC_MAX_DATA, IpcMessage, MSG_IRQ_NOTIFY, MSG_UART_ACK, MSG_UART_LOG, MSG_UART_READ,
    MSG_UART_WRITE, SVC_UART, UART_READ_WAIT,
};
use libdelta::{
    irq_ack, irq_bind, port_create, port_recv, port_reply, service_register, uart_info, vm_allocate,
};

const DATA: u16 = 0;
const INTERRUPT_ENABLE: u16 = 1;
const LINE_STATUS: u16 = 5;

const INTERRUPT_ON_INPUT: u8 = 1 << 0;
const INPUT_READY: u8 = 1 << 0;
const OUTPUT_EMPTY: u8 = 1 << 5;
/// Reading a port without a device gives all ones.
const NO_DEVICE: u8 = 0xFF;

/// A byte takes 87 us at 115200 baud. Gives up on ports that never become ready.
const OUTPUT_SPINS: usize = 100_000;

struct Uart {
    base: u16,
}

impl Uart {
    fn read(&self, register: u16) -> u8 {
        let value;
        // SAFETY: the kernel granted these ports; reading them cannot affect memory.
        unsafe {
            asm!("in al, dx", in("dx") self.base + register, out("al") value, options(nostack))
        };
        value
    }

    fn write(&self, register: u16, value: u8) {
        // SAFETY: as in `read`.
        unsafe {
            asm!("out dx, al", in("dx") self.base + register, in("al") value, options(nostack))
        };
    }

    fn present(&self) -> bool {
        self.read(LINE_STATUS) != NO_DEVICE
    }

    fn input(&self) -> Option<u8> {
        let status = self.read(LINE_STATUS);
        (status != NO_DEVICE && status & INPUT_READY != 0).then(|| self.read(DATA))
    }

    fn output(&self, byte: u8) {
        if self.read(LINE_STATUS) == NO_DEVICE {
            return;
        }
        for _ in 0..OUTPUT_SPINS {
            let status = self.read(LINE_STATUS);
            if status == NO_DEVICE {
                return;
            }
            if status & OUTPUT_EMPTY != 0 {
                break;
            }
        }
        self.write(DATA, byte);
    }
}

/// Typed characters nobody has read yet. Drops new ones when full.
struct Input {
    bytes: [u8; 256],
    start: usize,
    len: usize,
}

impl Input {
    fn push(&mut self, byte: u8) {
        if self.len < self.bytes.len() {
            self.bytes[(self.start + self.len) % self.bytes.len()] = byte;
            self.len += 1;
        }
    }

    fn pop(&mut self) -> Option<u8> {
        let byte = self.bytes[self.start];
        self.len = self.len.checked_sub(1)?;
        self.start = (self.start + 1) % self.bytes.len();
        Some(byte)
    }
}

fn answer(request: &IpcMessage, input: Option<u8>) {
    let reply = IpcMessage::from_bytes(MSG_UART_ACK, input.as_slice());
    let _ = port_reply(request, &reply);
}

/// The last output, for the automatic tests on computers without a serial port.
const LOG: usize = 48 * 1024;

struct Log {
    bytes: [u8; LOG],
    /// All bytes ever written.
    written: usize,
}

impl Log {
    fn keep(&mut self, byte: u8) {
        self.bytes[self.written % LOG] = byte;
        self.written += 1;
    }

    /// Copies kept bytes from `offset` on, oldest first.
    fn read(&self, offset: usize, out: &mut [u8]) -> usize {
        let kept = self.written.min(LOG);
        let first = self.written - kept;
        let count = kept.saturating_sub(offset).min(out.len());
        for (i, byte) in out[..count].iter_mut().enumerate() {
            *byte = self.bytes[(first + offset + i) % LOG];
        }
        count
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    serve().map_or(1, |()| 0)
}

fn serve() -> libdelta::Result<()> {
    let info = uart_info()?;
    let uart = Uart {
        base: info.virt_base as u16,
    };
    let port = port_create(16)?;
    let has_uart = uart.present();
    if has_uart {
        irq_bind(port, info.irq_num)?;
        uart.write(INTERRUPT_ENABLE, INTERRUPT_ON_INPUT);
    }
    service_register(SVC_UART, port)?;

    let mut input = Input {
        bytes: [0; 256],
        start: 0,
        len: 0,
    };
    let mut reader: Option<IpcMessage> = None;
    let memory = vm_allocate(size_of::<Log>().div_ceil(4096))?;
    // SAFETY: the new pages belong to nobody else, and an empty log is all zero.
    let log = unsafe { &mut *memory.cast::<Log>() };
    loop {
        let msg = port_recv(port)?;
        match msg.tag {
            MSG_IRQ_NOTIFY => {
                // Bound reads per IRQ (16550 FIFO is 16 bytes) so a floating or stuck UART line
                // can never spin 100% of a CPU core.
                for _ in 0..64 {
                    let Some(byte) = uart.input() else {
                        break;
                    };
                    input.push(byte);
                }
                irq_ack(info.irq_num)?;
                if input.len > 0
                    && let Some(reader) = reader.take()
                {
                    answer(&reader, input.pop());
                }
            }
            MSG_UART_WRITE => {
                for &byte in msg.payload() {
                    log.keep(byte);
                    if byte == b'\n' {
                        uart.output(b'\r');
                    }
                    uart.output(byte);
                }
                let mut reply = IpcMessage::new(MSG_UART_ACK);
                reply.len = msg.payload().len() as u32;
                let _ = port_reply(&msg, &reply);
            }
            MSG_UART_READ if msg.flags & UART_READ_WAIT != 0 && input.len == 0 => {
                // Only one reader can wait. The previous one gets an empty answer.
                if let Some(previous) = reader.replace(msg) {
                    answer(&previous, None);
                }
            }
            MSG_UART_READ => answer(&msg, input.pop()),
            MSG_UART_LOG => {
                let offset = msg.data[..8].try_into().map_or(0, u64::from_le_bytes) as usize;
                let mut part = [0; IPC_MAX_DATA];
                let count = log.read(offset, &mut part);
                let _ = port_reply(&msg, &IpcMessage::from_bytes(MSG_UART_ACK, &part[..count]));
            }
            _ => answer(&msg, None),
        }
    }
}
