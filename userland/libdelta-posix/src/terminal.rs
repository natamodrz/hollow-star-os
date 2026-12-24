//! Reading from the terminal (`svc.uart`) with the settings of `termios` (`src/c/misc.c`): the
//! Terminal window edits lines and shows typed characters itself when asked. A service that cannot
//! (the serial port) answers without `UART_ANSWER_EDITED`, and then each answer counts as typed.

use core::ffi::c_int;

use libdelta::delta_abi::{
    IPC_MAX_DATA, IpcMessage, MSG_PIPE_PTY, MSG_UART_FOREGROUND, MSG_UART_MODE, MSG_UART_READ,
    MSG_UART_SIZE, PTY_ASK, PTY_GROUP, PTY_NEW, PTY_SIZE, SVC_UART, UART_ANSWER_EDITED,
    UART_ANSWER_END, UART_ANSWER_INTERRUPTED, UART_READ_ECHO, UART_READ_KEYS, UART_READ_LINE,
    UART_READ_NO_SIGNALS, UART_READ_RAW_OUTPUT, UART_READ_WAIT, errno as code, signal,
};
use libdelta::{port_call, service_lookup};

use crate::files::Fd;
use crate::{Global, fail};

unsafe extern "C" {
    /// `src/c/misc.c`: `c_lflag`, `c_iflag` and `c_oflag` of the terminal settings.
    fn __delta_tty_flags(local: *mut u32, input: *mut u32, output: *mut u32);
    fn getpgrp() -> c_int;
}

// As in `include/termios.h`.
const ISIG: u32 = 0o1;
const ICANON: u32 = 0o2;
const ECHO: u32 = 0o10;
const ICRNL: u32 = 0o400;
const OPOST_ONLCR: u32 = 0o5;
const EINTR: isize = -4;
const EIO: isize = -5;
const EAGAIN: isize = -11;
const ENOTTY: isize = -25;

/// Bytes of the last answer that the program has not read yet.
static LEFT: Global<([u8; IPC_MAX_DATA], usize, usize)> = Global::new(([0; IPC_MAX_DATA], 0, 0));

/// What the terminal settings ask for, as `flags` of `MSG_UART_READ`.
fn read_flags() -> (u32, bool) {
    let (mut local, mut input, mut output) = (0, 0, 0);
    // SAFETY: the C function only writes the three numbers.
    unsafe { __delta_tty_flags(&mut local, &mut input, &mut output) };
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
    if output & OPOST_ONLCR != OPOST_ONLCR {
        flags |= UART_READ_RAW_OUTPUT;
    }
    (flags, input & ICRNL != 0)
}

/// What the terminal answered last without being read yet: nothing special, the end of input
/// or a signal.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pending {
    Nothing,
    End,
    Interrupted,
}

static PENDING: Global<Pending> = Global::new(Pending::Nothing);

/// Whether the bytes in `LEFT` come from a service that does not edit lines while the program
/// reads lines.
static UNEDITED: Global<bool> = Global::new(false);

/// `O_NONBLOCK` of the terminal: `read` returns `EAGAIN` instead of waiting (readline looks for
/// more typed keys this way).
static NONBLOCK: Global<bool> = Global::new(false);

/// For `fcntl(F_SETFL)` and `fcntl(F_GETFL)` of the terminal.
pub fn nonblocking(set: Option<bool>) -> bool {
    // SAFETY: programs in C have one thread.
    let nonblock = unsafe { NONBLOCK.get() };
    if let Some(set) = set {
        *nonblock = set;
    }
    *nonblock
}

/// The program is on another terminal now (`login_tty`): what came from the old one is gone.
#[unsafe(no_mangle)]
pub extern "C" fn __delta_tty_new() {
    // SAFETY: programs in C have one thread.
    unsafe {
        let left = LEFT.get();
        (left.1, left.2) = (0, 0);
        *PENDING.get() = Pending::Nothing;
        *UNEDITED.get() = false;
    }
    nonblocking(Some(false));
    crate::files::use_terminal();
}

/// Columns, rows and foreground group of the pseudoterminal at `fd`, one of its two sides, after
/// `change` (`PTY_*`).
fn about_pty(fd: c_int, change: u8, size: [u16; 2], group: i64) -> Result<([u16; 2], i64), isize> {
    let Some(Fd::Pair { read, write, .. }) = crate::files::get(fd) else {
        return Err(if crate::files::get(fd).is_some() {
            ENOTTY
        } else {
            code::EBADF
        });
    };
    let mut data = [0; 13];
    data[0] = change;
    data[1..3].copy_from_slice(&size[0].to_le_bytes());
    data[3..5].copy_from_slice(&size[1].to_le_bytes());
    data[5..].copy_from_slice(&group.to_le_bytes());
    // The pipe with what is typed knows about it: the program reads it, and the terminal writes it.
    let ask = |id| crate::pipe::call(MSG_PIPE_PTY, id, &data);
    let reply = match (ask(read), change) {
        (Err(ENOTTY), PTY_ASK | PTY_SIZE | PTY_GROUP) => ask(write)?,
        (reply, _) => reply?,
    };
    let number = |at: usize| u16::from_le_bytes([reply.data[at], reply.data[at + 1]]);
    let group = crate::pipe::long(&reply, 4) as i64;
    Ok(([number(0), number(2)], group))
}

/// Makes the connection at `fd` the program's side of a new pseudoterminal.
#[unsafe(no_mangle)]
pub extern "C" fn __delta_pty_new(fd: c_int, columns: u16, rows: u16) -> c_int {
    match about_pty(fd, PTY_NEW, [columns, rows], 0) {
        Ok(_) => 0,
        Err(error) => fail(error),
    }
}

/// For `ioctl` of a pseudoterminal: its size, after changing it if `set`. The programs in the
/// foreground hear of a change (`SIGWINCH`).
///
/// # Safety
/// Both pointers can be read and written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn __delta_pty_size(
    fd: c_int,
    columns: *mut u16,
    rows: *mut u16,
    set: c_int,
) -> c_int {
    // SAFETY: the caller passes two numbers.
    let wanted = unsafe { [columns.read(), rows.read()] };
    let result = about_pty(fd, PTY_ASK, [0; 2], 0).and_then(|old| match set {
        0 => Ok(old),
        _ => about_pty(fd, PTY_SIZE, wanted, 0).inspect(|new| {
            if new.0 != old.0 && new.1 > 0 {
                let _ = libdelta::send_signal(-(new.1 as isize), signal::WINCH);
            }
        }),
    });
    match result {
        Ok((size, _)) => {
            // SAFETY: as above.
            unsafe {
                columns.write(size[0]);
                rows.write(size[1]);
            }
            0
        }
        Err(error) => fail(error),
    }
}

/// What one request to the terminal brought.
enum Answer {
    /// Bytes, now in `LEFT` (`UNEDITED` tells where they come from).
    Bytes,
    End,
    Interrupted,
    /// Nothing typed yet (or another reader took the place of this one).
    Empty,
}

/// Asks the terminal for input and keeps it in `LEFT`. Without `wait`, it answers at once.
fn fetch(wait: bool) -> Result<Answer, isize> {
    // SAFETY: programs in C have one thread.
    let left = unsafe { LEFT.get() };
    let (mut flags, carriage) = read_flags();
    if !wait {
        flags &= !UART_READ_WAIT;
    }
    let mut request = IpcMessage::new(MSG_UART_READ);
    request.flags = flags;
    let reply = service_lookup(SVC_UART).and_then(|port| port_call(port, &request));
    // A signal ends the wait with `EINTR`; other errors mean that the terminal is gone.
    let reply = reply.map_err(|error| if error == EINTR { EINTR } else { EIO })?;
    if reply.flags & UART_ANSWER_INTERRUPTED != 0 {
        return Ok(Answer::Interrupted);
    }
    if reply.flags & UART_ANSWER_END != 0 {
        return Ok(Answer::End);
    }
    let data = reply.payload();
    if data.is_empty() {
        return Ok(Answer::Empty);
    }
    left.0[..data.len()].copy_from_slice(data);
    (left.1, left.2) = (0, data.len());
    if carriage {
        left.0[..data.len()]
            .iter_mut()
            .filter(|b| **b == b'\r')
            .for_each(|b| *b = b'\n');
    }
    // SAFETY: programs in C have one thread.
    unsafe {
        *UNEDITED.get() = reply.flags & UART_ANSWER_EDITED == 0 && flags & UART_READ_LINE != 0;
    }
    Ok(Answer::Bytes)
}

/// For `poll` and `select`: whether `read` would return at once. Typed bytes wait in `LEFT`.
pub fn input_ready() -> bool {
    // SAFETY: programs in C have one thread.
    let (left, pending) = unsafe { (LEFT.get(), PENDING.get()) };
    if left.1 < left.2 || *pending != Pending::Nothing {
        return true;
    }
    match fetch(false) {
        // A handler ran: `poll` ends with `EINTR`.
        Err(EINTR) => false,
        Ok(Answer::Bytes) | Err(_) => true,
        Ok(Answer::Empty) => false,
        Ok(Answer::End) => {
            *pending = Pending::End;
            true
        }
        Ok(Answer::Interrupted) => {
            *pending = Pending::Interrupted;
            true
        }
    }
}

/// For `poll` and `select` without a time limit when only the terminal is watched: waits until
/// something is typed (kept like in `input_ready`).
pub fn wait_input() {
    // SAFETY: programs in C have one thread.
    let (left, pending) = unsafe { (LEFT.get(), PENDING.get()) };
    if left.1 < left.2 || *pending != Pending::Nothing {
        return;
    }
    match fetch(true) {
        Ok(Answer::End) => *pending = Pending::End,
        Ok(Answer::Interrupted) => *pending = Pending::Interrupted,
        Ok(Answer::Bytes | Answer::Empty) | Err(_) => {}
    }
}

/// For `tcsetattr` (`src/c/misc.c`): tells the terminal the new settings (`MSG_UART_MODE`), so
/// that Ctrl+C makes a signal as soon as `ISIG` is on again.
#[unsafe(no_mangle)]
pub extern "C" fn __delta_tty_mode() {
    // Every time: another program on the terminal may have changed the mode meanwhile.
    let mut request = IpcMessage::new(MSG_UART_MODE);
    request.flags = read_flags().0 & !UART_READ_WAIT;
    if let Ok(port) = service_lookup(SVC_UART) {
        let _ = port_call(port, &request);
    }
}

/// `read` from the terminal: a line at most in line mode, else what was typed. `0` = end of
/// input, `-1` with `errno` = a signal came or the terminal is gone.
pub fn read(out: &mut [u8]) -> isize {
    crate::files::flush_out();
    // SAFETY: programs in C have one thread.
    let (left, pending, unedited) = unsafe { (LEFT.get(), PENDING.get(), UNEDITED.get()) };
    // Without waiting, ask first: what comes is kept in `LEFT` or `PENDING`.
    if left.1 == left.2 && *pending == Pending::Nothing && nonblocking(None) && !input_ready() {
        return fail(EAGAIN) as isize;
    }
    match core::mem::replace(pending, Pending::Nothing) {
        Pending::End => return 0,
        Pending::Interrupted => return fail(EINTR) as isize,
        Pending::Nothing => {}
    }
    if left.1 == left.2 {
        match fetch(true) {
            Err(error) => return fail(error) as isize,
            Ok(Answer::Interrupted) => return fail(EINTR) as isize,
            Ok(Answer::End | Answer::Empty) => return 0,
            Ok(Answer::Bytes) => {}
        }
    }
    // A service that does not edit lines gives one character at a time: collect them up to the
    // end of the line, as before.
    if *unedited {
        return read_unedited(out, left);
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
    if let Ok((_, group)) = about_pty(fd, PTY_ASK, [0; 2], 0) {
        return group as c_int;
    }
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
    if group > 0 && about_pty(fd, PTY_GROUP, [0; 2], group.into()).is_ok() {
        return 0;
    }
    if crate::files::isatty(fd) == 0 {
        return fail(-25);
    }
    if group <= 0 {
        return fail(-22);
    }
    foreground(group.into()).map_or(0, |_| 0)
}
