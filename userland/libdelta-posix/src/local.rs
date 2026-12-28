//! Sockets of `AF_UNIX` (`SOCK_STREAM`) over `svc.pipe`. A connection is a pair of pipes
//! ([`Fd::Pair`]), so everything that works with pipes works with it too. `sendmsg` passes
//! descriptors to another program (`SCM_RIGHTS`).
//!
//! `bind` makes an empty file with the name of the socket, which programs look for and remove as on
//! other systems; only `svc.pipe` knows who listens.

use core::ffi::{c_int, c_void};
use core::fmt::{self, Write};
use core::slice;

use libdelta::delta_abi::{
    DesktopPacket, MSG_DESKTOP_LAUNCH, PIPE_PASS_MAX, PIPE_POLL_MOST, SVC_DESKTOP, errno as code,
    pack_msg,
};
use libdelta::{fs, port_call, service_lookup, sleep, uptime_ms};

use crate::events;
use crate::files::{self, EBADF, Fd};
use crate::path;
use crate::pipe::{self, Wanted};
use crate::socket::{ENOTSOCK, POLLIN, POLLOUT, Pollfd};

pub const AF_UNIX: c_int = 1;
const SOL_SOCKET: c_int = 1;
const SCM_RIGHTS: c_int = 1;
const MSG_CTRUNC: c_int = 0x08;
const MSG_CMSG_CLOEXEC: c_int = 0x4000_0000;
/// Most descriptors in one message.
const PASS_MOST: usize = 28;
/// Sockets below these folders have no file, as nothing writes there on a disk.
const WITHOUT_FILE: [&str; 2] = ["/run/", "/tmp/.X11-unix/"];
/// The Wayland server of the account. The desktop starts it for the first program.
const WAYLAND: &[u8] = b"/run/user/wayland-0";
/// The same server listens here for programs of X11 (`DISPLAY=:0`).
const X11: &[u8] = b"/tmp/.X11-unix/X0";
/// How long it may take to start, and how often a program tries.
const START_MS: u64 = 5000;
const TRY_MS: usize = 50;
/// Longest path in `sockaddr_un`.
const SUN_PATH: usize = 108;

/// Whether `fd` is a socket of this kind.
pub fn is_local(fd: c_int) -> bool {
    matches!(
        files::get(fd),
        Some(Fd::Local { .. } | Fd::Pair { .. } | Fd::Listener { .. })
    )
}

/// The name in a `sockaddr_un`: a whole path, or bytes after a zero that have no file.
struct Name {
    bytes: [u8; path::MOST],
    len: usize,
}

impl Name {
    /// # Safety
    /// `address` points to `length` readable bytes, or is null.
    unsafe fn read(address: *const c_void, length: u32) -> Result<Self, isize> {
        let length = length as usize;
        if address.is_null() || !(3..=2 + SUN_PATH).contains(&length) {
            return Err(code::EINVAL);
        }
        // SAFETY: the caller passes `length` bytes.
        let bytes = unsafe { slice::from_raw_parts(address.cast::<u8>(), length) };
        if u16::from_ne_bytes([bytes[0], bytes[1]]) != AF_UNIX as u16 {
            return Err(code::EAFNOSUPPORT);
        }
        let text = &bytes[2..];
        let mut name = Self {
            bytes: [0; path::MOST],
            len: 0,
        };
        if text[0] == 0 {
            name.bytes[..text.len()].copy_from_slice(text);
            name.len = text.len();
            return Ok(name);
        }
        let end = text.iter().position(|b| *b == 0).unwrap_or(text.len());
        let text = core::str::from_utf8(&text[..end]).map_err(|_| code::EINVAL)?;
        let path = path::current().join(text).ok_or(code::EINVAL)?;
        let text = path.as_str().as_bytes();
        name.bytes[..text.len()].copy_from_slice(text);
        name.len = text.len();
        Ok(name)
    }

    fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    /// The path of its file, if it has one.
    fn path(&self) -> Option<&str> {
        let text = core::str::from_utf8(self.bytes()).ok()?;
        (text.starts_with('/') && !WITHOUT_FILE.iter().any(|f| text.starts_with(f))).then_some(text)
    }
}

/// # Safety
/// As [`Name::read`].
pub unsafe fn bind(fd: c_int, address: *const c_void, length: u32) -> Result<(), isize> {
    let Some(Fd::Local { nonblock }) = files::get(fd) else {
        return Err(code::EINVAL);
    };
    // SAFETY: the caller's promise.
    let name = unsafe { Name::read(address, length) }?;
    if let Some(path) = name.path() {
        if fs::stat(path).is_ok() {
            return Err(code::EADDRINUSE);
        }
        fs::write(path, &[])?;
    }
    // A socket whose file was removed keeps its connections and loses its name.
    let result = pipe::bind(name.bytes(), name.path().is_some());
    let id = result.inspect_err(|_| {
        if let Some(path) = name.path() {
            let _ = fs::remove(path);
        }
    })?;
    files::replace(fd, Fd::Listener { id, nonblock });
    Ok(())
}

pub fn listen(fd: c_int, backlog: c_int) -> Result<(), isize> {
    match files::get(fd) {
        Some(Fd::Listener { id, .. }) => pipe::listen(id, backlog.clamp(1, 8) as u8),
        _ => Err(code::EINVAL),
    }
}

/// # Safety
/// As [`Name::read`].
pub unsafe fn connect(fd: c_int, address: *const c_void, length: u32) -> Result<(), isize> {
    let nonblock = match files::get(fd) {
        Some(Fd::Local { nonblock }) => nonblock,
        Some(Fd::Pair { .. }) => return Err(code::EISCONN),
        _ => return Err(code::EINVAL),
    };
    // SAFETY: the caller's promise.
    let name = unsafe { Name::read(address, length) }?;
    if let Some(path) = name.path() {
        fs::stat(path)?;
    }
    let (read, write) = match pipe::connect(name.bytes(), nonblock) {
        Err(code::ECONNREFUSED) if name.bytes() == WAYLAND || name.bytes() == X11 => {
            start_wayland(name.bytes(), nonblock)?
        }
        result => result?,
    };
    files::replace(
        fd,
        Fd::Pair {
            read,
            write,
            nonblock,
        },
    );
    Ok(())
}

/// Asks the desktop for the Wayland server, and connects as soon as it listens.
fn start_wayland(name: &[u8], nonblock: bool) -> Result<(u32, u32), isize> {
    let end = uptime_ms() + START_MS;
    let request = DesktopPacket::with_text(b"Wayland");
    loop {
        // Again, as an old server may be about to end.
        let port = service_lookup(SVC_DESKTOP).map_err(|_| code::ECONNREFUSED)?;
        port_call(port, &pack_msg(MSG_DESKTOP_LAUNCH, &request))?;
        for _ in 0..10 {
            match pipe::connect(name, nonblock) {
                Err(code::ECONNREFUSED) => {}
                result => return result,
            }
            sleep(TRY_MS);
        }
        if uptime_ms() >= end {
            return Err(code::ECONNREFUSED);
        }
    }
}

/// The other end of a connection to the listening socket `fd`.
pub fn accept(fd: c_int, nonblock: bool, private: bool) -> Result<c_int, isize> {
    let Some(Fd::Listener { id, nonblock: now }) = files::get(fd) else {
        return Err(code::EINVAL);
    };
    events::touched(fd, POLLIN);
    let (read, write) = pipe::accept(id, now)?;
    let what = Fd::Pair {
        read,
        write,
        nonblock,
    };
    match files::add(what) {
        Ok(new) => {
            files::set_private(new, private);
            Ok(new as c_int)
        }
        Err(error) => {
            files::let_go(what);
            Err(error)
        }
    }
}

/// `how`: 0 ends reading, 1 writing, 2 both.
pub fn shutdown(fd: c_int, how: c_int) -> Result<(), isize> {
    let Some(Fd::Pair { read, write, .. }) = files::get(fd) else {
        return Err(code::ENOTCONN);
    };
    if how != 1 {
        pipe::end(read)?;
    }
    if how != 0 {
        pipe::end(write)?;
    }
    Ok(())
}

/// Whether a connected socket keeps every message apart (`SOCK_SEQPACKET`).
pub fn keeps_messages(fd: c_int) -> bool {
    matches!(files::get(fd), Some(Fd::Pair { read, .. }) if pipe::keeps_messages(read))
}

/// Process and user at the other end.
pub fn peer(fd: c_int) -> Result<(u32, u32), isize> {
    match files::get(fd) {
        Some(Fd::Pair { read, .. }) => pipe::peer(read),
        _ => Err(code::ENOTCONN),
    }
}

// Messages.

/// Text about descriptors on their way.
struct About {
    bytes: [u8; PIPE_PASS_MAX],
    len: usize,
}

impl Write for About {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let place = self.bytes.get_mut(self.len..self.len + text.len());
        place.ok_or(fmt::Error)?.copy_from_slice(text.as_bytes());
        self.len += text.len();
        Ok(())
    }
}

/// `struct cmsghdr`. The next one starts at a multiple of the size of a pointer.
#[repr(C)]
#[derive(Clone, Copy)]
struct Header {
    len: u32,
    level: c_int,
    kind: c_int,
}

const ALIGN: usize = size_of::<usize>();
const HEADER: usize = size_of::<Header>().next_multiple_of(ALIGN);
const FD: usize = size_of::<c_int>();

/// The descriptors in the control data of a message.
fn rights(control: &[u8]) -> Result<([c_int; PASS_MOST], usize), isize> {
    let mut found = [0; PASS_MOST];
    let mut count = 0;
    let mut rest = control;
    while rest.len() >= HEADER {
        // SAFETY: there are enough bytes, and every bit pattern is a header.
        let header = unsafe { rest.as_ptr().cast::<Header>().read_unaligned() };
        let len = header.len as usize;
        if len < HEADER || len > rest.len() {
            return Err(code::EINVAL);
        }
        if header.level != SOL_SOCKET || header.kind != SCM_RIGHTS {
            return Err(code::EINVAL);
        }
        for fd in rest[HEADER..len].as_chunks::<FD>().0 {
            *found.get_mut(count).ok_or(code::EINVAL)? = c_int::from_ne_bytes(*fd);
            count += 1;
        }
        rest = rest.get(len.next_multiple_of(ALIGN)..).unwrap_or(&[]);
    }
    Ok((found, count))
}

/// Sends `data` with the descriptors in `control`; everything unless the socket does not wait.
pub fn send(fd: c_int, data: &[u8], control: &[u8], now: bool) -> Result<usize, isize> {
    let (write, nonblock) = match files::get(fd) {
        Some(Fd::Pair {
            write, nonblock, ..
        }) => (write, nonblock || now),
        Some(Fd::Local { .. } | Fd::Listener { .. }) => return Err(code::ENOTCONN),
        Some(_) => return Err(ENOTSOCK),
        None => return Err(EBADF),
    };
    events::touched(fd, POLLOUT);
    let (fds, count) = rights(control)?;
    let fds = &fds[..count];
    if data.is_empty() {
        return if fds.is_empty() {
            Ok(0)
        } else {
            Err(code::EINVAL)
        };
    }
    if fds.is_empty() {
        return pipe::send_all(write, data, &[], nonblock);
    }
    for fd in fds {
        match files::get(*fd) {
            None => return Err(EBADF),
            // Its list is in this program.
            Some(Fd::Epoll(_)) => return Err(code::EINVAL),
            Some(_) => {}
        }
    }
    let mut about = About {
        bytes: [0; PIPE_PASS_MAX],
        len: 0,
    };
    // The message has its own uses until somebody reads it.
    let whats = || fds.iter().filter_map(|fd| files::get(*fd));
    whats().for_each(files::share_with_others);
    let written = whats().try_for_each(|what| files::describe_one(what, &mut about));
    let result = match written {
        Ok(()) => pipe::send_all(write, data, &about.bytes[..about.len], nonblock),
        Err(_) => Err(code::EMSGSIZE),
    };
    if result.is_err() {
        whats().for_each(files::let_go);
    }
    result
}

/// What [`receive`] got: bytes of data, bytes of control data and `msg_flags`.
pub struct Message {
    pub len: usize,
    pub control: usize,
    pub flags: c_int,
}

pub fn receive(
    fd: c_int,
    out: &mut [u8],
    control: &mut [u8],
    now: bool,
    peek: bool,
    flags: c_int,
) -> Result<Message, isize> {
    let (read, nonblock) = match files::get(fd) {
        Some(Fd::Pair { read, nonblock, .. }) => (read, nonblock || now),
        Some(Fd::Local { .. } | Fd::Listener { .. }) => return Err(code::ENOTCONN),
        Some(_) => return Err(ENOTSOCK),
        None => return Err(EBADF),
    };
    let mut message = Message {
        len: 0,
        control: 0,
        flags: 0,
    };
    if out.is_empty() {
        return Ok(message);
    }
    events::touched(fd, POLLIN);
    let received = pipe::receive(read, out, nonblock, peek)?;
    message.len = received.len;
    let mut count = 0;
    for text in received.about().split(';').filter(|text| !text.is_empty()) {
        // There is no place for another open file.
        let Some(what) = files::take_one(text) else {
            message.flags |= MSG_CTRUNC;
            continue;
        };
        let place = HEADER + count * FD;
        let added = match control.get_mut(place..place + FD) {
            Some(place) => files::add(what).map(|fd| {
                files::set_private(fd, flags & MSG_CMSG_CLOEXEC != 0);
                place.copy_from_slice(&(fd as c_int).to_ne_bytes());
            }),
            None => Err(code::ENOBUFS),
        };
        match added {
            Ok(()) => count += 1,
            Err(_) => {
                files::drop_taken(what);
                message.flags |= MSG_CTRUNC;
            }
        }
    }
    if count > 0 {
        let len = HEADER + count * FD;
        let header = Header {
            len: len as u32,
            level: SOL_SOCKET,
            kind: SCM_RIGHTS,
        };
        // SAFETY: the descriptors after the header have a place in `control`, so it has one too.
        unsafe {
            control
                .as_mut_ptr()
                .cast::<Header>()
                .write_unaligned(header)
        };
        message.control = len.next_multiple_of(ALIGN).min(control.len());
    }
    Ok(message)
}

// Waiting.

/// What `poll` asks `svc.pipe` about a descriptor, if it is one of its own.
pub fn wanted(entry: &Pollfd) -> Option<Wanted> {
    let events = entry.events as u8;
    let (read, write) = match files::get(entry.fd)? {
        Fd::Pipe {
            id, write: true, ..
        } => (None, Some(id)),
        Fd::Pipe { id, .. } | Fd::Listener { id, .. } | Fd::Counter { id, .. } => (Some(id), None),
        Fd::Pair { read, write, .. } => (Some(read), Some(write)),
        _ => return None,
    };
    Some(Wanted {
        read,
        write,
        events,
    })
}

/// Asks `svc.pipe` about its descriptors among `fds`, and waits at most `ms` milliseconds if one
/// request holds them all. `arrived` gets the numbers of [`pipe::poll`], as far as it has room.
pub fn ask(fds: &mut [Pollfd], arrived: &mut [u32], ms: u32) -> Result<c_int, isize> {
    let mut batch = [Wanted {
        read: None,
        write: None,
        events: 0,
    }; PIPE_POLL_MOST];
    let mut places = [0; PIPE_POLL_MOST];
    let (mut used, mut ready) = (0, 0);
    for place in 0..=fds.len() {
        if used == batch.len() || (place == fds.len() && used > 0) {
            let mut answers = [(0, 0); PIPE_POLL_MOST];
            ready += pipe::poll(&batch[..used], &mut answers, ms)? as c_int;
            for (place, (events, new)) in places[..used].iter().zip(answers) {
                fds[*place].revents = i16::from(events);
                if let Some(arrived) = arrived.get_mut(*place) {
                    *arrived = new;
                }
            }
            used = 0;
        }
        if let Some(wanted) = fds.get(place).and_then(wanted) {
            (batch[used], places[used]) = (wanted, place);
            used += 1;
        }
    }
    Ok(ready)
}
