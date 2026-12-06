//! Reading from the terminal (`svc.uart`) with the settings of `termios` (`src/c/misc.c`): the
//! Terminal window edits lines and shows typed characters itself when asked. A service that cannot
//! (the serial port) answers without `UART_ANSWER_EDITED`, and then each answer counts as typed.

use core::ffi::c_int;

use libdelta::delta_abi::{
    IPC_MAX_DATA, IpcMessage, MSG_UART_FOREGROUND, MSG_UART_READ, MSG_UART_SIZE, SVC_UART,
    UART_ANSWER_EDITED, UART_ANSWER_END, UART_ANSWER_INTERRUPTED, UART_READ_ECHO, UART_READ_KEYS,
    UART_READ_LINE, UART_READ_NO_SIGNALS, UART_READ_WAIT,
};
use libdelta::{port_call, service_lookup};

use crate::{Global, fail};

unsafe extern "C" {
    /// `src/c/misc.c`: `c_lflag` and `c_iflag` of the terminal settings.
    fn __delta_tty_flags(local: *mut u32, input: *mut u32);
    fn getpgrp() -> c_int;
}

// As in `include/termios.h`.
const ISIG: u32 = 0o1;
const ICANON: u32 = 0o2;
const ECHO: u32 = 0o10;
const ICRNL: u32 = 0o400;
const EINTR: isize = -4;
const EIO: isize = -5;

/// Bytes of the last answer that the program has not read yet.
static LEFT: Global<([u8; IPC_MAX_DATA], usize, usize)> = Global::new(([0; IPC_MAX_DATA], 0, 0));

/// What the terminal settings ask for, as `flags` of `MSG_UART_READ`.
fn read_flags() -> (u32, bool) {
    let (mut local, mut input) = (0, 0);
    // SAFETY: the C function only writes the two numbers.
    unsafe { __delta_tty_flags(&mut local, &mut input) };
    let mut flags = UART_READ_WAIT | UART_READ_KEYS;
    if local & ICANON != 0 {
        flags |= UART_READ_LINE;
    }
    if local & ECHO != 0 {
        flags |= UART_READ_ECHO;
    }
    if local & ISIG == 0 {
        flags |= UART_READ_NO_SIGNALS;
    }
    (flags, input & ICRNL != 0)
}

/// `read` from the terminal: a line at most in line mode, else what was typed. `0` = end of
/// input, `-1` with `errno` = a signal came or the terminal is gone.
pub fn read(out: &mut [u8]) -> isize {
    crate::files::flush_out();
    // SAFETY: programs in C have one thread.
    let left = unsafe { LEFT.get() };
    if left.1 == left.2 {
        let (flags, carriage) = read_flags();
        let mut request = IpcMessage::new(MSG_UART_READ);
        request.flags = flags;
        let reply = service_lookup(SVC_UART).and_then(|port| port_call(port, &request));
        let Ok(reply) = reply else {
            return fail(EIO) as isize;
        };
        if reply.flags & UART_ANSWER_INTERRUPTED != 0 {
            return fail(EINTR) as isize;
        }
        if reply.flags & UART_ANSWER_END != 0 {
            return 0;
        }
        let data = reply.payload();
        left.0[..data.len()].copy_from_slice(data);
        (left.1, left.2) = (0, data.len());
        if carriage {
            left.0[..data.len()]
                .iter_mut()
                .filter(|b| **b == b'\r')
                .for_each(|b| *b = b'\n');
        }
        // A service that does not edit lines gives one character at a time: collect them up to
        // the end of the line, as before.
        if reply.flags & UART_ANSWER_EDITED == 0 && flags & UART_READ_LINE != 0 {
            return read_unedited(out, left);
        }
    }
    let count = (left.2 - left.1).min(out.len());
    out[..count].copy_from_slice(&left.0[left.1..left.1 + count]);
    left.1 += count;
    count as isize
}

/// A line from a service that does not edit lines (the serial port).
fn read_unedited(out: &mut [u8], left: &mut ([u8; IPC_MAX_DATA], usize, usize)) -> isize {
    let mut len = 0;
    loop {
        while left.1 < left.2 && len < out.len() {
            let byte = left.0[left.1];
            left.1 += 1;
            out[len] = byte;
            len += 1;
            if byte == b'\n' {
                return len as isize;
            }
        }
        if len == out.len() {
            return len as isize;
        }
        let Ok(byte) = libdelta::read_char() else {
            return len as isize;
        };
        let byte = if byte == b'\r' { b'\n' } else { byte };
        (left.0[0], left.1, left.2) = (byte, 0, 1);
    }
}

/// Columns and rows of the terminal, `None` if it does not tell.
fn size() -> Option<(u16, u16)> {
    let port = service_lookup(SVC_UART).ok()?;
    let reply = port_call(port, &IpcMessage::new(MSG_UART_SIZE)).ok()?;
    let data = reply.payload();
    if reply.flags & UART_ANSWER_EDITED == 0 || data.len() < 4 {
        return None;
    }
    let number = |i: usize| u16::from_le_bytes([data[i], data[i + 1]]);
    Some((number(0), number(2)))
}

/// For `ioctl(TIOCGWINSZ)`: writes columns and rows, 80 × 24 if the terminal does not tell.
///
/// # Safety
/// Both pointers can be written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __delta_tty_size(columns: *mut u16, rows: *mut u16) {
    let (c, r) = size().unwrap_or((80, 24));
    // SAFETY: the caller passes two writable numbers.
    unsafe {
        columns.write(c);
        rows.write(r);
    }
}

/// Asks the terminal for its foreground process group, or sets it to `group` if not negative.
fn foreground(group: i64) -> Option<i64> {
    let port = service_lookup(SVC_UART).ok()?;
    let mut request = IpcMessage::from_bytes(MSG_UART_FOREGROUND, &group.to_le_bytes());
    request.flags = u32::from(group >= 0);
    let reply = port_call(port, &request).ok()?;
    let data = reply.payload();
    if reply.flags & UART_ANSWER_EDITED == 0 || data.len() < 8 {
        return None;
    }
    let mut bytes = [0; 8];
    bytes.copy_from_slice(&data[..8]);
    Some(i64::from_le_bytes(bytes))
}

#[unsafe(no_mangle)]
pub extern "C" fn tcgetpgrp(fd: c_int) -> c_int {
    if crate::files::isatty(fd) == 0 {
        return fail(-25);
    }
    match foreground(-1) {
        Some(group) if group > 0 => group as c_int,
        // SAFETY: a C function without arguments.
        _ => unsafe { getpgrp() },
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn tcsetpgrp(fd: c_int, group: c_int) -> c_int {
    if crate::files::isatty(fd) == 0 {
        return fail(-25);
    }
    if group <= 0 {
        return fail(-22);
    }
    foreground(group.into()).map_or(0, |_| 0)
}
