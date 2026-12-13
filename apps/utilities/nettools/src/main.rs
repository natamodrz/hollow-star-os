//! Network commands for the terminal, in one program: `ping`, `host`, `nslookup`, `ifconfig`,
//! `nc -z`, `wget` and `netcfg`. The name it was started with chooses the command, like BusyBox:
//! `/system/bin/nettools.applets` lists them, and Bash runs `nettools <command> ...` for them.
//! `libdelta-posix` starts `main`, so the terminal gets the output and Ctrl+C ends the program.

#![no_std]
#![no_main]

extern crate libdelta_posix;

use core::ffi::{CStr, c_char, c_int, c_void};
use core::fmt::{self, Write};

use libdelta::delta_abi::{
    IpcMessage, MSG_NET_RELOAD, NET_ATHEROS, NET_ATHEROS_FAST, NET_AUTO, NET_CONFIG, NET_E100,
    NET_E1000, NET_IGB, NET_MANUAL, NET_NONBLOCK, NET_OFF, NET_RTL8139, NET_RTL8169, NetStatus,
    SVC_NET, errno,
};
use libdelta::net::{self, Ip, Socket};
use libdelta::{fs, port_call, service_lookup, sleep, uptime_ms};
use netstack::config::{Config, parse_ip};

unsafe extern "C" {
    fn write(fd: c_int, data: *const c_void, count: usize) -> isize;
    fn getcwd(out: *mut c_char, size: usize) -> *mut c_char;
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

/// Text of an error number.
fn reason(code: isize) -> &'static str {
    match code {
        errno::ETIMEDOUT => "no answer in time",
        errno::ECONNREFUSED => "connection refused",
        errno::ENOENT => "not found",
        errno::EACCES | errno::EPERM => "permission denied",
        errno::ENETUNREACH | errno::EHOSTUNREACH => "network unreachable",
        errno::EINVAL => "invalid argument",
        errno::ENOMEM => "too large",
        errno::ENOSYS => "no network card",
        _ => "error",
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
        "netcfg" => netcfg(args),
        _ => {
            say!("Network commands: ping, host, nslookup, ifconfig, nc, wget, netcfg");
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
    const USAGE: &str = "wget [-O file] http://host/path";
    let (mut url, mut file) = (None, None);
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match *arg {
            "-O" => file = rest.next().copied(),
            arg if !arg.starts_with('-') => url = Some(arg),
            _ => return usage(USAGE),
        }
    }
    let Some(url) = url else {
        return usage(USAGE);
    };
    if url.starts_with("https://") {
        complain!("wget: only http:// addresses work, there is no TLS yet");
        return 1;
    }
    let url_path = url.strip_prefix("http://").map_or(url, |rest| rest);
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
    match net::download(url, path) {
        Ok(size) => {
            let ms = (uptime_ms() - start).max(1);
            let speed = size as u64 * 1000 / ms / 1024;
            say!("Saved {file}: {size} bytes in {ms} ms ({speed} KiB/s)");
            0
        }
        Err(code) => {
            complain!("wget: {}", reason(code));
            1
        }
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
