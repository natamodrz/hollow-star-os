#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! Date and time (`svc.clock`) from the battery-powered clock of the PC. Runs in Ring 3.

use core::arch::asm;

use libdelta::delta_abi::{
    ClockPacket, IpcMessage, MSG_CLOCK_ACK, MSG_CLOCK_SET, MSG_CLOCK_SYNC_INFO, SVC_CLOCK,
    pack_msg, unpack_msg,
};
use libdelta::{
    Result, port_create, port_recv, port_reply, service_register, unix_time, uptime_ms,
};

const INDEX: u16 = 0x70;
const DATA: u16 = 0x71;

const STATUS_A: u8 = 0x0A;
const UPDATING: u8 = 1 << 7;
const STATUS_B: u8 = 0x0B;
const HOURS_24: u8 = 1 << 1;
const BINARY: u8 = 1 << 2;
const SET_CLOCK: u8 = 1 << 7;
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
    let mut last_ntp_sync: Option<ClockPacket> = None;
    let mut seconds = Seconds::default();
    loop {
        let msg = port_recv(port)?;
        let reply = match msg.tag {
            MSG_CLOCK_SET => match unpack_msg::<ClockPacket>(&msg).filter(valid_clock) {
                Some(new_time) => {
                    write_clock(&new_time);
                    if msg.flags & 1 != 0 {
                        last_ntp_sync = Some(new_time);
                    }
                    let current = time().unwrap_or(new_time);
                    pack_msg(MSG_CLOCK_ACK, &current)
                }
                None => IpcMessage::new(MSG_CLOCK_ACK),
            },
            MSG_CLOCK_SYNC_INFO => match last_ntp_sync {
                Some(synced) => pack_msg(MSG_CLOCK_ACK, &synced),
                None => IpcMessage::new(MSG_CLOCK_ACK),
            },
            _ => match time() {
                Some(time) => {
                    let mut reply = pack_msg(MSG_CLOCK_ACK, &time);
                    reply.flags = seconds.part(unix_time(&time) * 1000, uptime_ms() as i64);
                    reply
                }
                None => IpcMessage::new(MSG_CLOCK_ACK),
            },
        };
        let _ = port_reply(&msg, &reply);
    }
}

/// When the seconds of the clock begin. The chip does not say it, but every look at it gives two
/// limits for the difference between its time and the uptime, which come closer to each other.
#[derive(Default)]
struct Seconds {
    /// The time of day minus the uptime is at least this, and what programs get. It only grows, so
    /// that the time never goes back.
    least: i64,
    most: i64,
}

impl Seconds {
    /// The milliseconds since the second `chip` (in ms) began, at the uptime `up`.
    fn part(&mut self, chip: i64, up: i64) -> u32 {
        let (least, most) = (chip - up, chip + 999 - up);
        (self.least, self.most) = (self.least.max(least), self.most.min(most));
        if self.least > self.most {
            // The first look, a clock that was set, or one that goes slower than the uptime.
            let near = self.least - most < 500 && self.least >= most;
            (self.least, self.most) = if near { (most, most) } else { (least, most) };
        }
        (self.least - least).clamp(0, 999) as u32
    }
}

fn valid_clock(time: &ClockPacket) -> bool {
    let days = match time.month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let y = time.year;
            if y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400)) {
                29
            } else {
                28
            }
        }
        _ => return false,
    };
    (2000..=2099).contains(&time.year)
        && (1..=days).contains(&time.day)
        && time.hour < 24
        && time.minute < 60
        && time.second < 60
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

fn write_clock(time: &ClockPacket) {
    for _ in 0..10_000 {
        if read(STATUS_A) & UPDATING == 0 {
            break;
        }
    }
    let format = read(STATUS_B);
    write(STATUS_B, format | SET_CLOCK);
    let encode = |value: u8| {
        if format & BINARY != 0 {
            value
        } else {
            ((value / 10) << 4) | (value % 10)
        }
    };
    let hour = if format & HOURS_24 != 0 {
        encode(time.hour)
    } else {
        let h12 = match time.hour % 12 {
            0 => 12,
            h => h,
        };
        encode(h12) | if time.hour >= 12 { AFTERNOON } else { 0 }
    };
    let values = [
        encode(time.second),
        encode(time.minute),
        hour,
        encode(time.day),
        encode(time.month),
        encode((time.year - 2000) as u8),
    ];
    for (register, value) in REGISTERS.into_iter().zip(values) {
        write(register, value);
    }
    write(STATUS_B, format & !SET_CLOCK);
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

fn write(register: u8, value: u8) {
    // SAFETY: the kernel granted these ports, and no other program uses them. They cannot affect
    // memory.
    unsafe {
        asm!("out dx, al", in("dx") INDEX, in("al") register, options(nostack));
        asm!("out dx, al", in("dx") DATA, in("al") value, options(nostack));
    }
}
