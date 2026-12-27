//! Commands about the system for the terminal, in one program: `ps`, `top`, `free`, `df`, `uptime`,
//! `pidof` and `killall`. BusyBox has them too, but reads files of Linux in `/proc` for them. `run`
//! starts a program (`run.rs`). As with `nettools`, `/system/bin/systools.applets` lists the names for Bash.

#![no_std]
#![no_main]

extern crate libdelta_posix;

use core::ffi::{CStr, c_char, c_int, c_void};
use core::fmt::{self, Write};

use libdelta::delta_abi::{ProcessInfo, errno, signal};
use libdelta::{cpu_times, fs, processes, send_signal, swap_info, sys_caps, uptime_ms};

/// `struct pollfd`.
#[repr(C)]
struct Pollfd {
    fd: c_int,
    events: i16,
    revents: i16,
}

/// `struct winsize`.
#[repr(C)]
#[derive(Default)]
struct Winsize {
    rows: u16,
    columns: u16,
    pixels: [u16; 2],
}

/// `struct termios`, which only the C library looks into.
#[repr(C, align(8))]
struct Settings([u8; 128]);

const POLLIN: i16 = 1;
const TIOCGWINSZ: core::ffi::c_ulong = 0x5413;

unsafe extern "C" {
    fn write(fd: c_int, data: *const c_void, count: usize) -> isize;
    fn read(fd: c_int, data: *mut c_void, count: usize) -> isize;
    fn poll(fds: *mut Pollfd, count: usize, timeout_ms: c_int) -> c_int;
    fn isatty(fd: c_int) -> c_int;
    fn ioctl(fd: c_int, request: core::ffi::c_ulong, ...) -> c_int;
    fn tcgetattr(fd: c_int, settings: *mut Settings) -> c_int;
    fn tcsetattr(fd: c_int, when: c_int, settings: *const Settings) -> c_int;
    fn cfmakeraw(settings: *mut Settings);
}

/// Collects text for standard output or the error output.
struct Out {
    fd: c_int,
    bytes: [u8; 1024],
    len: usize,
}

impl Out {
    const fn new(fd: c_int) -> Self {
        Self {
            fd,
            bytes: [0; 1024],
            len: 0,
        }
    }

    fn flush(&mut self) {
        let mut rest = &self.bytes[..self.len];
        while !rest.is_empty() {
            // SAFETY: the pointer and length come from a live slice.
            let done = unsafe { write(self.fd, rest.as_ptr().cast(), rest.len()) };
            if done <= 0 {
                break;
            }
            rest = &rest[done as usize..];
        }
        self.len = 0;
    }
}

impl Write for Out {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for &byte in text.as_bytes() {
            if self.len == self.bytes.len() {
                self.flush();
            }
            self.bytes[self.len] = byte;
            self.len += 1;
        }
        Ok(())
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        self.flush();
    }
}

macro_rules! complain {
    ($($arg:tt)*) => { { let _ = writeln!(Out::new(2), $($arg)*); } };
}

mod run;
mod swap;

const MAX_ARGS: usize = 32;
/// Most programs that are listed.
const MOST: usize = 128;

/// # Safety
///
/// `argv` holds `argc` strings that end with zero, as `libdelta-posix` gives them.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn main(
    argc: c_int,
    argv: *const *const c_char,
    _envp: *const c_void,
) -> c_int {
    let mut list = [""; MAX_ARGS];
    let count = (argc.max(0) as usize).min(MAX_ARGS);
    for (i, place) in list.iter_mut().enumerate().take(count) {
        // SAFETY: libdelta-posix gives `argc` strings that end with zero and live until `main`
        // returns.
        let text = unsafe { CStr::from_ptr(*argv.add(i)) };
        *place = text.to_str().unwrap_or("");
    }
    let mut args = &list[..count];
    let name = |path: &'static str| path.rsplit('/').next().unwrap_or(path);
    let mut command = args.first().map_or("systools", |first| name(first));
    if command == "systools" && args.len() > 1 {
        command = args[1];
        args = &args[1..];
    }
    let args = &args[1.min(args.len())..];
    if command == "run" {
        let place = count - args.len().min(count);
        // SAFETY: the program stands at `place`, or the null pointer behind the last argument, and
        // everything ends with zero.
        return unsafe { run::run(args.first().unwrap_or(&""), argv.add(place)) };
    }
    let result = match command {
        "ps" => ps(),
        "top" => top(args),
        "free" => free(args),
        "df" => df(args),
        "uptime" => uptime(),
        "pidof" => return pidof(args),
        "killall" => return killall(args),
        "swap" | "swapon" | "swapoff" => return swap::command(command, args),
        _ => {
            complain!(
                "System commands: ps, top, free, df, uptime, pidof, killall, run, swap, swapon, swapoff"
            );
            return 2;
        }
    };
    match result {
        Ok(()) => 0,
        Err(code) => {
            complain!("{command}: error {code}");
            1
        }
    }
}

type Done = Result<(), isize>;

struct Programs {
    list: [ProcessInfo; MOST],
    count: usize,
}

impl Programs {
    fn now() -> Result<Self, isize> {
        let mut list = [ProcessInfo::default(); MOST];
        let count = processes(&mut list)?;
        Ok(Self { list, count })
    }

    fn all(&self) -> &[ProcessInfo] {
        &self.list[..self.count]
    }
}

fn name(program: &ProcessInfo) -> &str {
    let len = usize::from(program.name_len).min(program.name.len());
    core::str::from_utf8(&program.name[..len]).unwrap_or("?")
}

/// Hundredths of a second as `minutes:seconds.hundredths`.
struct Time(u64);

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (seconds, rest) = (self.0 / 100, self.0 % 100);
        write!(f, "{:>4}:{:02}.{rest:02}", seconds / 60, seconds % 60)
    }
}

/// Bytes with one digit after the point.
struct Size(u64);

impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let mut unit = 0;
        let mut tenths = self.0.saturating_mul(10) / 1024;
        while tenths >= 10240 && unit < 3 {
            tenths /= 1024;
            unit += 1;
        }
        let unit = ["K", "M", "G", "T"][unit];
        write!(f, "{:>6}.{}{unit}", tenths / 10, tenths % 10)
    }
}

fn ps() -> Done {
    let programs = Programs::now()?;
    let mut out = Out::new(1);
    let _ = writeln!(out, "  PID  PPID  USER    MEMORY       TIME  COMMAND");
    for p in programs.all() {
        let _ = writeln!(
            out,
            "{:>5} {:>5} {:>5}  {} {}  {}",
            p.pid,
            p.parent,
            p.user,
            Size(u64::from(p.memory_kib) * 1024),
            Time(p.ticks),
            name(p)
        );
    }
    Ok(())
}

fn free(args: &[&str]) -> Done {
    let caps = sys_caps()?;
    let used = caps.ram_total_bytes.saturating_sub(caps.ram_free_bytes);
    let mut out = Out::new(1);
    let _ = writeln!(out, "             total        used        free");
    let [pages, free_pages, ..] = swap_info().map(|pages| u64::from(pages) * swap::PAGE);
    let memory = [caps.ram_total_bytes, used, caps.ram_free_bytes];
    let swap = [pages, pages - free_pages, free_pages];
    for (name, all) in [("Memory: ", memory), ("Swap:   ", swap)] {
        let _ = write!(out, "{name}");
        for bytes in all {
            let _ = match args.first() {
                Some(&"-b") => write!(out, "  {bytes:>10}"),
                Some(&"-k") => write!(out, "  {:>10}", bytes / 1024),
                Some(&"-m") => write!(out, "  {:>10}", bytes / (1024 * 1024)),
                _ => write!(out, "   {}", Size(bytes)),
            };
        }
        let _ = writeln!(out);
    }
    Ok(())
}

fn df(args: &[&str]) -> Done {
    let folders = args.iter().filter(|a| !a.starts_with('-'));
    let wanted = folders.clone().next().is_some();
    let mut out = Out::new(1);
    let _ = writeln!(out, "Type          Size      Used      Free  Use%  Folder");
    fs::partitions(|p| {
        // Without folders all of them, otherwise those with the given names.
        if wanted
            && !folders
                .clone()
                .any(|f| f.trim_end_matches('/') == p.path.trim_end_matches('/'))
        {
            return;
        }
        let used = p.total_bytes.saturating_sub(p.free_bytes);
        let percent = (used * 100).div_ceil(p.total_bytes.max(1));
        let _ = writeln!(
            out,
            "{:<8}  {}  {}  {}  {percent:>3}%  {}{}",
            p.kind,
            Size(p.total_bytes),
            Size(used),
            Size(p.free_bytes),
            p.path,
            if p.writable { "" } else { " (read only)" }
        );
    })
}

fn uptime() -> Done {
    let mut out = Out::new(1);
    let _ = write_uptime(&mut out);
    Ok(())
}

fn write_uptime(out: &mut Out) -> fmt::Result {
    let minutes = uptime_ms() / 60_000;
    let (days, hours) = (minutes / 1440, minutes / 60 % 24);
    write!(out, "up ")?;
    if days > 0 {
        write!(out, "{days} d ")?;
    }
    let programs = Programs::now().map_or(0, |p| p.count);
    let cores = sys_caps().map_or(1, |caps| caps.cpu_count);
    writeln!(
        out,
        "{hours}:{:02}, {programs} programs, {cores} processor(s)",
        minutes % 60
    )
}

fn pidof(args: &[&str]) -> c_int {
    let Ok(programs) = Programs::now() else {
        return 1;
    };
    let mut found = false;
    let mut out = Out::new(1);
    for p in programs.all().iter().filter(|p| args.contains(&name(p))) {
        let _ = write!(out, "{}{}", if found { " " } else { "" }, p.pid);
        found = true;
    }
    if found {
        let _ = writeln!(out);
    }
    c_int::from(!found)
}

/// `killall [-signal] name...`
fn killall(args: &[&str]) -> c_int {
    let (number, names) = match args {
        [first, names @ ..] if first.starts_with('-') => {
            let text = first[1..].trim_start_matches("SIG");
            let number = match text {
                "HUP" => signal::HUP,
                "INT" => signal::INT,
                "QUIT" => signal::QUIT,
                "KILL" => signal::KILL,
                "TERM" => signal::TERM,
                "STOP" => signal::STOP,
                "CONT" => signal::CONT,
                _ => match text.parse() {
                    Ok(number) => number,
                    Err(_) => {
                        complain!("killall: unknown signal {text}");
                        return 2;
                    }
                },
            };
            (number, names)
        }
        names => (signal::TERM, names),
    };
    if names.is_empty() {
        complain!("usage: killall [-signal] name...");
        return 2;
    }
    let Ok(programs) = Programs::now() else {
        return 1;
    };
    let mut result = 0;
    for wanted in names {
        let mut found = false;
        for p in programs.all().iter().filter(|p| name(p) == *wanted) {
            found = true;
            if let Err(code) = send_signal(p.pid as isize, number) {
                let why = match code {
                    errno::EPERM | errno::EACCES => "not allowed",
                    _ => "it has ended",
                };
                complain!("killall: {wanted} ({}): {why}", p.pid);
                result = 1;
            }
        }
        if !found {
            complain!("killall: {wanted}: no such program");
            result = 1;
        }
    }
    result
}

/// Keys come at once and are not shown, until this is dropped.
struct RawKeys(Settings);

impl RawKeys {
    fn new() -> Self {
        let mut old = Settings([0; 128]);
        // SAFETY: there is more room than `struct termios` needs.
        unsafe { tcgetattr(0, &mut old) };
        let mut new = Settings(old.0);
        // SAFETY: as above.
        unsafe {
            cfmakeraw(&mut new);
            tcsetattr(0, 0, &new);
        }
        Self(old)
    }
}

impl Drop for RawKeys {
    fn drop(&mut self) {
        // SAFETY: the settings come from `tcgetattr`.
        unsafe { tcsetattr(0, 0, &self.0) };
    }
}

/// Waits for a key, at most `ms` milliseconds.
fn key(ms: c_int) -> Option<u8> {
    let mut wait = Pollfd {
        fd: 0,
        events: POLLIN,
        revents: 0,
    };
    let mut byte = 0u8;
    // SAFETY: one entry, and one byte of room.
    let got = unsafe { poll(&mut wait, 1, ms) > 0 && read(0, (&raw mut byte).cast(), 1) == 1 };
    got.then_some(byte)
}

/// Programs that use the processor most, every two seconds. With `-b` or without a terminal once.
fn top(args: &[&str]) -> Done {
    // SAFETY: only numbers.
    let once = args.contains(&"-b") || unsafe { isatty(0) == 0 || isatty(1) == 0 };
    let raw = (!once).then(RawKeys::new);
    if !once {
        let _ = write!(Out::new(1), "\x1b[?1049h\x1b[?25l");
    }
    let mut before = Programs::now()?;
    let mut busy_before = cpu_times()?;
    let mut since = uptime_ms();
    // A short first look.
    let mut pressed = key_or_sleep(once, 500);
    let result = loop {
        if matches!(pressed, Some(b'q' | b'Q' | 3)) {
            break Ok(());
        }
        let (now, busy, time) = match (Programs::now(), cpu_times()) {
            (Ok(now), Ok(busy)) => (now, busy, uptime_ms()),
            (Err(code), _) | (_, Err(code)) => break Err(code),
        };
        // Ticks are hundredths of a second.
        let ticks = ((time - since) / 10).max(1);
        show_top(once, &before, &now, busy_before.0, busy, ticks);
        if once {
            break Ok(());
        }
        (before, busy_before, since) = (now, busy, time);
        pressed = key(2000);
    };
    if !once {
        let _ = write!(Out::new(1), "\x1b[?25h\x1b[?1049l");
    }
    drop(raw);
    result
}

fn key_or_sleep(once: bool, ms: usize) -> Option<u8> {
    if once {
        libdelta::sleep_ms(ms);
        return None;
    }
    key(ms as c_int)
}

fn show_top(
    once: bool,
    before: &Programs,
    now: &Programs,
    busy_before: [u64; 8],
    (busy, cores): ([u64; 8], usize),
    ticks: u64,
) {
    let cores = cores.clamp(1, 8);
    let used: u64 = (0..cores)
        .map(|i| busy[i].saturating_sub(busy_before[i]))
        .sum();
    let percent = |part: u64, all: u64| (part * 1000 / all.max(1)).min(1000);
    // What each program used since the last time, the most first.
    let mut order = [(0u64, 0usize); MOST];
    for (i, p) in now.all().iter().enumerate() {
        let old = before.all().iter().find(|o| o.pid == p.pid);
        order[i] = (p.ticks.saturating_sub(old.map_or(0, |o| o.ticks)), i);
    }
    let order = &mut order[..now.count];
    order.sort_unstable_by_key(|&(ticks, i)| (core::cmp::Reverse(ticks), now.list[i].pid));

    let mut size = Winsize::default();
    // SAFETY: `size` has the layout of `struct winsize`.
    unsafe { ioctl(1, TIOCGWINSZ, &raw mut size) };
    let rows = match size.rows {
        _ if once => usize::MAX,
        0 => 24,
        rows => usize::from(rows),
    };
    let mut out = Out::new(1);
    let (end, bold, plain) = match once {
        true => ("", "", ""),
        false => ("\x1b[K", "\x1b[7m", "\x1b[m"),
    };
    if !once {
        let _ = write!(out, "\x1b[H");
    }
    let _ = write_uptime(&mut out);
    let all = percent(used, ticks * cores as u64);
    let caps = sys_caps().ok();
    let (total, free) = caps.map_or((0, 0), |c| (c.ram_total_bytes, c.ram_free_bytes));
    let _ = writeln!(
        out,
        "Processor {:>3}.{}%   Memory {} of {}{end}",
        all / 10,
        all % 10,
        Size(total.saturating_sub(free)),
        Size(total)
    );
    let _ = writeln!(
        out,
        "{bold}  PID   CPU%    MEMORY       TIME  COMMAND {plain}{end}"
    );
    for &(part, i) in order.iter().take(rows.saturating_sub(4)) {
        let p = &now.list[i];
        // Of one processor.
        let share = part * 1000 / ticks;
        let _ = writeln!(
            out,
            "{:>5} {:>4}.{} {} {}  {}{end}",
            p.pid,
            share / 10,
            share % 10,
            Size(u64::from(p.memory_kib) * 1024),
            Time(p.ticks),
            name(p)
        );
    }
    if !once {
        let _ = write!(out, "\x1b[Jq quits");
    }
}
