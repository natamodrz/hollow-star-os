//! Network commands for the terminal, in one program: `ping`, `host`, `nslookup`, `ifconfig`,
//! `nc -z`, `wget`, `ftp` and `netcfg`. The name it was started with chooses the command, like BusyBox:
//! `/system/bin/nettools.applets` lists them, and Bash runs `nettools <command> ...` for them.
//! `libdelta-posix` starts `main`, so the terminal gets the output and Ctrl+C ends the program.

#![no_std]
#![no_main]

extern crate libdelta_posix;

mod ntp;

use core::ffi::{CStr, c_char, c_int, c_void};
use core::fmt::{self, Write};

use libdelta::delta_abi::{
    IpcMessage, MSG_NET_RELOAD, NET_ATHEROS, NET_ATHEROS_FAST, NET_AUTO, NET_CONFIG, NET_E100,
    NET_E1000, NET_IGB, NET_MANUAL, NET_NONBLOCK, NET_OFF, NET_RTL8139, NET_RTL8169, NET_USB,
    NetStatus, SVC_NET, errno,
};
use libdelta::fs::NewFile;
use libdelta::net::{self, Ip, Socket};
use libdelta::{fs, port_call, service_lookup, sleep, uptime_ms};
use netstack::config::{Config, parse_ip};

unsafe extern "C" {
    fn write(fd: c_int, data: *const c_void, count: usize) -> isize;
    fn getcwd(out: *mut c_char, size: usize) -> *mut c_char;
    fn open(path: *const c_char, flags: c_int, ...) -> c_int;
    fn read(fd: c_int, data: *mut c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
}

/// Standard output or the error output.
struct Out(c_int);

impl Write for Out {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let mut rest = text.as_bytes();
        while !rest.is_empty() {
            // SAFETY: the pointer and length come from a live slice.
            let done = unsafe { write(self.0, rest.as_ptr().cast(), rest.len()) };
            if done <= 0 {
                return Err(fmt::Error);
            }
            rest = &rest[done as usize..];
        }
        Ok(())
    }
}

macro_rules! say {
    ($($arg:tt)*) => { { let _ = writeln!(Out(1), $($arg)*); } };
}

macro_rules! complain {
    ($($arg:tt)*) => { { let _ = writeln!(Out(2), $($arg)*); } };
}

/// An address as four numbers.
struct Shown(Ip);

impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let [a, b, c, d] = self.0;
        write!(f, "{a}.{b}.{c}.{d}")
    }
}

/// An error number in words.
struct Reason(isize);

fn reason(code: isize) -> Reason {
    Reason(code)
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self.0 {
            errno::ETIMEDOUT | errno::EAGAIN => "no answer in time",
            errno::ECONNREFUSED => "connection refused",
            errno::ECONNRESET => "the server has ended the connection",
            errno::ENOENT => "not found",
            errno::EACCES | errno::EPERM => "permission denied",
            errno::ENETUNREACH | errno::EHOSTUNREACH => "network unreachable",
            errno::EINVAL => "invalid argument",
            errno::ENOMEM => "not enough memory",
            errno::EIO => "reading or writing failed",
            errno::ENOSYS => "no network card",
            -20 => "a part of the path is not a folder",
            -21 => "there is a folder with this name",
            -27 => "the file is too large",
            -28 => "not enough space on the disk",
            -30 => "nothing can be written there",
            code => return write!(f, "error {}", -code),
        })
    }
}

const MAX_ARGS: usize = 16;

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
    let mut command = args.first().map_or("nettools", |first| name(first));
    // `nettools ping ...` works too.
    if command == "nettools" && args.len() > 1 {
        command = args[1];
        args = &args[1..];
    }
    let args = &args[1.min(args.len())..];
    match command {
        "ping" => ping(args),
        "host" | "nslookup" => host(args),
        "ifconfig" => ifconfig(),
        "nc" => nc(args),
        "wget" => wget(args),
        "ftp" => ftp(args),
        "ntp" => ntp_cmd(args),
        "netcfg" => netcfg(args),
        _ => {
            say!("Network commands: ping, host, nslookup, ifconfig, nc, wget, ftp, ntp, netcfg");
            2
        }
    }
}

/// Address of a name or of four numbers.
fn find(name: &str) -> Result<Ip, c_int> {
    if let Some(ip) = parse_ip(name) {
        return Ok(ip);
    }
    net::resolve(name).map_err(|code| {
        complain!("{name}: {}", reason(code));
        1
    })
}

fn ping(args: &[&str]) -> c_int {
    let mut count = 4u32;
    let mut target = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match *arg {
            "-c" => match rest.next().and_then(|n| n.parse().ok()) {
                Some(n) => count = n,
                None => return usage("ping [-c count] host"),
            },
            arg if !arg.starts_with('-') => target = Some(arg),
            _ => return usage("ping [-c count] host"),
        }
    }
    let Some(target) = target else {
        return usage("ping [-c count] host");
    };
    let address = match find(target) {
        Ok(address) => address,
        Err(code) => return code,
    };
    let socket = match Socket::icmp() {
        Ok(socket) => socket,
        Err(code) => {
            complain!("ping: {}", reason(code));
            return 1;
        }
    };
    say!("PING {target} ({})", Shown(address));
    let (mut answered, mut least, mut most, mut sum) = (0u32, u64::MAX, 0u64, 0u64);
    for sequence in 0..count {
        let start = uptime_ms();
        match net::ping(&socket, address, sequence as u16 + 1, 2000) {
            Ok(ms) => {
                answered += 1;
                (least, most, sum) = (least.min(ms), most.max(ms), sum + ms);
                say!(
                    "Reply from {}: seq={} time={ms} ms",
                    Shown(address),
                    sequence + 1
                );
            }
            Err(code) => say!("seq={}: {}", sequence + 1, reason(code)),
        }
        // One a second.
        if sequence + 1 < count {
            let spent = uptime_ms() - start;
            sleep(1000u64.saturating_sub(spent) as usize);
        }
    }
    let lost = (count - answered) * 100 / count.max(1);
    say!("--- {target} ---");
    say!("{count} sent, {answered} received, {lost}% lost");
    if answered > 0 {
        say!(
            "time min/avg/max = {least}/{}/{most} ms",
            sum / u64::from(answered)
        );
    }
    if answered > 0 { 0 } else { 1 }
}

fn host(args: &[&str]) -> c_int {
    let [name] = args else {
        return usage("host name");
    };
    match find(name) {
        Ok(address) => {
            say!("{name} has address {}", Shown(address));
            0
        }
        Err(code) => code,
    }
}

fn card_name(card: u8) -> &'static str {
    match u32::from(card) {
        NET_E1000 => "Intel PRO/1000",
        NET_IGB => "Intel I210 / 82575",
        NET_E100 => "Intel PRO/100",
        NET_RTL8139 => "Realtek RTL8139",
        NET_RTL8169 => "Realtek RTL8101E / 8168",
        NET_ATHEROS => "Atheros AR8131",
        NET_ATHEROS_FAST => "Atheros AR8132",
        NET_USB => "USB Tethering / Ethernet",
        _ => "Ethernet",
    }
}

fn ifconfig() -> c_int {
    let status: NetStatus = match net::status() {
        Ok(status) => status,
        Err(code) => {
            complain!("ifconfig: {}", reason(code));
            return 1;
        }
    };
    let [a, b, c, d, e, f] = status.mac;
    let mode = match status.mode {
        NET_MANUAL => "fixed address",
        NET_OFF => "switched off",
        _ => "automatic (DHCP)",
    };
    let link = if status.link != 0 {
        "connected"
    } else {
        "no cable"
    };
    say!("eth0      {}", card_name(status.card));
    say!("          ether {a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}  {link}");
    say!(
        "          inet {}  netmask {}",
        Shown(status.address),
        Shown(status.mask)
    );
    say!(
        "          gateway {}  dns {}",
        Shown(status.gateway),
        Shown(status.dns)
    );
    say!("          mode {mode}");
    say!(
        "          frames received {}  sent {}",
        status.received,
        status.sent
    );
    0
}

/// `nc -z [-w seconds] host port`: whether a port answers.
fn nc(args: &[&str]) -> c_int {
    const USAGE: &str = "nc -z [-w seconds] host port";
    let (mut check, mut wait, mut words) = (false, 4u64, [""; 2]);
    let mut found = 0;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match *arg {
            "-z" => check = true,
            "-zv" | "-vz" => check = true,
            "-v" => {}
            "-w" => match rest.next().and_then(|n| n.parse().ok()) {
                Some(seconds) => wait = seconds,
                None => return usage(USAGE),
            },
            word if found < 2 && !word.starts_with('-') => {
                words[found] = word;
                found += 1;
            }
            _ => return usage(USAGE),
        }
    }
    if !check || found < 2 {
        complain!("nc: only checking ports is supported");
        return usage(USAGE);
    }
    let Some(port) = words[1].parse::<u16>().ok().filter(|p| *p > 0) else {
        return usage(USAGE);
    };
    let address = match find(words[0]) {
        Ok(address) => address,
        Err(code) => return code,
    };
    let start = uptime_ms();
    let result = Socket::tcp().and_then(|socket| {
        match net::connect_raw(socket.raw(), address, port, NET_NONBLOCK) {
            Ok(()) | Err(errno::EINPROGRESS) => {}
            Err(code) => return Err(code),
        }
        let mut ready = [0];
        if net::poll(&[(socket.raw(), WRITABLE)], &mut ready, Some(wait * 1000))? == 0 {
            return Err(errno::ETIMEDOUT);
        }
        match net::name(socket.raw(), true)?.result {
            0 => Ok(()),
            code => Err(-code as isize),
        }
    });
    let ms = uptime_ms() - start;
    match result {
        Ok(()) => {
            say!("Connection to {} port {port} succeeded ({ms} ms)", words[0]);
            0
        }
        Err(code) => {
            say!(
                "Connection to {} port {port} failed: {}",
                words[0],
                reason(code)
            );
            1
        }
    }
}

/// `poll` event: the socket can be written, so a connection is made or has failed.
const WRITABLE: u16 = 0x004;

/// Room for a whole path.
type Path = [u8; 256];

/// `name` as a whole path, from the current folder.
fn whole(name: &str, out: &mut Path) -> Option<usize> {
    if name.starts_with('/') {
        out.get_mut(..name.len())?.copy_from_slice(name.as_bytes());
        return Some(name.len());
    }
    let mut folder = [0 as c_char; 200];
    // SAFETY: the buffer is writable and its size is given.
    let found = unsafe { getcwd(folder.as_mut_ptr(), folder.len()) };
    if found.is_null() {
        return None;
    }
    // SAFETY: `getcwd` wrote a string that ends with zero.
    let folder = unsafe { CStr::from_ptr(folder.as_ptr()) }.to_str().ok()?;
    let folder = folder.trim_end_matches('/');
    let len = folder.len() + 1 + name.len();
    let place = out.get_mut(..len)?;
    place[..folder.len()].copy_from_slice(folder.as_bytes());
    place[folder.len()] = b'/';
    place[folder.len() + 1..].copy_from_slice(name.as_bytes());
    Some(len)
}

fn wget(args: &[&str]) -> c_int {
    const USAGE: &str = "wget [-O file] [--no-check-certificate] [--ca-certificate roots.der] \
                         http://host/path | https://host/path";
    let (mut url, mut file) = (None, None);
    let mut options = https::Options {
        check: true,
        roots: https::ROOTS,
    };
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match *arg {
            "-O" => file = rest.next().copied(),
            "--no-check-certificate" => options.check = false,
            "--ca-certificate" => match rest.next() {
                Some(roots) => options.roots = roots,
                None => return usage(USAGE),
            },
            arg if !arg.starts_with('-') => url = Some(arg),
            _ => return usage(USAGE),
        }
    }
    let Some(url) = url else {
        return usage(USAGE);
    };
    let url_path = url.strip_prefix("http://").map_or(url, |rest| rest);
    let url_path = url_path
        .strip_prefix("https://")
        .map_or(url_path, |rest| rest);
    let last = url_path.split_once('/').map_or("", |(_, path)| path);
    let last = last
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .rsplit('/')
        .next()
        .unwrap_or("");
    let file = file.unwrap_or(if last.is_empty() { "index.html" } else { last });
    let mut path = [0; 256];
    let Some(len) = whole(file, &mut path) else {
        complain!("wget: the file name is too long");
        return 1;
    };
    let path = core::str::from_utf8(&path[..len]).unwrap_or("");
    say!("Downloading {url}");
    let start = uptime_ms();
    let result = match url.starts_with("https://") {
        true => https_download(url, path, options),
        false => http_download(url, path),
    };
    match result {
        Ok(size) => {
            let ms = (uptime_ms() - start).max(1);
            let speed = size as u64 * 1000 / ms / 1024;
            say!("Saved {file}: {size} bytes in {ms} ms ({speed} KiB/s)");
            0
        }
        Err(TOLD) => 1,
        Err(code) => {
            complain!("wget: {}", reason(code));
            1
        }
    }
}

mod https;

/// Instead of an error number: the user knows the reason already.
const TOLD: isize = 0;

/// Writes a download into a file, which may be larger than the memory. Ctrl+C leaves nothing of it.
struct FileSink<'a> {
    path: &'a str,
    /// `None` before the start, and for `/dev/null`.
    file: Option<NewFile>,
}

impl<'a> FileSink<'a> {
    fn new(path: &'a str) -> Self {
        Self { path, file: None }
    }

    /// Puts the file at its place.
    fn finish(self) -> Result<(), isize> {
        let result = self.file.map_or(Ok(0), NewFile::finish);
        unfinished::set(None);
        result.map(drop)
    }
}

impl https::Sink for FileSink<'_> {
    fn begin(&mut self, length: Option<usize>) -> Result<(), isize> {
        if self.path != "/dev/null" {
            unfinished::remove_at_end();
            let file = NewFile::new(self.path, length.map(|length| length as u64))?;
            unfinished::set(file.unfinished());
            self.file = Some(file);
        }
        Ok(())
    }

    fn save(&mut self, data: &[u8]) -> Result<(), isize> {
        let Some(file) = &mut self.file else {
            return Ok(());
        };
        let had_none = file.unfinished().is_none();
        file.write(data)?;
        if had_none {
            unfinished::set(file.unfinished());
        }
        Ok(())
    }
}

/// The file of a download that is not complete, for signals that end the program.
mod unfinished {
    use core::ffi::c_int;
    use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

    static PATH: [AtomicU8; 256] = [const { AtomicU8::new(0) }; 256];
    static LEN: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "C" {
        fn signal(number: c_int, handler: usize) -> usize;
        fn _exit(code: c_int) -> !;
    }

    pub fn set(path: Option<&str>) {
        LEN.store(0, Ordering::SeqCst);
        let path = path.unwrap_or("").as_bytes();
        for (place, byte) in PATH.iter().zip(path) {
            place.store(*byte, Ordering::Relaxed);
        }
        LEN.store(path.len(), Ordering::SeqCst);
    }

    /// Hangup, Ctrl+C and `kill`.
    pub fn remove_at_end() {
        for number in [1, 2, 15] {
            // SAFETY: `stop` is a function for signals: it only uses atomics and calls the system.
            unsafe { signal(number, stop as extern "C" fn(c_int) as usize) };
        }
    }

    extern "C" fn stop(number: c_int) {
        let mut path = [0; 256];
        let len = LEN.load(Ordering::SeqCst).min(path.len());
        for (byte, place) in path[..len].iter_mut().zip(&PATH) {
            *byte = place.load(Ordering::Relaxed);
        }
        if len > 0
            && let Ok(path) = core::str::from_utf8(&path[..len])
        {
            let _ = libdelta::fs::remove(path);
        }
        // SAFETY: ends the program at once.
        unsafe { _exit(128 + number) }
    }
}

/// `wget http://...` into the file `path`. Returns the size.
fn http_download(url: &str, path: &str) -> Result<usize, isize> {
    let mut sink = FileSink::new(path);
    let mut begun = false;
    let size = net::http_get(url, |length, part| {
        if !core::mem::replace(&mut begun, true) {
            https::Sink::begin(&mut sink, length)?;
        }
        https::Sink::save(&mut sink, part)
    })?;
    sink.finish()?;
    Ok(size)
}

/// `wget https://...` into the file `path`. Returns the size.
fn https_download(url: &str, path: &str, options: https::Options) -> Result<usize, isize> {
    if !options.check {
        complain!(
            "wget: the certificate is not checked: a machine in the middle would not be noticed"
        );
    } else if !https::clock_known() {
        complain!("wget: the clock is not set, so dates of certificates are not checked");
    }
    let mut sink = FileSink::new(path);
    let mut moved = |to: &str, plain: bool| match plain {
        true => complain!("wget: moved to an address without encryption: {to}"),
        false => say!("Moved to {to}"),
    };
    let result = https::fetch(url, options, &mut sink, &mut moved);
    let size = result.map_err(|failure| {
        let text = match failure {
            https::Failure::Code(code) => return code,
            https::Failure::Status(code) => {
                complain!("wget: the server answered {code}");
                return TOLD;
            }
            https::Failure::NoRoots => "no root certificates (use --ca-certificate)",
            https::Failure::TooManyRedirects => "too many redirects",
            https::Failure::Secure(error) => secure_failure(error),
        };
        complain!("wget: {text}");
        TOLD
    })?;
    sink.finish()?;
    Ok(size)
}

/// What went wrong with a secure connection, in words.
pub fn secure_failure(error: libcrypto::tls::Error) -> &'static str {
    use libcrypto::tls::Error;
    use libcrypto::x509::Problem;
    match error {
        Error::Wire => "the connection failed",
        Error::Closed => "the server has closed the connection",
        Error::Alert(40) => "the server and this system have no cipher in common",
        Error::Alert(_) => "the server has refused the secure connection",
        Error::Protocol => "the server sent something wrong or changed on the way",
        Error::Unsupported => "the server needs a cipher or key that is not written yet",
        Error::Certificate(problem) => match problem {
            Problem::Unreadable => "the certificate of the server cannot be read or checked",
            Problem::WrongName => "the certificate of the server is for another name",
            Problem::Expired => "the certificate of the server is too old or not valid yet",
            Problem::UnknownIssuer => {
                "the certificate of the server comes from no trusted authority"
            }
            Problem::BadSignature => "the server has not proved that the certificate is its own",
            Problem::NoRoots => "no root certificates (use --ca-certificate)",
        },
    }
}

/// Answers of an FTP server, line by line.
struct Control {
    socket: Socket,
    buffer: [u8; 1024],
    filled: usize,
}

/// How long the server may take to answer.
const FTP_WAIT_MS: u64 = 15_000;

impl Control {
    /// The next line, without its end.
    fn line(&mut self) -> Result<([u8; 512], usize), isize> {
        loop {
            if let Some(end) = self.buffer[..self.filled].iter().position(|b| *b == b'\n') {
                let mut line = [0; 512];
                let len = end.min(line.len());
                line[..len].copy_from_slice(&self.buffer[..len]);
                let len = if len > 0 && line[len - 1] == b'\r' {
                    len - 1
                } else {
                    len
                };
                self.buffer.copy_within(end + 1..self.filled, 0);
                self.filled -= end + 1;
                return Ok((line, len));
            }
            if self.filled == self.buffer.len() {
                self.filled = 0;
            }
            let got = self
                .socket
                .recv_timeout(&mut self.buffer[self.filled..], FTP_WAIT_MS)?;
            if got == 0 {
                return Err(errno::ECONNRESET);
            }
            self.filled += got;
        }
    }

    /// The code of the next answer, and its last line. Answers of many lines end with the line
    /// that starts with the code and a space.
    fn answer(&mut self) -> Result<(u16, [u8; 512], usize), isize> {
        let (first, len) = self.line()?;
        let code = core::str::from_utf8(&first[..len.min(3)])
            .ok()
            .and_then(|c| c.parse().ok())
            .ok_or(errno::EIO)?;
        let (mut last, mut last_len) = (first, len);
        if len > 3 && first[3] == b'-' {
            loop {
                (last, last_len) = self.line()?;
                if last_len > 3 && last[..3] == first[..3] && last[3] == b' ' {
                    break;
                }
            }
        }
        Ok((code, last, last_len))
    }

    /// Sends a command and checks that the answer starts with one of `good` (1 to 5).
    fn command(&mut self, text: &str, good: &[u16]) -> Result<(u16, [u8; 512], usize), isize> {
        let mut line = [0u8; 300];
        let len = text.len().min(line.len() - 2);
        line[..len].copy_from_slice(&text.as_bytes()[..len]);
        line[len..len + 2].copy_from_slice(b"\r\n");
        self.socket.send_all(&line[..len + 2])?;
        let answer = self.answer()?;
        if !good.contains(&(answer.0 / 100)) {
            let shown = core::str::from_utf8(&answer.1[..answer.2]).unwrap_or("");
            let word = text.split(' ').next().unwrap_or("");
            complain!("ftp: {word}: {shown}");
            return Err(errno::EIO);
        }
        Ok(answer)
    }

    /// The length of a file, if the server knows it. `text` is the command.
    fn size(&mut self, text: &str) -> Result<Option<usize>, isize> {
        for part in [text, "\r\n"] {
            self.socket.send_all(part.as_bytes())?;
        }
        let (code, line, len) = self.answer()?;
        let size = core::str::from_utf8(&line[..len]).ok();
        let size = size.and_then(|text| text.split(' ').nth(1)?.trim().parse().ok());
        Ok(size.filter(|_| code == 213))
    }

    /// Asks for a passive connection for data and makes it.
    fn data(&mut self) -> Result<Socket, isize> {
        let (_, line, len) = self.command("PASV", &[2])?;
        let text = core::str::from_utf8(&line[..len]).unwrap_or("");
        let inside = text
            .split_once('(')
            .and_then(|(_, rest)| rest.split_once(')'));
        let mut numbers = [0u8; 6];
        let mut count = 0;
        for part in inside.map_or("", |(inside, _)| inside).split(',') {
            if let (Some(place), Ok(value)) = (numbers.get_mut(count), part.trim().parse()) {
                *place = value;
                count += 1;
            }
        }
        if count != 6 {
            return Err(errno::EIO);
        }
        let address = [numbers[0], numbers[1], numbers[2], numbers[3]];
        let port = u16::from(numbers[4]) << 8 | u16::from(numbers[5]);
        let socket = Socket::tcp()?;
        socket.connect(address, port)?;
        Ok(socket)
    }
}

/// `ftp://[user[:password]@]host[:port]/path`: the parts.
fn ftp_address(url: &str) -> Option<(&str, &str, &str, u16, &str)> {
    let rest = url.strip_prefix("ftp://")?;
    let (place, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (login, place) = match place.rsplit_once('@') {
        Some((login, place)) => (Some(login), place),
        None => (None, place),
    };
    let (user, password) = match login {
        Some(login) => login.split_once(':').unwrap_or((login, "")),
        None => ("anonymous", "hollow@"),
    };
    let (host, port) = match place.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (place, 21),
    };
    (!host.is_empty()).then_some((user, password, host, port, path))
}

/// A path that ends with zero, for the C functions.
fn c_path(path: &str, out: &mut [u8; 257]) -> Option<*const c_char> {
    let len = path.len();
    out.get_mut(..len)?.copy_from_slice(path.as_bytes());
    *out.get_mut(len)? = 0;
    Some(out.as_ptr().cast())
}

/// `ftp ls|get|put`: lists a folder, downloads or uploads a file with FTP, which sends
/// passwords and files without encryption.
fn ftp(args: &[&str]) -> c_int {
    const USAGE: &str = "ftp ls ftp://[user[:password]@]host[:port]/folder
       ftp get ftp://host/path [file]
       ftp put file ftp://host/path";
    let (what, first, second) = (
        args.first().copied(),
        args.get(1).copied(),
        args.get(2).copied(),
    );
    let (url, file) = match (what, first, second) {
        (Some("ls"), Some(url), None) => (url, None),
        (Some("get"), Some(url), file) => (url, file.or(url.rsplit('/').next())),
        (Some("put"), Some(file), Some(url)) => (url, Some(file)),
        _ => return usage(USAGE),
    };
    let Some((user, password, host, port, path)) = ftp_address(url) else {
        return usage(USAGE);
    };
    let mut whole_path = [0; 256];
    let local = match file.filter(|file| !file.is_empty()) {
        Some(file) => match whole(file, &mut whole_path) {
            Some(len) => core::str::from_utf8(&whole_path[..len]).unwrap_or(""),
            None => {
                complain!("ftp: the file name is too long");
                return 1;
            }
        },
        None if what == Some("ls") => "",
        None => return usage(USAGE),
    };
    let address = match find(host) {
        Ok(address) => address,
        Err(code) => return code,
    };
    let start = uptime_ms();
    let result = (|| -> Result<usize, isize> {
        let socket = Socket::tcp()?;
        socket.connect(address, port)?;
        let mut control = Control {
            socket,
            buffer: [0; 1024],
            filled: 0,
        };
        let (code, ..) = control.answer()?;
        if code / 100 != 2 {
            return Err(errno::ECONNREFUSED);
        }
        let mut line = [0u8; 300];
        let (code, ..) = control.command(joined(&mut line, "USER", user), &[2, 3])?;
        if code == 331 {
            control.command(joined(&mut line, "PASS", password), &[2])?;
        }
        control.command("TYPE I", &[2])?;
        let data = control.data()?;
        let mut total = 0;
        let mut buffer = [0u8; 4096];
        match what {
            Some("ls") => {
                control.command(joined(&mut line, "LIST", path), &[1])?;
                loop {
                    let got = data.recv_timeout(&mut buffer, FTP_WAIT_MS)?;
                    if got == 0 {
                        break;
                    }
                    let _ = Out(1).write_str(core::str::from_utf8(&buffer[..got]).unwrap_or(""));
                    total += got;
                }
            }
            Some("get") => {
                let size = control.size(joined(&mut line, "SIZE", path))?;
                control.command(joined(&mut line, "RETR", path), &[1])?;
                let mut sink = FileSink::new(local);
                https::Sink::begin(&mut sink, size)?;
                loop {
                    let got = data.recv_timeout(&mut buffer, FTP_WAIT_MS)?;
                    if got == 0 {
                        break;
                    }
                    https::Sink::save(&mut sink, &buffer[..got])?;
                    total += got;
                }
                sink.finish()?;
            }
            _ => {
                let mut name = [0; 257];
                let name = c_path(local, &mut name).ok_or(errno::EINVAL)?;
                // SAFETY: the path ends with zero; 0 is read only.
                let fd = unsafe { open(name, 0) };
                if fd < 0 {
                    return Err(errno::ENOENT);
                }
                let sent = control
                    .command(joined(&mut line, "STOR", path), &[1])
                    .and_then(|_| {
                        loop {
                            // SAFETY: the buffer is writable and its size is given.
                            let got = unsafe { read(fd, buffer.as_mut_ptr().cast(), buffer.len()) };
                            if got < 0 {
                                break Err(errno::EIO);
                            }
                            if got == 0 {
                                break Ok(());
                            }
                            data.send_all(&buffer[..got as usize])?;
                            total += got as usize;
                        }
                    });
                // SAFETY: the file was opened above.
                unsafe { close(fd) };
                sent?;
            }
        }
        drop(data);
        control.answer()?;
        let _ = control.command("QUIT", &[2]);
        Ok(total)
    })();
    match result {
        Ok(bytes) => {
            let ms = (uptime_ms() - start).max(1);
            if what != Some("ls") {
                say!(
                    "{bytes} bytes in {ms} ms ({} KiB/s)",
                    bytes as u64 * 1000 / ms / 1024
                );
            }
            0
        }
        Err(code) => {
            complain!("ftp: {}", reason(code));
            1
        }
    }
}

/// `command value` in `line`.
fn joined<'a>(line: &'a mut [u8; 300], command: &str, value: &str) -> &'a str {
    let mut out = Writer {
        out: &mut line[..],
        len: 0,
    };
    let _ = write!(out, "{command} {value}");
    let len = out.len;
    core::str::from_utf8(&line[..len]).unwrap_or("")
}

/// Writes text into a buffer and cuts it off at its end.
struct Writer<'a> {
    out: &'a mut [u8],
    len: usize,
}

impl Write for Writer<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let room = self.out.len() - self.len;
        let take = text.len().min(room);
        self.out[self.len..self.len + take].copy_from_slice(&text.as_bytes()[..take]);
        self.len += take;
        Ok(())
    }
}

/// `netcfg`: shows or changes how the computer gets its address. Only administrators change it.
fn netcfg(args: &[&str]) -> c_int {
    const USAGE: &str = "netcfg [auto | off | on | fixed address mask [gateway [dns]]]";
    let old = fs::read(NET_CONFIG).ok();
    let old = old
        .as_deref()
        .and_then(|text| core::str::from_utf8(text).ok());
    let mut config = Config::parse(old.unwrap_or(""));
    let Some(&what) = args.first() else {
        let mode = match config.mode {
            NET_MANUAL => "fixed",
            NET_OFF => "off",
            _ => "auto",
        };
        say!("mode {mode}");
        if config.mode == NET_MANUAL {
            say!(
                "address {}  mask {}",
                Shown(config.address),
                Shown(config.mask)
            );
            say!(
                "gateway {}  dns {}",
                Shown(config.gateway),
                Shown(config.dns)
            );
        }
        return 0;
    };
    let admin = libdelta::process_user(0) == Ok(0) || fs::session().is_none_or(|s| s.admin);
    if !admin {
        complain!("netcfg: only an administrator can change the network settings");
        return 1;
    }
    match (what, &args[1..]) {
        ("auto" | "on", []) => config.mode = NET_AUTO,
        ("off", []) => config.mode = NET_OFF,
        ("fixed", [address, mask, more @ ..]) if more.len() <= 2 => {
            let ips = [
                Some(*address),
                Some(*mask),
                more.first().copied(),
                more.get(1).copied(),
            ];
            let mut parsed = [[0u8; 4]; 4];
            for (place, text) in parsed.iter_mut().zip(ips) {
                match text.map(parse_ip) {
                    None => {}
                    Some(Some(ip)) => *place = ip,
                    Some(None) => {
                        complain!("netcfg: addresses are four numbers from 0 to 255");
                        return 1;
                    }
                }
            }
            let [address, mask, gateway, dns] = parsed;
            config = Config {
                mode: NET_MANUAL,
                address,
                mask,
                gateway,
                dns,
            };
            if !config.usable() {
                complain!("netcfg: this address does not fit this mask");
                return 1;
            }
        }
        _ => return usage(USAGE),
    }
    let mut text = [0; 128];
    let len = config.write(&mut text);
    let _ = fs::make_dir("/system/config");
    match fs::write(NET_CONFIG, &text[..len]).and_then(|()| reload()) {
        Ok(()) => {
            say!("Saved.");
            0
        }
        Err(code) => {
            complain!("netcfg: {}", reason(code));
            1
        }
    }
}

/// Tells the network driver to read the settings again.
fn reload() -> libdelta::Result<()> {
    let server = service_lookup(SVC_NET)?;
    for _ in 0..10 {
        if port_call(server, &IpcMessage::new(MSG_NET_RELOAD))?.flags == 0 {
            return Ok(());
        }
        // The file server was busy.
        sleep(100);
    }
    Err(errno::EAGAIN)
}

fn usage(text: &str) -> c_int {
    complain!("usage: {text}");
    2
}

fn ntp_cmd(args: &[&str]) -> c_int {
    let mut quiet = false;
    let mut server = "";
    for &arg in args {
        match arg {
            "-q" | "--quiet" => quiet = true,
            a if a.starts_with('-') => return usage("ntp [-q] [server]"),
            a if server.is_empty() => server = a,
            _ => return usage("ntp [-q] [server]"),
        }
    }
    let name = if server.is_empty() {
        netstack::ntp::DEFAULT_SERVER
    } else {
        server
    };
    match ntp::sync(name) {
        Ok(res) => {
            if !quiet {
                let c = res.clock;
                say!(
                    "NTP {name} ({}): {:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC (stratum {})",
                    Shown(res.address),
                    c.year,
                    c.month,
                    c.day,
                    c.hour,
                    c.minute,
                    c.second,
                    res.stratum
                );
            }
            0
        }
        Err(code) => {
            if !quiet {
                complain!("ntp: {name}: {}", reason(code));
            }
            1
        }
    }
}
