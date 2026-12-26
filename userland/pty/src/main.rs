#![no_std]
#![no_main]

//! The terminal of programs in a pseudoterminal (`<pty.h>`), as `/system/bin/pty`. `login_tty` starts
//! it above the program, which finds here its own `svc.uart`, as programs do in the Terminal window.
//! What they write goes to the other side (`FD`), and what comes from there was typed.
//!
//!   pty <descriptor of the pseudoterminal> <descriptor that hears "ready"> <process id>

use core::ffi::{CStr, c_char, c_int, c_ulong, c_void};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicI32, Ordering};

use libdelta::delta_abi::{
    IPC_MAX_DATA, IpcMessage, MSG_UART_ACK, MSG_UART_FOREGROUND, MSG_UART_MODE, MSG_UART_READ,
    MSG_UART_SIZE, MSG_UART_WRITE, SVC_UART, UART_ANSWER_EDITED, UART_ANSWER_END, errno, signal,
};
use libdelta::{getpid, port_create, port_recv, port_reply, port_send, send_signal};
use libdelta::{println, service_register_for_children};
use line_input::{Input, Screen};

// The library with the functions below.
extern crate libdelta_posix;

unsafe extern "C" {
    fn atoi(text: *const c_char) -> c_int;
    fn read(fd: c_int, out: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, data: *const c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
    fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
    fn tcsetpgrp(fd: c_int, group: c_int) -> c_int;
    fn tcgetpgrp(fd: c_int) -> c_int;
    fn __delta_pty_size(fd: c_int, columns: *mut u16, rows: *mut u16, set: c_int) -> c_int;
    #[link_name = "signal"]
    fn set_handler(number: c_int, handler: usize) -> usize;
    fn pthread_create(
        thread: *mut c_ulong,
        attributes: *const c_void,
        start: extern "C" fn(*mut c_void) -> *mut c_void,
        argument: *mut c_void,
    ) -> c_int;
}

/// Messages of the two threads to the first one. Typed text; none when the other side is closed.
const TYPED: u64 = 0x5459_5045;
/// The program has ended, with the status in `flags`.
const ENDED: u64 = 0x454E_4445;

const SIG_DFL: usize = 0;
const SIG_IGN: usize = 1;

static FD: AtomicI32 = AtomicI32::new(-1);
static PORT: AtomicI32 = AtomicI32::new(0);
static PROGRAM: AtomicI32 = AtomicI32::new(0);

/// What programs show.
struct Output {
    /// `\n` becomes `\r\n`.
    new_lines: bool,
}

impl Screen for Output {
    fn write(&mut self, bytes: &[u8]) {
        let mut out = [0; 2 * IPC_MAX_DATA];
        for part in bytes.chunks(IPC_MAX_DATA) {
            let mut len = 0;
            for &byte in part {
                if byte == b'\n' && self.new_lines {
                    out[len] = b'\r';
                    len += 1;
                }
                out[len] = byte;
                len += 1;
            }
            // SAFETY: the first `len` bytes are readable. Nobody may listen any more.
            unsafe { write(FD.load(Ordering::Relaxed), out.as_ptr().cast(), len) };
        }
    }
}

fn tell(message: &IpcMessage) -> bool {
    loop {
        match port_send(PORT.load(Ordering::Relaxed) as usize, message) {
            Err(errno::EINTR) => {}
            result => return result.is_ok(),
        }
    }
}

/// The second thread: reads what is typed on the other side.
extern "C" fn listen(_: *mut c_void) -> *mut c_void {
    loop {
        let mut message = IpcMessage::new(TYPED);
        // SAFETY: `data` is writable for its length.
        let count = unsafe {
            read(
                FD.load(Ordering::Relaxed),
                message.data.as_mut_ptr().cast(),
                IPC_MAX_DATA,
            )
        };
        if count < 0 {
            // A signal came in between.
            libdelta::sleep_ms(5);
            continue;
        }
        message.len = count as u32;
        if !tell(&message) || count == 0 {
            return null_mut();
        }
    }
}

/// The third thread: waits for the program.
extern "C" fn wait(_: *mut c_void) -> *mut c_void {
    let mut status = 0;
    let program = PROGRAM.load(Ordering::Relaxed);
    // SAFETY: `status` is writable. Other answers mean that a signal came in between.
    while unsafe { waitpid(program, &mut status, 0) } != program {
        libdelta::sleep_ms(5);
    }
    let mut message = IpcMessage::new(ENDED);
    message.flags = status as u32;
    tell(&message);
    null_mut()
}

/// Sends a signal to the program and its group. In its first moments it has none yet (`login_tty`).
fn signal_program(number: u32) {
    let program = PROGRAM.load(Ordering::Relaxed) as isize;
    if send_signal(-program, number) == Err(errno::ESRCH) {
        let _ = send_signal(program, number);
    }
}

/// Somebody ends this program instead of the one below it.
extern "C" fn pass_on(number: c_int) {
    signal_program(number as u32);
}

struct Terminal {
    input: Input,
    /// Process group that gets the signals of keys.
    foreground: i64,
    /// Nobody is on the other side.
    closed: bool,
}

impl Terminal {
    fn output(&self) -> Output {
        Output {
            new_lines: self.input.new_lines(),
        }
    }

    fn typed(&mut self, bytes: &[u8]) {
        let mut output = self.output();
        for byte in bytes {
            let number = match byte {
                0x03 => signal::INT,
                0x1A => signal::TSTP,
                0x1C => signal::QUIT,
                _ => 0,
            };
            if number == 0 || !self.input.signals() {
                self.input.type_bytes(&[*byte], &mut output);
                continue;
            }
            // The signal first, so that a reader that learns about it finds its handler has run.
            let _ = send_signal(-(self.foreground as isize), number);
            self.input.interrupt(&[b'^', byte | 0x40], &mut output);
        }
    }

    /// The other side is closed: the programs hear of it, also if they are stopped.
    fn hang_up(&mut self) {
        self.closed = true;
        for number in [signal::HUP, signal::CONT] {
            let _ = send_signal(-(self.foreground as isize), number);
            signal_program(number);
        }
        let mut output = self.output();
        self.input.interrupt(&[], &mut output);
    }

    fn serve(&mut self, request: &IpcMessage) {
        let answer = |data: &[u8], flags: u32| {
            let mut reply = IpcMessage::from_bytes(MSG_UART_ACK, data);
            reply.flags = flags;
            let _ = port_reply(request, &reply);
        };
        let mut output = self.output();
        match request.tag {
            MSG_UART_WRITE => {
                output.write(request.payload());
                let mut reply = IpcMessage::new(MSG_UART_ACK);
                reply.len = request.payload().len() as u32;
                let _ = port_reply(request, &reply);
            }
            MSG_UART_READ if self.closed => answer(&[], UART_ANSWER_EDITED | UART_ANSWER_END),
            MSG_UART_READ => {
                self.input.request(request, &mut output);
            }
            MSG_UART_MODE => {
                self.input.set_mode(request.flags);
                answer(&[], UART_ANSWER_EDITED);
            }
            MSG_UART_SIZE => {
                let (mut columns, mut rows) = (80u16, 24u16);
                // SAFETY: both are writable.
                unsafe { __delta_pty_size(FD.load(Ordering::Relaxed), &mut columns, &mut rows, 0) };
                let mut size = [0; 4];
                size[..2].copy_from_slice(&columns.to_le_bytes());
                size[2..].copy_from_slice(&rows.to_le_bytes());
                answer(&size, UART_ANSWER_EDITED);
            }
            MSG_UART_FOREGROUND => {
                if request.flags == 1 {
                    let mut group = [0; 8];
                    group.copy_from_slice(&request.data[..8]);
                    self.set_foreground(i64::from_le_bytes(group));
                }
                answer(&self.foreground.to_le_bytes(), UART_ANSWER_EDITED);
            }
            _ => answer(&[], 0),
        }
    }

    fn set_foreground(&mut self, group: i64) {
        if group > 0 {
            self.foreground = group;
            // SAFETY: only numbers. The other side sends `SIGWINCH` to this group.
            unsafe { tcsetpgrp(FD.load(Ordering::Relaxed), group as c_int) };
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn main(count: c_int, arguments: *mut *mut c_char, _: *mut *mut c_char) -> c_int {
    let number = |at: usize| {
        if at >= count as usize {
            return -1;
        }
        // SAFETY: there are `count` arguments, strings that end with zero.
        unsafe { atoi(CStr::from_ptr(*arguments.add(at)).as_ptr()) }
    };
    let (fd, ready, program) = (number(1), number(2), number(3));
    // SAFETY: only a number.
    if program <= 1 || unsafe { tcgetpgrp(fd) } < 0 {
        println!("pty: programs start this for a pseudoterminal");
        return 1;
    }
    let Ok(port) = port_create(16) else {
        return 1;
    };
    if service_register_for_children(SVC_UART, port).is_err() {
        return 1;
    }
    FD.store(fd, Ordering::Relaxed);
    PORT.store(port as i32, Ordering::Relaxed);
    PROGRAM.store(program, Ordering::Relaxed);
    for number in [signal::HUP, signal::TERM] {
        // SAFETY: the handler only sends a signal.
        unsafe { set_handler(number as c_int, pass_on as *const () as usize) };
    }
    for number in [signal::INT, signal::QUIT, signal::TSTP, signal::PIPE] {
        // SAFETY: only numbers.
        unsafe { set_handler(number as c_int, SIG_IGN) };
    }
    let mut terminal = Terminal {
        input: Input::new(),
        foreground: 0,
        closed: false,
    };
    terminal.set_foreground(program.into());
    for start in [listen, wait] {
        let mut thread = 0;
        // SAFETY: `thread` is writable, and the functions use no argument.
        if unsafe { pthread_create(&mut thread, null_mut(), start, null_mut()) } != 0 {
            return 1;
        }
    }
    // SAFETY: one byte, and the descriptor is not used after it.
    unsafe {
        write(ready, [1u8].as_ptr().cast(), 1);
        close(ready);
    }
    loop {
        let Ok(message) = port_recv(port) else {
            continue;
        };
        let own = message.sender_pid == getpid() as u64;
        match message.tag {
            TYPED if own && message.len == 0 => terminal.hang_up(),
            TYPED if own => terminal.typed(message.payload()),
            ENDED if own => return end(message.flags as c_int),
            _ => terminal.serve(&message),
        }
    }
}

/// Ends in the same way as the program.
fn end(status: c_int) -> c_int {
    let number = status & 0x7F;
    if number != 0 {
        // SAFETY: only numbers.
        unsafe { set_handler(number, SIG_DFL) };
        let _ = send_signal(getpid() as isize, number as u32);
        return 128 + number;
    }
    (status >> 8) & 0xFF
}
