#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! Date and time (`svc.clock`) from the battery-powered clock of the PC. Runs in Ring 3.

use core::arch::asm;

use libdelta::delta_abi::{ClockPacket, IpcMessage, MSG_CLOCK_ACK, SVC_CLOCK, pack_msg};
use libdelta::{Result, port_create, port_recv, port_reply, service_register};

const INDEX: u16 = 0x70;
const DATA: u16 = 0x71;

const STATUS_A: u8 = 0x0A;
const UPDATING: u8 = 1 << 7;
const STATUS_B: u8 = 0x0B;
const HOURS_24: u8 = 1 << 1;
const BINARY: u8 = 1 << 2;
const AFTERNOON: u8 = 1 << 7;

/// Second, minute, hour, day, month and year.
const REGISTERS: [u8; 6] = [0x00, 0x02, 0x04, 0x07, 0x08, 0x09];

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    serve().map_or(1, |()| 0)
}

fn serve() -> Result<()> {
    let port = port_create(8)?;
    service_register(SVC_CLOCK, port)?;
    loop {
        let msg = port_recv(port)?;
        let reply = match time() {
            Some(time) => pack_msg(MSG_CLOCK_ACK, &time),
            None => IpcMessage::new(MSG_CLOCK_ACK),
        };
        let _ = port_reply(&msg, &reply);
    }
}

/// `None` without a working clock.
fn time() -> Option<ClockPacket> {
    // Two equal results cannot come from the middle of an update.
    let mut last = registers();
    for _ in 0..10 {
        let now = registers();
        if now == last {
            return decode(now, read(STATUS_B));
        }
        last = now;
    }
    None
}

fn registers() -> [u8; 6] {
    for _ in 0..10_000 {
        if read(STATUS_A) & UPDATING == 0 {
            break;
        }
    }
    REGISTERS.map(read)
}

fn decode(values: [u8; 6], format: u8) -> Option<ClockPacket> {
    let number = |value: u8| {
        if format & BINARY != 0 {
            value
        } else {
            (value >> 4) * 10 + (value & 0xF)
        }
    };
    let [second, minute, hour, day, month, year] = values;
    let mut hour_24 = number(hour & !AFTERNOON);
    if format & HOURS_24 == 0 {
        hour_24 = hour_24 % 12 + if hour & AFTERNOON != 0 { 12 } else { 0 };
    }
    let time = ClockPacket {
        year: 2000 + u16::from(number(year)),
        month: number(month),
        day: number(day),
        hour: hour_24,
        minute: number(minute),
        second: number(second),
        _pad: 0,
    };
    let valid = (1..=12).contains(&time.month)
        && (1..=31).contains(&time.day)
        && time.hour < 24
        && time.minute < 60
        && time.second < 60;
    valid.then_some(time)
}

fn read(register: u8) -> u8 {
    let value;
    // SAFETY: the kernel granted these ports, and no other program uses them. They cannot affect
    // memory.
    unsafe {
        asm!("out dx, al", in("dx") INDEX, in("al") register, options(nostack));
        asm!("in al, dx", in("dx") DATA, out("al") value, options(nostack));
    }
    value
}
