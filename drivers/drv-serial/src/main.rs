#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! Serial port server (`svc.uart`) for 16550 UARTs. Runs in Ring 3 and can reach only the I/O ports
//! of its own device.

use core::arch::asm;

use libdelta::delta_abi::{
    IpcMessage, MSG_IRQ_NOTIFY, MSG_UART_ACK, MSG_UART_READ, MSG_UART_WRITE, SVC_UART,
    UART_READ_WAIT,
};
use libdelta::{
    irq_ack, irq_bind, port_create, port_recv, port_reply, service_register, uart_info,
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

    fn input(&self) -> Option<u8> {
        let status = self.read(LINE_STATUS);
        (status != NO_DEVICE && status & INPUT_READY != 0).then(|| self.read(DATA))
    }

    fn output(&self, byte: u8) {
        for _ in 0..OUTPUT_SPINS {
            if self.read(LINE_STATUS) & OUTPUT_EMPTY != 0 {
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
    irq_bind(port, info.irq_num)?;
    uart.write(INTERRUPT_ENABLE, INTERRUPT_ON_INPUT);
    service_register(SVC_UART, port)?;

    let mut input = Input {
        bytes: [0; 256],
        start: 0,
        len: 0,
    };
    let mut reader: Option<IpcMessage> = None;
    loop {
        let msg = port_recv(port)?;
        match msg.tag {
            MSG_IRQ_NOTIFY => {
                while let Some(byte) = uart.input() {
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
            _ => answer(&msg, None),
        }
    }
}
