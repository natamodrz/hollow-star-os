//! BSD sockets over `svc.net` (`libdelta::net`): IPv4 TCP, UDP and ping (`SOCK_DGRAM` with
//! `IPPROTO_ICMP`), `poll`/`select` that wait for sockets, names (`getaddrinfo`, `gethostbyname`)
//! and the text forms of addresses.

use core::ffi::{c_char, c_int, c_void};

use core::ptr::{null, null_mut};
use core::slice;

use libdelta::delta_abi::{NET_NONBLOCK, NET_PEEK, PIPE_SIZE, errno as code};
use libdelta::net::{self, Ip};
use libdelta::{sleep, uptime_ms};

use crate::files::{self, EBADF, Fd};
use crate::memory::{free, malloc};
use crate::{Global, events, fail, local};

const AF_INET: c_int = 2;
const SOCK_STREAM: c_int = 1;
const SOCK_DGRAM: c_int = 2;
const SOCK_SEQPACKET: c_int = 5;
const SOCK_RAW: c_int = 3;
const SOCK_NONBLOCK: c_int = 0o4000;
const SOCK_CLOEXEC: c_int = 0o2000000;
const IPPROTO_ICMP: c_int = 1;
const IPPROTO_TCP: c_int = 6;
const IPPROTO_UDP: c_int = 17;
const SOL_SOCKET: c_int = 1;
const SO_PEERCRED: c_int = 17;
const SO_DOMAIN: c_int = 39;
const SO_TYPE: c_int = 3;
const SO_ERROR: c_int = 4;
const SO_SNDBUF: c_int = 7;
const SO_RCVBUF: c_int = 8;
const MSG_PEEK: c_int = 2;
const MSG_DONTWAIT: c_int = 0x40;
const MSG_NOSIGNAL: c_int = 0x4000;
pub const POLLIN: i16 = 0x001;
pub const POLLOUT: i16 = 0x004;
pub const POLLERR: i16 = 0x008;
pub const POLLHUP: i16 = 0x010;
const POLLNVAL: i16 = 0x020;
pub const ENOTSOCK: isize = -88;

/// `struct sockaddr_in`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SockaddrIn {
    family: u16,
    /// Big-endian.
    port: u16,
    address: [u8; 4],
    zero: [u8; 8],
}

impl SockaddrIn {
    fn new(address: Ip, port: u16) -> Self {
        Self {
            family: AF_INET as u16,
            port: port.to_be(),
            address,
            zero: [0; 8],
        }
    }
}

/// The socket behind `fd`, and whether it does not wait.
fn socket_of(fd: c_int) -> Result<(u32, bool), isize> {
    match files::get(fd) {
        Some(Fd::Socket { id, nonblock }) => Ok((id, nonblock)),
        Some(_) => Err(ENOTSOCK),
        None => Err(EBADF),
    }
}

/// Address and port in `address`.
///
/// # Safety
/// `address` points to `length` readable bytes, or is null.
unsafe fn read_address(address: *const c_void, length: u32) -> Result<(Ip, u16), isize> {
    if address.is_null() || (length as usize) < size_of::<SockaddrIn>() {
        return Err(code::EINVAL);
    }
    // SAFETY: the caller passes at least `sockaddr_in` bytes.
    let sockaddr = unsafe { address.cast::<SockaddrIn>().read_unaligned() };
    if c_int::from(sockaddr.family) != AF_INET {
        return Err(code::EAFNOSUPPORT);
    }
    Ok((sockaddr.address, u16::from_be(sockaddr.port)))
}

/// Writes `address`:`port` for the caller, cut to its room.
///
/// # Safety
/// `out` has `*length` writable bytes; both may be null.
unsafe fn write_address(out: *mut c_void, length: *mut u32, address: Ip, port: u16) {
    if out.is_null() || length.is_null() {
        return;
    }
    let sockaddr = SockaddrIn::new(address, port);
    // SAFETY: the caller passes `length`.
    let room = unsafe { length.read() } as usize;
    let count = room.min(size_of::<SockaddrIn>());
    // SAFETY: `out` has `room` bytes, and `sockaddr` is plain data.
    unsafe {
        out.cast::<u8>()
            .copy_from_nonoverlapping((&raw const sockaddr).cast::<u8>(), count);
        length.write(size_of::<SockaddrIn>() as u32);
    }
}

/// Writes the address of a socket of `AF_UNIX` without a name: only the family.
///
/// # Safety
/// As [`write_address`].
unsafe fn write_family(out: *mut c_void, length: *mut u32) {
    if out.is_null() || length.is_null() {
        return;
    }
    let family = (local::AF_UNIX as u16).to_ne_bytes();
    // SAFETY: the caller passes `length`, and room for as many bytes.
    unsafe {
        let count = (length.read() as usize).min(family.len());
        out.cast::<u8>()
            .copy_from_nonoverlapping(family.as_ptr(), count);
        length.write(family.len() as u32);
    }
}

fn flags_for(nonblock: bool, flags: c_int) -> u32 {
    let mut net_flags = 0;
    if nonblock || flags & MSG_DONTWAIT != 0 {
        net_flags |= NET_NONBLOCK;
    }
    if flags & MSG_PEEK != 0 {
        net_flags |= NET_PEEK;
    }
    net_flags
}

#[unsafe(no_mangle)]
pub extern "C" fn socket(domain: c_int, kind: c_int, protocol: c_int) -> c_int {
    if domain == local::AF_UNIX {
        if kind & 0xF != SOCK_STREAM {
            return fail(code::EPROTONOSUPPORT);
        }
        let nonblock = kind & SOCK_NONBLOCK != 0;
        return match files::add(Fd::Local { nonblock }) {
            Ok(fd) => {
                files::set_private(fd, kind & SOCK_CLOEXEC != 0);
                fd as c_int
            }
            Err(error) => fail(error),
        };
    }
    if domain != AF_INET {
        return fail(code::EAFNOSUPPORT);
    }
    let opened = match (kind & 0xF, protocol) {
        (SOCK_STREAM, 0 | IPPROTO_TCP) => net::Socket::tcp(),
        (SOCK_DGRAM, 0 | IPPROTO_UDP) => net::Socket::udp(),
        (SOCK_DGRAM, IPPROTO_ICMP) => net::Socket::icmp(),
        // Like Linux for users: ping programs then try `SOCK_DGRAM`.
        (SOCK_RAW, _) => return fail(code::EPERM),
        _ => return fail(code::EPROTONOSUPPORT),
    };
    let socket = match opened {
        Ok(socket) => socket,
        Err(error) => return fail(error),
    };
    let nonblock = kind & SOCK_NONBLOCK != 0;
    match files::add(Fd::Socket {
        id: socket.raw(),
        nonblock,
    }) {
        Ok(fd) => {
            files::set_private(fd, kind & SOCK_CLOEXEC != 0);
            socket.into_raw();
            fd as c_int
        }
        Err(error) => fail(error),
    }
}

/// # Safety
/// `address` points to `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn bind(fd: c_int, address: *const c_void, length: u32) -> c_int {
    if local::is_local(fd) {
        // SAFETY: the caller's promise.
        return done(unsafe { local::bind(fd, address, length) });
    }
    let result = socket_of(fd).and_then(|(id, _)| {
        // SAFETY: the caller's promise.
        let (ip, port) = unsafe { read_address(address, length) }?;
        net::bind_raw(id, ip, port)
    });
    done(result)
}

/// # Safety
/// `address` points to `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn connect(fd: c_int, address: *const c_void, length: u32) -> c_int {
    if local::is_local(fd) {
        // SAFETY: the caller's promise.
        return done(unsafe { local::connect(fd, address, length) });
    }
    let result = socket_of(fd).and_then(|(id, nonblock)| {
        // SAFETY: the caller's promise.
        let (ip, port) = unsafe { read_address(address, length) }?;
        let flags = if nonblock { NET_NONBLOCK } else { 0 };
        net::connect_raw(id, ip, port, flags)
    });
    done(result)
}

#[unsafe(no_mangle)]
pub extern "C" fn listen(fd: c_int, backlog: c_int) -> c_int {
    if local::is_local(fd) {
        return done(local::listen(fd, backlog));
    }
    let result = socket_of(fd).and_then(|(id, _)| net::listen_raw(id, backlog.clamp(1, 8) as u32));
    done(result)
}

/// # Safety
/// As `accept4`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn accept(fd: c_int, address: *mut c_void, length: *mut u32) -> c_int {
    // SAFETY: the same promise.
    unsafe { accept4(fd, address, length, 0) }
}

/// # Safety
/// `address` has `*length` writable bytes, or both are null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn accept4(
    fd: c_int,
    address: *mut c_void,
    length: *mut u32,
    flags: c_int,
) -> c_int {
    if local::is_local(fd) {
        let accepted = local::accept(fd, flags & SOCK_NONBLOCK != 0, flags & SOCK_CLOEXEC != 0);
        return match accepted {
            Ok(new) => {
                // SAFETY: the caller's promise.
                unsafe { write_family(address, length) };
                new
            }
            Err(error) => fail(error),
        };
    }
    let (id, nonblock) = match socket_of(fd) {
        Ok(found) => found,
        Err(error) => return fail(error),
    };
    let (child, ip, port) = match net::accept_raw(id, flags_for(nonblock, 0)) {
        Ok(found) => found,
        Err(error) => return fail(error),
    };
    let what = Fd::Socket {
        id: child,
        nonblock: flags & SOCK_NONBLOCK != 0,
    };
    match files::add(what) {
        Ok(new) => {
            files::set_private(new, flags & SOCK_CLOEXEC != 0);
            // SAFETY: the caller's promise.
            unsafe { write_address(address, length, ip, port) };
            new as c_int
        }
        Err(error) => {
            let _ = net::close(child);
            fail(error)
        }
    }
}

fn fail_to_send(error: isize, flags: c_int) -> isize {
    if error == code::EPIPE && flags & MSG_NOSIGNAL == 0 {
        crate::signal::nobody_reads();
    }
    fail(error) as isize
}

/// Sends from `data`; for TCP everything unless the socket does not wait.
pub fn send_bytes(fd: c_int, data: &[u8], flags: c_int, to: Option<(Ip, u16)>) -> isize {
    if local::is_local(fd) {
        return match local::send(fd, data, &[], flags & MSG_DONTWAIT != 0) {
            Ok(count) => count as isize,
            Err(error) => fail_to_send(error, flags),
        };
    }
    let (id, nonblock) = match socket_of(fd) {
        Ok(found) => found,
        Err(error) => return fail(error) as isize,
    };
    events::touched(fd, POLLOUT);
    let net_flags = flags_for(nonblock, flags) & NET_NONBLOCK;
    let (ip, port) = to.unwrap_or(([0; 4], 0));
    let mut sent = 0;
    loop {
        match net::send_raw(id, &data[sent..], ip, port, net_flags, 0) {
            Ok(count) => sent += count,
            Err(code::EAGAIN) if sent > 0 => return sent as isize,
            Err(error) => return fail(error) as isize,
        }
        if sent >= data.len() || net_flags != 0 || to.is_some() {
            return sent as isize;
        }
    }
}

/// Receives into `out`: the count, and the sender.
pub fn receive_bytes(fd: c_int, out: &mut [u8], flags: c_int) -> Result<(usize, Ip, u16), isize> {
    if local::is_local(fd) {
        let (now, peek) = (flags & MSG_DONTWAIT != 0, flags & MSG_PEEK != 0);
        let message = local::receive(fd, out, &mut [], now, peek, flags)?;
        return Ok((message.len, [0; 4], 0));
    }
    events::touched(fd, POLLIN);
    let (id, nonblock) = socket_of(fd)?;
    net::recv_raw(id, out, flags_for(nonblock, flags), 0)
}

/// # Safety
/// `data` has `length` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn send(
    fd: c_int,
    data: *const c_void,
    length: usize,
    flags: c_int,
) -> isize {
    // SAFETY: the same promise.
    unsafe { sendto(fd, data, length, flags, null(), 0) }
}

/// # Safety
/// `data` has `length` readable bytes; `to` points to `to_length` bytes or is null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sendto(
    fd: c_int,
    data: *const c_void,
    length: usize,
    flags: c_int,
    to: *const c_void,
    to_length: u32,
) -> isize {
    if data.is_null() && length > 0 {
        return fail(code::EINVAL) as isize;
    }
    let target = if to.is_null() {
        None
    } else {
        // SAFETY: the caller's promise.
        match unsafe { read_address(to, to_length) } {
            Ok(target) => Some(target),
            Err(error) => return fail(error) as isize,
        }
    };
    // SAFETY: the caller passes `length` bytes.
    let data = unsafe { slice::from_raw_parts(data.cast::<u8>(), length) };
    send_bytes(fd, data, flags, target)
}

/// # Safety
/// `out` has room for `length` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recv(fd: c_int, out: *mut c_void, length: usize, flags: c_int) -> isize {
    // SAFETY: the same promise.
    unsafe { recvfrom(fd, out, length, flags, null_mut(), null_mut()) }
}

/// # Safety
/// `out` has room for `length` bytes; `from` has `*from_length` writable bytes, or both are
/// null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recvfrom(
    fd: c_int,
    out: *mut c_void,
    length: usize,
    flags: c_int,
    from: *mut c_void,
    from_length: *mut u32,
) -> isize {
    if out.is_null() && length > 0 {
        return fail(code::EINVAL) as isize;
    }
    // SAFETY: the caller passes room for `length` bytes.
    let out = unsafe { slice::from_raw_parts_mut(out.cast::<u8>(), length) };
    match receive_bytes(fd, out, flags) {
        Ok((count, ..)) if local::is_local(fd) => {
            // SAFETY: the caller's promise.
            unsafe { write_family(from, from_length) };
            count as isize
        }
        Ok((count, ip, port)) => {
            // SAFETY: the caller's promise.
            unsafe { write_address(from, from_length, ip, port) };
            count as isize
        }
        Err(error) => fail(error) as isize,
    }
}

#[repr(C)]
pub struct Iovec {
    base: *mut c_void,
    len: usize,
}

#[repr(C)]
pub struct Msghdr {
    name: *mut c_void,
    name_len: u32,
    iov: *mut Iovec,
    iov_len: c_int,
    control: *mut c_void,
    control_len: u32,
    flags: c_int,
}

/// The control data of a message.
///
/// # Safety
/// `message` is valid, with `control_len` bytes at `control` that nothing else uses, or null.
unsafe fn control_of<'a>(message: &Msghdr) -> &'a mut [u8] {
    if message.control.is_null() {
        return &mut [];
    }
    // SAFETY: the caller's promise.
    unsafe { slice::from_raw_parts_mut(message.control.cast(), message.control_len as usize) }
}

/// Reads into several places.
///
/// # Safety
/// `parts` holds `count` entries with writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn readv(fd: c_int, parts: *const Iovec, count: c_int) -> isize {
    // SAFETY: the caller's promise.
    unsafe { each_part(parts, count, |base, len| files::read(fd, base, len)) }
}

/// Writes from several places.
///
/// # Safety
/// `parts` holds `count` entries with readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn writev(fd: c_int, parts: *const Iovec, count: c_int) -> isize {
    // SAFETY: the caller's promise.
    unsafe { each_part(parts, count, |base, len| files::write(fd, base, len)) }
}

/// Runs `what` for each part until one is not done whole.
///
/// # Safety
/// `parts` holds `count` entries.
unsafe fn each_part(
    parts: *const Iovec,
    count: c_int,
    what: impl Fn(*mut c_void, usize) -> isize,
) -> isize {
    if parts.is_null() || count < 0 {
        return fail(code::EINVAL) as isize;
    }
    let mut total = 0;
    // SAFETY: the caller's promise.
    let parts = unsafe { slice::from_raw_parts(parts, count as usize) };
    for part in parts.iter().filter(|part| part.len > 0) {
        let done = what(part.base, part.len);
        if done < 0 {
            return if total > 0 { total } else { done };
        }
        total += done;
        if (done as usize) < part.len {
            break;
        }
    }
    total
}

/// The parts of a message as one block from `malloc` (to be freed), and its length.
///
/// # Safety
/// `message` is a valid `msghdr`.
unsafe fn gather(message: *const Msghdr) -> Result<(*mut u8, usize), isize> {
    // SAFETY: the caller's promise.
    let message = unsafe { &*message };
    let parts = if message.iov.is_null() {
        &[][..]
    } else {
        // SAFETY: `iov` holds `iov_len` entries.
        unsafe { slice::from_raw_parts(message.iov, message.iov_len.max(0) as usize) }
    };
    let total: usize = parts.iter().map(|part| part.len).sum();
    let block = malloc(total.max(1)).cast::<u8>();
    if block.is_null() {
        return Err(code::ENOMEM);
    }
    let mut at = 0;
    for part in parts {
        // SAFETY: each part has `len` readable bytes, and the block `total`.
        unsafe {
            block
                .add(at)
                .copy_from_nonoverlapping(part.base.cast::<u8>(), part.len)
        };
        at += part.len;
    }
    Ok((block, total))
}

/// # Safety
/// `message` is a valid `msghdr`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn sendmsg(fd: c_int, message: *const Msghdr, flags: c_int) -> isize {
    if message.is_null() {
        return fail(code::EINVAL) as isize;
    }
    // SAFETY: the caller's promise.
    let (block, total) = match unsafe { gather(message) } {
        Ok(found) => found,
        Err(error) => return fail(error) as isize,
    };
    // SAFETY: as above.
    let (name, name_len) = unsafe { ((*message).name, (*message).name_len) };
    let result = if local::is_local(fd) {
        // SAFETY: the block has `total` bytes, and `message` is as the caller promised.
        let (data, control) =
            unsafe { (slice::from_raw_parts(block, total), control_of(&*message)) };
        match local::send(fd, data, control, flags & MSG_DONTWAIT != 0) {
            Ok(count) => count as isize,
            Err(error) => fail_to_send(error, flags),
        }
    } else {
        // SAFETY: the block has `total` bytes.
        unsafe { sendto(fd, block.cast(), total, flags, name, name_len) }
    };
    free(block.cast());
    result
}

/// # Safety
/// `message` is a valid `msghdr` with writable parts.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn recvmsg(fd: c_int, message: *mut Msghdr, flags: c_int) -> isize {
    if message.is_null() {
        return fail(code::EINVAL) as isize;
    }
    // SAFETY: the caller's promise.
    let message = unsafe { &mut *message };
    let parts = if message.iov.is_null() {
        &[][..]
    } else {
        // SAFETY: `iov` holds `iov_len` entries.
        unsafe { slice::from_raw_parts(message.iov, message.iov_len.max(0) as usize) }
    };
    let total: usize = parts.iter().map(|part| part.len).sum();
    let block = malloc(total.max(1)).cast::<u8>();
    if block.is_null() {
        return fail(code::ENOMEM) as isize;
    }
    // SAFETY: the block has `total` bytes.
    let out = unsafe { slice::from_raw_parts_mut(block, total) };
    let is_local = local::is_local(fd);
    let received = if is_local {
        let (now, peek) = (flags & MSG_DONTWAIT != 0, flags & MSG_PEEK != 0);
        // SAFETY: the caller's promise.
        let control = unsafe { control_of(message) };
        local::receive(fd, out, control, now, peek, flags)
    } else {
        receive_bytes(fd, out, flags).map(|(len, ip, port)| {
            // SAFETY: `name` has `name_len` bytes, or is null.
            unsafe { write_address(message.name, &raw mut message.name_len, ip, port) };
            local::Message {
                len,
                control: 0,
                flags: 0,
            }
        })
    };
    let result = match received {
        Ok(received) => {
            let count = received.len;
            let mut at = 0;
            for part in parts {
                let take = part.len.min(count - at);
                // SAFETY: each part has `len` writable bytes.
                unsafe {
                    part.base
                        .cast::<u8>()
                        .copy_from_nonoverlapping(block.add(at), take)
                };
                at += take;
            }
            if is_local {
                message.name_len = 0;
            }
            message.control_len = received.control as u32;
            message.flags = received.flags;
            count as isize
        }
        Err(error) => fail(error) as isize,
    };
    free(block.cast());
    result
}

#[unsafe(no_mangle)]
pub extern "C" fn shutdown(fd: c_int, how: c_int) -> c_int {
    if local::is_local(fd) {
        return done(local::shutdown(fd, how));
    }
    let result = socket_of(fd).and_then(|(id, _)| net::shutdown_raw(id, how as u32));
    done(result)
}

/// Options are accepted and ignored: the stack has no settings yet.
///
/// # Safety
/// Nothing is read.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn setsockopt(
    fd: c_int,
    _level: c_int,
    _name: c_int,
    _value: *const c_void,
    _length: u32,
) -> c_int {
    if local::is_local(fd) {
        return 0;
    }
    done(socket_of(fd).map(drop))
}

/// `SO_ERROR` (taken), `SO_TYPE` and the sizes of the buffers; other options read as 0.
///
/// # Safety
/// `value` has `*length` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getsockopt(
    fd: c_int,
    level: c_int,
    name: c_int,
    value: *mut c_void,
    length: *mut u32,
) -> c_int {
    if value.is_null() || length.is_null() {
        return fail(code::EINVAL);
    }
    if local::is_local(fd) {
        // `struct ucred`: process, user and group.
        let mut words = [0u32; 3];
        let mut count = 1;
        match (level, name) {
            (SOL_SOCKET, SO_PEERCRED) => match local::peer(fd) {
                Ok((pid, user)) => (words, count) = ([pid, user, user], 3),
                Err(error) => return fail(error),
            },
            (SOL_SOCKET, SO_TYPE) if local::keeps_messages(fd) => words[0] = SOCK_SEQPACKET as u32,
            (SOL_SOCKET, SO_TYPE) => words[0] = SOCK_STREAM as u32,
            (SOL_SOCKET, SO_SNDBUF | SO_RCVBUF) => words[0] = PIPE_SIZE as u32,
            (SOL_SOCKET, SO_DOMAIN) => words[0] = local::AF_UNIX as u32,
            _ => {}
        }
        // SAFETY: the caller passes `*length` bytes, and at most as many are written.
        unsafe {
            let bytes = (length.read() as usize).min(count * size_of::<u32>());
            value
                .cast::<u8>()
                .copy_from_nonoverlapping(words.as_ptr().cast(), bytes);
            length.write(bytes as u32);
        }
        return 0;
    }
    let (id, _) = match socket_of(fd) {
        Ok(found) => found,
        Err(error) => return fail(error),
    };
    let number: c_int = match (level, name) {
        (SOL_SOCKET, SO_ERROR) => match net::name(id, true) {
            Ok(reply) => reply.result as c_int,
            Err(error) => return fail(error),
        },
        (SOL_SOCKET, SO_TYPE) => match net::name(id, false) {
            // The stack does not tell the kind; TCP sockets are the usual case.
            Ok(_) => SOCK_STREAM,
            Err(error) => return fail(error),
        },
        (SOL_SOCKET, SO_SNDBUF | SO_RCVBUF) => PIPE_SIZE as c_int,
        _ => 0,
    };
    // SAFETY: the caller passes `*length` bytes.
    unsafe {
        let room = length.read() as usize;
        let bytes = number.to_ne_bytes();
        let count = room.min(bytes.len());
        value
            .cast::<u8>()
            .copy_from_nonoverlapping(bytes.as_ptr(), count);
        length.write(bytes.len() as u32);
    }
    0
}

/// # Safety
/// As [`write_address`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getsockname(fd: c_int, address: *mut c_void, length: *mut u32) -> c_int {
    if local::is_local(fd) {
        // SAFETY: the caller's promise.
        unsafe { write_family(address, length) };
        return 0;
    }
    match socket_of(fd).and_then(|(id, _)| net::name(id, false)) {
        Ok(reply) => {
            // SAFETY: the caller's promise.
            unsafe { write_address(address, length, reply.address, reply.port) };
            0
        }
        Err(error) => fail(error),
    }
}

/// # Safety
/// As [`write_address`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getpeername(fd: c_int, address: *mut c_void, length: *mut u32) -> c_int {
    if local::is_local(fd) {
        if let Err(error) = local::peer(fd) {
            return fail(error);
        }
        // SAFETY: the caller's promise.
        unsafe { write_family(address, length) };
        return 0;
    }
    match socket_of(fd).and_then(|(id, _)| net::name(id, false)) {
        Ok(reply) => {
            let inline = reply.inline;
            let port = u16::from_le_bytes([inline[4], inline[5]]);
            if port == 0 {
                return fail(code::ENOTCONN);
            }
            let ip = [inline[0], inline[1], inline[2], inline[3]];
            // SAFETY: the caller's promise.
            unsafe { write_address(address, length, ip, port) };
            0
        }
        Err(error) => fail(error),
    }
}

/// Creates a connected pair of bidirectional local `AF_UNIX` sockets backed by two `svc.pipe` pipes.
///
/// # Safety
/// `fds` must point to at least 2 writable `c_int` slots.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn socketpair(
    domain: c_int,
    kind: c_int,
    _protocol: c_int,
    fds: *mut c_int,
) -> c_int {
    if domain != local::AF_UNIX || fds.is_null() {
        return fail(code::EOPNOTSUPP);
    }
    let base_kind = kind & !(SOCK_CLOEXEC | SOCK_NONBLOCK);
    let new = match base_kind {
        SOCK_STREAM => crate::pipe::create,
        SOCK_DGRAM | SOCK_SEQPACKET => crate::pipe::create_packets,
        _ => return fail(code::EOPNOTSUPP),
    };
    let Ok(p0) = new() else {
        return fail(code::ENOMEM);
    };
    let Ok(p1) = new() else {
        crate::pipe::close(p0, false);
        crate::pipe::close(p0, true);
        return fail(code::ENOMEM);
    };
    let private = kind & SOCK_CLOEXEC != 0;
    match files::open_pair(p1, p0, p0, p1, private, kind & SOCK_NONBLOCK != 0) {
        Ok((a, b)) => {
            // SAFETY: caller provides space for 2 `c_int` descriptors.
            unsafe {
                fds.write(a);
                fds.add(1).write(b);
            }
            0
        }
        Err(err) => {
            crate::pipe::close(p0, false);
            crate::pipe::close(p0, true);
            crate::pipe::close(p1, false);
            crate::pipe::close(p1, true);
            fail(err)
        }
    }
}

fn done(result: Result<(), isize>) -> c_int {
    match result {
        Ok(()) => 0,
        Err(error) => fail(error),
    }
}

// Waiting.

#[repr(C)]
pub struct Pollfd {
    pub fd: c_int,
    pub events: i16,
    pub revents: i16,
}

/// Waits until a descriptor is ready, at most `timeout_ms` (negative: no limit). Files count as
/// always ready; the terminal is asked whether something was typed (readline gathers
/// keys while it believes that more are there, and shows nothing meanwhile); sockets are asked
/// from `svc.net`, pipes and sockets of `AF_UNIX` from `svc.pipe`.
///
/// # Safety
/// `fds` holds `count` entries.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn poll(fds: *mut Pollfd, count: usize, timeout_ms: c_int) -> c_int {
    let fds = if fds.is_null() {
        &mut [][..]
    } else {
        // SAFETY: the caller passes `count` entries.
        unsafe { slice::from_raw_parts_mut(fds, count) }
    };
    let end = (timeout_ms >= 0).then(|| uptime_ms() + timeout_ms as u64);
    match wait(fds, &mut [], end) {
        Ok(ready) => ready,
        Err(error) => fail(error),
    }
}

/// [`poll`] until the time `end` (`uptime_ms`), if there is one. `arrived` gets a number for each
/// descriptor of `svc.pipe` that changes when something new arrives, as far as it has room.
pub fn wait(fds: &mut [Pollfd], arrived: &mut [u32], end: Option<u64>) -> Result<c_int, isize> {
    // What waits for the screen goes there before waiting, as on a real terminal.
    files::flush_out();
    // A handler that runs meanwhile ends the wait (`EINTR`), as on other systems.
    let handled = crate::signal::handled();
    loop {
        let mut other = 0;
        let mut sockets = 0;
        let mut locals = 0;
        // Whether the terminal is asked for input that has not come yet.
        let mut typing = false;
        // Whether a list of `epoll` has nothing ready yet.
        let mut nested = false;
        for entry in fds.iter_mut() {
            entry.revents = 0;
            if entry.fd < 0 {
                continue;
            }
            match files::get(entry.fd) {
                Some(Fd::Socket { .. }) => sockets += 1,
                Some(
                    Fd::Pipe { .. } | Fd::Pair { .. } | Fd::Listener { .. } | Fd::Counter { .. },
                ) => locals += 1,
                Some(Fd::Epoll(slot)) => {
                    let ready = events::ready(slot);
                    nested |= !ready;
                    entry.revents = if ready { entry.events & POLLIN } else { 0 };
                    other += c_int::from(entry.revents != 0);
                }
                // As on Linux: neither connected nor listening.
                Some(Fd::Local { .. }) => {
                    entry.revents = entry.events & POLLOUT | POLLHUP;
                    other += 1;
                }
                Some(Fd::Terminal) => {
                    let wanted = entry.events & POLLIN != 0;
                    let input = wanted && crate::terminal::input_ready();
                    typing |= wanted && !input;
                    entry.revents = entry.events & POLLOUT | if input { POLLIN } else { 0 };
                    other += c_int::from(entry.revents != 0);
                }
                Some(_) => {
                    entry.revents = entry.events & (POLLIN | POLLOUT);
                    other += c_int::from(entry.revents != 0);
                }
                None => {
                    entry.revents = POLLNVAL;
                    other += 1;
                }
            }
        }
        let left = end.map(|end| end.saturating_sub(uptime_ms()));
        if other == 0 && crate::signal::handled() != handled {
            return Err(code::EINTR);
        }
        let servers = sockets + locals > 0;
        if !servers && !nested && typing && other == 0 && left.is_none() {
            // Only the terminal to watch, without a time limit: no need to ask again and again.
            crate::terminal::wait_input();
            continue;
        }
        if !servers && !nested && !typing {
            if other == 0 && left != Some(0) {
                // Nothing to wait for but time.
                sleep(left.unwrap_or(0) as usize);
            }
            return Ok(other);
        }
        // Only one server can be waited for, and only with one request. Otherwise only look.
        let kinds = c_int::from(sockets > 0) + c_int::from(locals > 0) + c_int::from(typing);
        let fits = sockets <= libdelta::delta_abi::NET_POLL_MOST
            && locals <= libdelta::delta_abi::PIPE_POLL_MOST;
        // The terminal has no request with a time limit.
        let waits = other == 0 && kinds == 1 && fits && !nested && !typing;
        let mut ready = 0;
        if sockets > 0 {
            ready += ask_sockets(fds, if waits { left } else { Some(0) })?;
        }
        // The server of pipes answers after a second at the latest.
        let mut busy = false;
        if locals > 0 {
            let most = u64::from(libdelta::delta_abi::PIPE_POLL_MS);
            let ms = if waits {
                left.unwrap_or(most).min(most)
            } else {
                0
            };
            match local::ask(fds, arrived, ms as u32) {
                Ok(count) => ready += count,
                Err(code::EAGAIN) => busy = true,
                Err(error) => return Err(error),
            }
        }
        if ready + other > 0 || left == Some(0) {
            return Ok(ready + other);
        }
        if !waits || busy {
            sleep(10);
        }
    }
}

/// Asks `svc.net` about the sockets among `fds`, at most eight at a time.
fn ask_sockets(fds: &mut [Pollfd], wait: Option<u64>) -> Result<c_int, isize> {
    let mut batch = [(0u32, 0u16); libdelta::delta_abi::NET_POLL_MOST];
    let mut places = [0usize; libdelta::delta_abi::NET_POLL_MOST];
    let mut ready = 0;
    let mut used = 0;
    let mut flush = |batch: &[(u32, u16)], places: &[usize], fds: &mut [Pollfd]| {
        let mut answers = [0u16; libdelta::delta_abi::NET_POLL_MOST];
        net::poll(batch, &mut answers, wait)?;
        for (place, revents) in places.iter().zip(answers) {
            fds[*place].revents = revents as i16;
            ready += c_int::from(revents != 0);
        }
        Ok::<(), isize>(())
    };
    for place in 0..fds.len() {
        if let Some(Fd::Socket { id, .. }) = files::get(fds[place].fd) {
            batch[used] = (id, fds[place].events as u16);
            places[used] = place;
            used += 1;
            if used == batch.len() {
                flush(&batch[..used], &places[..used], fds)?;
                used = 0;
            }
        }
    }
    if used > 0 {
        flush(&batch[..used], &places[..used], fds)?;
    }
    Ok(ready)
}

/// As many as a set of a Linux program has. Programs with smaller sets have smaller numbers.
const FD_SETSIZE: usize = 1024;
const WORD: usize = usize::BITS as usize;

#[repr(C)]
pub struct FdSet {
    bits: [usize; FD_SETSIZE / WORD],
}

impl FdSet {
    fn has(set: *const FdSet, fd: usize) -> bool {
        // SAFETY: callers pass valid sets or null.
        !set.is_null() && unsafe { (*set).bits[fd / WORD] } & (1 << (fd % WORD)) != 0
    }
}

#[repr(C)]
pub struct Timeval {
    seconds: i64,
    /// `long`, as wide as a pointer on both targets.
    micros: isize,
}

/// `select` over `poll`: at most [`FD_SETSIZE`] descriptors.
///
/// # Safety
/// The sets are valid or null; `timeout` is valid or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn select(
    count: c_int,
    read: *mut FdSet,
    write: *mut FdSet,
    error: *mut FdSet,
    timeout: *mut Timeval,
) -> c_int {
    let count = (count.max(0) as usize).min(FD_SETSIZE);
    let mut entries = [const {
        Pollfd {
            fd: -1,
            events: 0,
            revents: 0,
        }
    }; FD_SETSIZE];
    let mut used = 0;
    for fd in 0..count {
        let events = if FdSet::has(read, fd) { POLLIN } else { 0 }
            | if FdSet::has(write, fd) { POLLOUT } else { 0 };
        if events != 0 {
            entries[used] = Pollfd {
                fd: fd as c_int,
                events,
                revents: 0,
            };
            used += 1;
        }
    }
    let ms = if timeout.is_null() {
        -1
    } else {
        // SAFETY: the caller passes a valid `timeval`.
        let timeout = unsafe { &*timeout };
        (timeout.seconds * 1000 + timeout.micros as i64 / 1000).clamp(0, c_int::MAX as i64) as c_int
    };
    // SAFETY: `entries` holds `used` entries.
    let result = unsafe { poll(entries.as_mut_ptr(), used, ms) };
    if result < 0 {
        return result;
    }
    for set in [read, write, error] {
        if !set.is_null() {
            for word in 0..count.div_ceil(WORD) {
                // SAFETY: the caller passes a valid set with room for `count` descriptors.
                unsafe { (*set).bits[word] = 0 };
            }
        }
    }
    let mut ready = 0;
    for entry in &entries[..used] {
        let fd = entry.fd as usize;
        let mut mark = |set: *mut FdSet| {
            // SAFETY: as above.
            unsafe { (*set).bits[fd / WORD] |= 1 << (fd % WORD) };
            ready += 1;
        };
        if !read.is_null()
            && entry.revents & (POLLIN | POLLERR | POLLHUP) != 0
            && entry.events & POLLIN != 0
        {
            mark(read);
        }
        if !write.is_null()
            && entry.revents & (POLLOUT | POLLERR) != 0
            && entry.events & POLLOUT != 0
        {
            mark(write);
        }
    }
    ready
}

// Names.

/// Port of a service name or number.
fn service_port(name: &str) -> Option<u16> {
    if let Ok(port) = name.parse() {
        return Some(port);
    }
    const KNOWN: [(&str, u16); 9] = [
        ("ftp", 21),
        ("ssh", 22),
        ("telnet", 23),
        ("smtp", 25),
        ("domain", 53),
        ("http", 80),
        ("pop3", 110),
        ("imap", 143),
        ("https", 443),
    ];
    KNOWN
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, port)| *port)
}

fn text<'a>(name: *const c_char) -> Option<&'a str> {
    if name.is_null() {
        return None;
    }
    // SAFETY: callers pass C strings.
    unsafe { core::ffi::CStr::from_ptr(name) }.to_str().ok()
}

#[repr(C)]
pub struct Addrinfo {
    flags: c_int,
    family: c_int,
    kind: c_int,
    protocol: c_int,
    address_len: u32,
    address: *mut SockaddrIn,
    canonical: *mut c_char,
    next: *mut Addrinfo,
}

/// One block: `addrinfo`, then `sockaddr_in`.
#[repr(C)]
struct Found {
    info: Addrinfo,
    address: SockaddrIn,
}

const AI_PASSIVE: c_int = 1;
const EAI_NONAME: c_int = -2;
const EAI_AGAIN: c_int = -3;
const EAI_FAIL: c_int = -4;
const EAI_FAMILY: c_int = -6;
const EAI_SOCKTYPE: c_int = -7;
const EAI_SERVICE: c_int = -8;
const EAI_MEMORY: c_int = -10;

/// IPv4 only; one answer per wanted socket kind (TCP and UDP when no kind is given).
///
/// # Safety
/// C strings or null; `hints` valid or null; `result` writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getaddrinfo(
    node: *const c_char,
    service: *const c_char,
    hints: *const Addrinfo,
    result: *mut *mut Addrinfo,
) -> c_int {
    if result.is_null() || (node.is_null() && service.is_null()) {
        return EAI_NONAME;
    }
    // SAFETY: the caller passes valid hints or null.
    let (flags, family, kind, protocol) = match unsafe { hints.as_ref() } {
        Some(hints) => (hints.flags, hints.family, hints.kind, hints.protocol),
        None => (0, 0, 0, 0),
    };
    if family != 0 && family != AF_INET {
        return EAI_FAMILY;
    }
    let port = match text(service) {
        Some(name) => match service_port(name) {
            Some(port) => port,
            None => return EAI_SERVICE,
        },
        None => 0,
    };
    let address = match text(node) {
        Some(name) => match net::resolve(name) {
            Ok(address) => address,
            Err(code::ETIMEDOUT | code::ENETUNREACH) => return EAI_AGAIN,
            Err(code::ENOENT | code::EINVAL) => return EAI_NONAME,
            Err(_) => return EAI_FAIL,
        },
        None if flags & AI_PASSIVE != 0 => [0; 4],
        None => [127, 0, 0, 1],
    };
    let kinds: &[(c_int, c_int)] = match (kind, protocol) {
        (0, IPPROTO_UDP) | (SOCK_DGRAM, _) => &[(SOCK_DGRAM, IPPROTO_UDP)],
        (0, IPPROTO_TCP) | (SOCK_STREAM, _) => &[(SOCK_STREAM, IPPROTO_TCP)],
        (0, _) => &[(SOCK_STREAM, IPPROTO_TCP), (SOCK_DGRAM, IPPROTO_UDP)],
        (SOCK_RAW, _) => &[(SOCK_RAW, protocol)],
        _ => return EAI_SOCKTYPE,
    };
    let mut first: *mut Addrinfo = null_mut();
    for &(kind, protocol) in kinds.iter().rev() {
        let block = malloc(size_of::<Found>()).cast::<Found>();
        if block.is_null() {
            // SAFETY: `first` is a list from here.
            unsafe { freeaddrinfo(first) };
            return EAI_MEMORY;
        }
        // SAFETY: the block has room for a `Found`; the address points into it.
        unsafe {
            block.write(Found {
                info: Addrinfo {
                    flags,
                    family: AF_INET,
                    kind,
                    protocol,
                    address_len: size_of::<SockaddrIn>() as u32,
                    address: null_mut(),
                    canonical: null_mut(),
                    next: first,
                },
                address: SockaddrIn::new(address, port),
            });
            (*block).info.address = &raw mut (*block).address;
        }
        first = block.cast();
    }
    // SAFETY: the caller passes a writable pointer.
    unsafe { result.write(first) };
    0
}

/// # Safety
/// A list from [`getaddrinfo`], or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn freeaddrinfo(mut info: *mut Addrinfo) {
    while !info.is_null() {
        // SAFETY: each entry is one block from `getaddrinfo`.
        let next = unsafe { (*info).next };
        free(info.cast());
        info = next;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn gai_strerror(error: c_int) -> *const c_char {
    let message: &'static [u8] = match error {
        EAI_NONAME => b"Name or service not known\0",
        EAI_AGAIN => b"Temporary failure in name resolution\0",
        EAI_FAMILY => b"Address family not supported\0",
        EAI_SOCKTYPE => b"Socket type not supported\0",
        EAI_SERVICE => b"Service not supported for socket type\0",
        EAI_MEMORY => b"Memory allocation failure\0",
        _ => b"Name resolution failed\0",
    };
    message.as_ptr().cast()
}

/// Writes `text` with its 0 into `out` of `size` bytes. `false` if it does not fit.
///
/// # Safety
/// `out` has `size` writable bytes, or is null.
unsafe fn put_text(text: &[u8], out: *mut c_char, size: usize) -> bool {
    if out.is_null() || text.len() + 1 > size {
        return false;
    }
    // SAFETY: the caller passes `size` bytes.
    unsafe {
        out.cast::<u8>()
            .copy_from_nonoverlapping(text.as_ptr(), text.len());
        out.add(text.len()).write(0);
    }
    true
}

/// Numbers only: there are no reverse lookups.
///
/// # Safety
/// `address` points to `length` bytes; `host` and `service` have their sizes or are null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn getnameinfo(
    address: *const c_void,
    length: u32,
    host: *mut c_char,
    host_size: u32,
    service: *mut c_char,
    service_size: u32,
    _flags: c_int,
) -> c_int {
    // SAFETY: the caller's promise.
    let Ok((ip, port)) = (unsafe { read_address(address, length) }) else {
        return EAI_FAMILY;
    };
    let mut buffer = [0u8; 16];
    let shown = net::format_ip(ip, &mut buffer);
    // SAFETY: the caller's promise.
    if !host.is_null() && !unsafe { put_text(shown.as_bytes(), host, host_size as usize) } {
        return EAI_MEMORY;
    }
    let mut digits = [0u8; 5];
    let mut len = 0;
    let mut rest = port;
    loop {
        digits[len] = b'0' + (rest % 10) as u8;
        len += 1;
        rest /= 10;
        if rest == 0 {
            break;
        }
    }
    digits[..len].reverse();
    // SAFETY: the caller's promise.
    if !service.is_null() && !unsafe { put_text(&digits[..len], service, service_size as usize) } {
        return EAI_MEMORY;
    }
    0
}

#[repr(C)]
pub struct Hostent {
    name: *mut c_char,
    aliases: *mut *mut c_char,
    kind: c_int,
    length: c_int,
    addresses: *mut *mut c_char,
}

struct HostStore {
    entry: Hostent,
    name: [u8; 256],
    address: [u8; 4],
    list: [*mut c_char; 2],
    aliases: [*mut c_char; 1],
}

static HOST: Global<HostStore> = Global::new(HostStore {
    entry: Hostent {
        name: null_mut(),
        aliases: null_mut(),
        kind: 0,
        length: 0,
        addresses: null_mut(),
    },
    name: [0; 256],
    address: [0; 4],
    list: [null_mut(); 2],
    aliases: [null_mut(); 1],
});

#[unsafe(no_mangle)]
pub static mut h_errno: c_int = 0;

/// The answer lives until the next call, as in other C libraries.
#[unsafe(no_mangle)]
pub extern "C" fn gethostbyname(name: *const c_char) -> *mut Hostent {
    let set_error = |error: c_int| {
        // SAFETY: programs have one thread.
        unsafe { h_errno = error };
    };
    let Some(name) = text(name) else {
        set_error(1);
        return null_mut();
    };
    let address = match net::resolve(name) {
        Ok(address) => address,
        Err(code::ETIMEDOUT | code::ENETUNREACH) => {
            set_error(2);
            return null_mut();
        }
        Err(_) => {
            set_error(1);
            return null_mut();
        }
    };
    // SAFETY: programs have one thread, and the answer is only read until the next call.
    let store = unsafe { HOST.get() };
    let len = name.len().min(store.name.len() - 1);
    store.name[..len].copy_from_slice(&name.as_bytes()[..len]);
    store.name[len] = 0;
    store.address = address;
    store.list = [store.address.as_mut_ptr().cast(), null_mut()];
    store.aliases = [null_mut()];
    store.entry = Hostent {
        name: store.name.as_mut_ptr().cast(),
        aliases: store.aliases.as_mut_ptr(),
        kind: AF_INET,
        length: 4,
        addresses: store.list.as_mut_ptr(),
    };
    &raw mut store.entry
}

/// # Safety
/// Nothing is read: there are no reverse lookups.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn gethostbyaddr(
    _address: *const c_void,
    _length: u32,
    _family: c_int,
) -> *mut Hostent {
    // SAFETY: programs have one thread.
    unsafe { h_errno = 1 };
    null_mut()
}

#[unsafe(no_mangle)]
pub extern "C" fn hstrerror(error: c_int) -> *const c_char {
    let message: &'static [u8] = match error {
        1 => b"Unknown host\0",
        2 => b"Host name lookup failure\0",
        _ => b"Unknown resolver error\0",
    };
    message.as_ptr().cast()
}

#[repr(C)]
pub struct Servent {
    name: *mut c_char,
    aliases: *mut *mut c_char,
    port: c_int,
    protocol: *mut c_char,
}

struct ServiceStore {
    entry: Servent,
    name: [u8; 16],
    protocol: [u8; 8],
    aliases: [*mut c_char; 1],
}

static SERVICE: Global<ServiceStore> = Global::new(ServiceStore {
    entry: Servent {
        name: null_mut(),
        aliases: null_mut(),
        port: 0,
        protocol: null_mut(),
    },
    name: [0; 16],
    protocol: [0; 8],
    aliases: [null_mut(); 1],
});

#[unsafe(no_mangle)]
pub extern "C" fn getservbyname(name: *const c_char, protocol: *const c_char) -> *mut Servent {
    let Some(name) = text(name) else {
        return null_mut();
    };
    let Some(port) = service_port(name).filter(|_| name.parse::<u16>().is_err()) else {
        return null_mut();
    };
    let protocol = text(protocol).unwrap_or("tcp");
    // SAFETY: programs have one thread.
    let store = unsafe { SERVICE.get() };
    let (name_len, protocol_len) = (name.len().min(15), protocol.len().min(7));
    store.name[..name_len].copy_from_slice(&name.as_bytes()[..name_len]);
    store.name[name_len] = 0;
    store.protocol[..protocol_len].copy_from_slice(&protocol.as_bytes()[..protocol_len]);
    store.protocol[protocol_len] = 0;
    store.aliases = [null_mut()];
    store.entry = Servent {
        name: store.name.as_mut_ptr().cast(),
        aliases: store.aliases.as_mut_ptr(),
        port: c_int::from(port.to_be()),
        protocol: store.protocol.as_mut_ptr().cast(),
    };
    &raw mut store.entry
}

#[unsafe(no_mangle)]
pub extern "C" fn getservbyport(_port: c_int, _protocol: *const c_char) -> *mut Servent {
    null_mut()
}

// Text forms of addresses.

#[unsafe(no_mangle)]
pub extern "C" fn inet_addr(text_form: *const c_char) -> u32 {
    text(text_form)
        .and_then(net::parse_ip)
        .map_or(u32::MAX, u32::from_ne_bytes)
}

/// # Safety
/// `out` is a writable `in_addr`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn inet_aton(text_form: *const c_char, out: *mut u32) -> c_int {
    match text(text_form).and_then(net::parse_ip) {
        Some(ip) if !out.is_null() => {
            // SAFETY: the caller's promise.
            unsafe { out.write_unaligned(u32::from_ne_bytes(ip)) };
            1
        }
        _ => 0,
    }
}

static NTOA: Global<[u8; 16]> = Global::new([0; 16]);

#[unsafe(no_mangle)]
pub extern "C" fn inet_ntoa(address: u32) -> *mut c_char {
    // SAFETY: programs have one thread; the text lives until the next call.
    let out = unsafe { NTOA.get() };
    let mut buffer = [0u8; 16];
    let len = net::format_ip(address.to_ne_bytes(), &mut buffer).len();
    out[..len].copy_from_slice(&buffer[..len]);
    out[len] = 0;
    out.as_mut_ptr().cast()
}

/// # Safety
/// `out` has room for the address of `family`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn inet_pton(
    family: c_int,
    text_form: *const c_char,
    out: *mut c_void,
) -> c_int {
    if family != AF_INET {
        return fail(code::EAFNOSUPPORT);
    }
    match text(text_form).and_then(net::parse_ip) {
        Some(ip) if !out.is_null() => {
            // SAFETY: the caller passes room for four bytes.
            unsafe { out.cast::<u8>().copy_from_nonoverlapping(ip.as_ptr(), 4) };
            1
        }
        _ => 0,
    }
}

/// # Safety
/// `address` holds an address of `family`; `out` has `size` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn inet_ntop(
    family: c_int,
    address: *const c_void,
    out: *mut c_char,
    size: u32,
) -> *const c_char {
    if family != AF_INET || address.is_null() {
        fail(code::EAFNOSUPPORT);
        return null();
    }
    let mut ip = [0u8; 4];
    // SAFETY: the caller passes four bytes.
    unsafe {
        ip.as_mut_ptr()
            .copy_from_nonoverlapping(address.cast::<u8>(), 4)
    };
    let mut buffer = [0u8; 16];
    let shown = net::format_ip(ip, &mut buffer);
    // SAFETY: the caller passes `size` bytes.
    if unsafe { put_text(shown.as_bytes(), out, size as usize) } {
        out
    } else {
        fail(-28);
        null()
    }
}
