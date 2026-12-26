//! Network sockets of `svc.net` (Standard edition): TCP, UDP and ping, names through DNS, and
//! HTTP downloads.
//!
//! ```ignore
//! let address = net::resolve("example.org")?;
//! let socket = net::Socket::tcp()?;
//! socket.connect(address, 80)?;
//! socket.send_all(b"GET / HTTP/1.0\r\n\r\n")?;
//! ```

use core::sync::atomic::{AtomicUsize, Ordering};

use delta_abi::{
    IpcMessage, MSG_NET_ACCEPT, MSG_NET_BIND, MSG_NET_CLOSE, MSG_NET_CONNECT, MSG_NET_LISTEN,
    MSG_NET_NAME, MSG_NET_POLL, MSG_NET_RECV, MSG_NET_SEND, MSG_NET_SHARE, MSG_NET_SHUTDOWN,
    MSG_NET_SOCKET, MSG_NET_STATUS, NET_ICMP, NET_INLINE, NET_NONBLOCK, NET_POLL_MOST,
    NET_REPLY_INLINE, NET_TCP, NET_UDP, NetReply, NetRequest, NetStatus, SVC_NET, dns, errno,
    pack_msg, unpack_msg,
};

use crate::fs::NewFile;
use crate::{Result, Shm, port_call, service_lookup, sleep, uptime_ms};

pub type Ip = [u8; 4];

/// Most bytes in one request through shared memory.
const CHUNK: usize = 64 * 1024;

static PORT: AtomicUsize = AtomicUsize::new(0);

fn server() -> Result<usize> {
    match PORT.load(Ordering::Relaxed) {
        0 => {
            let port = service_lookup(SVC_NET).map_err(|_| errno::ENETUNREACH)?;
            PORT.store(port + 1, Ordering::Relaxed);
            Ok(port)
        }
        port => Ok(port - 1),
    }
}

/// Forgets the port of `svc.net`, after `fork`.
pub fn forget_server() {
    PORT.store(0, Ordering::Relaxed);
}

/// Sends one request to `svc.net`. Errors of the server come back as `Err`.
pub fn request(tag: u64, request: &NetRequest) -> Result<NetReply> {
    let reply = port_call(server()?, &pack_msg(tag, request))?;
    let reply: NetReply = unpack_msg(&reply).ok_or(errno::EIO)?;
    if reply.result < 0 {
        return Err(reply.result as isize);
    }
    Ok(reply)
}

/// The card, cable and addresses.
pub fn status() -> Result<NetStatus> {
    let reply = port_call(server()?, &IpcMessage::new(MSG_NET_STATUS))?;
    unpack_msg(&reply).ok_or(errno::EIO)
}

/// Waits at most `ms` for an address from DHCP.
pub fn wait_for_address(ms: u64) -> Result<NetStatus> {
    let end = uptime_ms() + ms;
    loop {
        let status = status()?;
        if status.address != [0; 4] {
            return Ok(status);
        }
        if uptime_ms() >= end {
            return Err(errno::ENETUNREACH);
        }
        sleep(100);
    }
}

/// `a.b.c.d` as an address.
pub fn parse_ip(text: &str) -> Option<Ip> {
    let mut parts = text.split('.');
    let mut ip = [0; 4];
    for byte in &mut ip {
        let part = parts.next()?;
        if part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *byte = part.parse().ok()?;
    }
    parts.next().is_none().then_some(ip)
}

/// Writes `a.b.c.d` into `out`.
pub fn format_ip(ip: Ip, out: &mut [u8; 16]) -> &str {
    let mut len = 0;
    for (i, byte) in ip.iter().enumerate() {
        if i > 0 {
            out[len] = b'.';
            len += 1;
        }
        let digits = [byte / 100, byte / 10 % 10, byte % 10];
        let skip = if *byte >= 100 {
            0
        } else if *byte >= 10 {
            1
        } else {
            2
        };
        for digit in &digits[skip..] {
            out[len] = b'0' + digit;
            len += 1;
        }
    }
    core::str::from_utf8(&out[..len]).unwrap_or("")
}

/// The address of a computer: numbers, `localhost`, or a name asked from the DNS server.
pub fn resolve(name: &str) -> Result<Ip> {
    if let Some(ip) = parse_ip(name) {
        return Ok(ip);
    }
    if name.eq_ignore_ascii_case("localhost") {
        return Ok([127, 0, 0, 1]);
    }
    let server = wait_for_address(5000)?.dns;
    if server == [0; 4] {
        return Err(errno::ENETUNREACH);
    }
    let mut question = [0; 300];
    let id = (uptime_ms() as u16) ^ 0x5A5A;
    let len = dns::question(id, name, &mut question).ok_or(errno::EINVAL)?;
    let socket = Socket::udp()?;
    let mut answer = [0; 512];
    for _ in 0..3 {
        socket.send_to(&question[..len], server, 53)?;
        let end = uptime_ms() + 2000;
        while let Some(ms) = end.checked_sub(uptime_ms()).filter(|ms| *ms > 0) {
            let Ok((count, from, _)) = socket.recv_from_timeout(&mut answer, ms) else {
                break;
            };
            if from != server {
                continue;
            }
            match dns::answer(id, &answer[..count]) {
                Ok(ip) => return Ok(ip),
                Err(dns::Failure::Foreign) => continue,
                Err(_) => return Err(errno::ENOENT),
            }
        }
    }
    Err(errno::ETIMEDOUT)
}

/// A socket of `svc.net`, closed when dropped.
pub struct Socket {
    id: u32,
}

impl Socket {
    fn open(kind: u32) -> Result<Self> {
        let reply = request(
            MSG_NET_SOCKET,
            &NetRequest {
                len: kind,
                ..NetRequest::default()
            },
        )?;
        Ok(Self {
            id: reply.result as u32,
        })
    }

    pub fn tcp() -> Result<Self> {
        Self::open(NET_TCP)
    }

    pub fn udp() -> Result<Self> {
        Self::open(NET_UDP)
    }

    /// Echo requests and replies (ping): datagrams are whole ICMP messages.
    pub fn icmp() -> Result<Self> {
        Self::open(NET_ICMP)
    }

    /// A socket number from [`Socket::into_raw`]; this value closes it.
    pub fn from_raw(id: u32) -> Self {
        Self { id }
    }

    /// The number of the socket, which stays open.
    pub fn into_raw(self) -> u32 {
        let id = self.id;
        core::mem::forget(self);
        id
    }

    pub fn raw(&self) -> u32 {
        self.id
    }

    fn ask(&self, tag: u64, address: Ip, port: u16, len: u32, flags: u32) -> Result<NetReply> {
        request(
            tag,
            &NetRequest {
                socket: self.id,
                flags,
                address,
                port,
                len,
                ..NetRequest::default()
            },
        )
    }

    pub fn bind(&self, address: Ip, port: u16) -> Result<()> {
        self.ask(MSG_NET_BIND, address, port, 0, 0).map(drop)
    }

    /// Connects, and waits until TCP has opened the connection.
    pub fn connect(&self, address: Ip, port: u16) -> Result<()> {
        self.ask(MSG_NET_CONNECT, address, port, 0, 0).map(drop)
    }

    pub fn listen(&self, backlog: u32) -> Result<()> {
        self.ask(MSG_NET_LISTEN, [0; 4], 0, backlog, 0).map(drop)
    }

    /// Waits for a connection: the new socket and the other side.
    pub fn accept(&self) -> Result<(Socket, Ip, u16)> {
        let reply = self.ask(MSG_NET_ACCEPT, [0; 4], 0, 0, 0)?;
        let socket = Socket {
            id: reply.result as u32,
        };
        Ok((socket, reply.address, reply.port))
    }

    /// Sends some of `data`, waiting for room: how much was sent.
    pub fn send(&self, data: &[u8]) -> Result<usize> {
        send_raw(self.id, data, [0; 4], 0, 0, 0)
    }

    pub fn send_all(&self, mut data: &[u8]) -> Result<()> {
        while !data.is_empty() {
            let count = self.send(data)?;
            data = &data[count..];
        }
        Ok(())
    }

    pub fn send_to(&self, data: &[u8], address: Ip, port: u16) -> Result<usize> {
        send_raw(self.id, data, address, port, 0, 0)
    }

    /// Waits for data: the count, 0 at the end of a TCP stream.
    pub fn recv(&self, out: &mut [u8]) -> Result<usize> {
        recv_raw(self.id, out, 0, 0).map(|(count, ..)| count)
    }

    /// Like [`Socket::recv`], but `EAGAIN` after `ms` milliseconds.
    pub fn recv_timeout(&self, out: &mut [u8], ms: u64) -> Result<usize> {
        recv_raw(self.id, out, 0, ms.max(1) as u32).map(|(count, ..)| count)
    }

    pub fn recv_from(&self, out: &mut [u8]) -> Result<(usize, Ip, u16)> {
        recv_raw(self.id, out, 0, 0)
    }

    pub fn recv_from_timeout(&self, out: &mut [u8], ms: u64) -> Result<(usize, Ip, u16)> {
        recv_raw(self.id, out, 0, ms.max(1) as u32)
    }

    /// 0 = no more receiving, 1 = no more sending, 2 = both.
    pub fn shutdown(&self, how: u32) -> Result<()> {
        self.ask(MSG_NET_SHUTDOWN, [0; 4], 0, how, 0).map(drop)
    }

    /// Our address and port.
    pub fn local(&self) -> Result<(Ip, u16)> {
        let reply = name(self.id, false)?;
        Ok((reply.address, reply.port))
    }

    /// The other side's address and port.
    pub fn peer(&self) -> Result<(Ip, u16)> {
        let reply = name(self.id, false)?;
        let inline = reply.inline;
        let port = u16::from_le_bytes([inline[4], inline[5]]);
        Ok(([inline[0], inline[1], inline[2], inline[3]], port))
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = close(self.id);
    }
}

/// Sends from `data` (datagrams to `address`:`port`, unless 0) with `NET_*` `flags`.
pub fn send_raw(
    socket: u32,
    data: &[u8],
    address: Ip,
    port: u16,
    flags: u32,
    timeout_ms: u32,
) -> Result<usize> {
    let mut ask = NetRequest {
        socket,
        flags,
        address,
        port,
        timeout_ms,
        ..NetRequest::default()
    };
    let len = data.len().min(CHUNK);
    ask.len = len as u32;
    let _shared;
    if len <= NET_INLINE {
        ask.inline[..len].copy_from_slice(&data[..len]);
    } else {
        let mut shared = Shm::new(len)?;
        shared[..len].copy_from_slice(&data[..len]);
        shared.allow(server()?)?;
        ask.shm = shared.id() as u64;
        _shared = shared;
    }
    request(MSG_NET_SEND, &ask).map(|reply| reply.result as usize)
}

/// Receives into `out`: the count, sender and port.
pub fn recv_raw(
    socket: u32,
    out: &mut [u8],
    flags: u32,
    timeout_ms: u32,
) -> Result<(usize, Ip, u16)> {
    let len = out.len().min(CHUNK);
    let mut ask = NetRequest {
        socket,
        flags,
        len: len as u32,
        timeout_ms,
        ..NetRequest::default()
    };
    if len <= NET_REPLY_INLINE {
        let reply = request(MSG_NET_RECV, &ask)?;
        let count = (reply.result as usize).min(len);
        out[..count].copy_from_slice(&reply.inline[..count]);
        return Ok((count, reply.address, reply.port));
    }
    let shared = Shm::new(len)?;
    shared.allow(server()?)?;
    ask.shm = shared.id() as u64;
    let reply = request(MSG_NET_RECV, &ask)?;
    let count = (reply.result as usize).min(len);
    out[..count].copy_from_slice(&shared[..count]);
    Ok((count, reply.address, reply.port))
}

/// Connects with `NET_*` `flags` (`NET_NONBLOCK` answers `EINPROGRESS`).
pub fn connect_raw(socket: u32, address: Ip, port: u16, flags: u32) -> Result<()> {
    let ask = NetRequest {
        socket,
        flags,
        address,
        port,
        ..NetRequest::default()
    };
    request(MSG_NET_CONNECT, &ask).map(drop)
}

/// Gives a socket its address and port, by number.
pub fn bind_raw(socket: u32, address: Ip, port: u16) -> Result<()> {
    let ask = NetRequest {
        socket,
        address,
        port,
        ..NetRequest::default()
    };
    request(MSG_NET_BIND, &ask).map(drop)
}

pub fn listen_raw(socket: u32, backlog: u32) -> Result<()> {
    let ask = NetRequest {
        socket,
        len: backlog,
        ..NetRequest::default()
    };
    request(MSG_NET_LISTEN, &ask).map(drop)
}

pub fn shutdown_raw(socket: u32, how: u32) -> Result<()> {
    let ask = NetRequest {
        socket,
        len: how,
        ..NetRequest::default()
    };
    request(MSG_NET_SHUTDOWN, &ask).map(drop)
}

/// Takes a connection with `NET_*` `flags`.
pub fn accept_raw(socket: u32, flags: u32) -> Result<(u32, Ip, u16)> {
    let ask = NetRequest {
        socket,
        flags,
        ..NetRequest::default()
    };
    let reply = request(MSG_NET_ACCEPT, &ask)?;
    Ok((reply.result as u32, reply.address, reply.port))
}

/// Names of a socket; with `take_error`, `result` is its pending error as a positive number
/// (`SO_ERROR`), taken.
pub fn name(socket: u32, take_error: bool) -> Result<NetReply> {
    let ask = NetRequest {
        socket,
        flags: u32::from(take_error),
        ..NetRequest::default()
    };
    request(MSG_NET_NAME, &ask)
}

pub fn close(socket: u32) -> Result<()> {
    request(
        MSG_NET_CLOSE,
        &NetRequest {
            socket,
            ..NetRequest::default()
        },
    )
    .map(drop)
}

/// One more program uses the socket (before `fork`); each needs its own [`close`].
pub fn share(socket: u32) -> Result<()> {
    request(
        MSG_NET_SHARE,
        &NetRequest {
            socket,
            ..NetRequest::default()
        },
    )
    .map(drop)
}

/// Waits until one of the sockets is ready for its `events` (`poll.h` values), at most `ms`
/// milliseconds (`None` = no limit). Writes what each is ready for and returns how many are.
pub fn poll(sockets: &[(u32, u16)], ready: &mut [u16], ms: Option<u64>) -> Result<usize> {
    let mut ask = NetRequest::default();
    let count = sockets.len().min(NET_POLL_MOST);
    ask.len = count as u32;
    match ms {
        Some(0) => ask.flags = NET_NONBLOCK,
        Some(ms) => ask.timeout_ms = ms.min(u64::from(u32::MAX)) as u32,
        None => {}
    }
    for (i, (socket, events)) in sockets[..count].iter().enumerate() {
        ask.inline[i * 8..i * 8 + 4].copy_from_slice(&socket.to_le_bytes());
        ask.inline[i * 8 + 4..i * 8 + 6].copy_from_slice(&events.to_le_bytes());
    }
    let reply = match request(MSG_NET_POLL, &ask) {
        Err(errno::EAGAIN) => NetReply::default(),
        reply => reply?,
    };
    for (i, out) in ready.iter_mut().enumerate().take(count) {
        *out = u16::from_le_bytes([reply.inline[i * 2], reply.inline[i * 2 + 1]]);
    }
    Ok(reply.result as usize)
}

/// Sends an echo request (ping) to `address` and waits at most `ms` for the reply. Returns the
/// time in milliseconds.
pub fn ping(socket: &Socket, address: Ip, sequence: u16, ms: u64) -> Result<u64> {
    let mut message = [0u8; 40];
    message[0] = 8;
    message[6..8].copy_from_slice(&sequence.to_be_bytes());
    for (i, byte) in message[8..].iter_mut().enumerate() {
        *byte = b'a' + (i % 26) as u8;
    }
    let start = uptime_ms();
    socket.send_to(&message, address, 0)?;
    let mut reply = [0u8; 64];
    loop {
        let left = (start + ms).saturating_sub(uptime_ms());
        if left == 0 {
            return Err(errno::ETIMEDOUT);
        }
        let (count, from, _) = match socket.recv_from_timeout(&mut reply, left) {
            Err(errno::EAGAIN) => return Err(errno::ETIMEDOUT),
            result => result?,
        };
        if from == address && count >= 8 && reply[0] == 0 && reply[6..8] == message[6..8] {
            return Ok(uptime_ms() - start);
        }
    }
}

/// Parts of `http://host[:port]/path`.
pub fn split_url(url: &str) -> Result<(&str, u16, &str)> {
    let rest = url.strip_prefix("http://").ok_or(errno::EINVAL)?;
    let (host_port, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let path = if path.is_empty() { "/" } else { path };
    match host_port.rsplit_once(':') {
        Some((host, port)) => Ok((host, port.parse().map_err(|_| errno::EINVAL)?, path)),
        None => Ok((host_port, 80, path)),
    }
}

/// What `Content-Length` says. Fails with `EFBIG` for more than a 32-bit computer can count.
pub fn body_length(value: &str) -> Result<usize> {
    const TOO_LARGE: isize = -27;
    let length: u64 = value.trim().parse().map_err(|_| errno::EIO)?;
    length.try_into().map_err(|_| TOO_LARGE)
}

/// Downloads `url` over HTTP/1.0 and gives the body to `keep` in parts, with the length that the
/// server announced, if any. Returns the length of the body. Only status 200 counts as success.
pub fn http_get(
    url: &str,
    mut keep: impl FnMut(Option<usize>, &[u8]) -> Result<()>,
) -> Result<usize> {
    let (host, port, path) = split_url(url)?;
    let address = resolve(host)?;
    let socket = Socket::tcp()?;
    socket.connect(address, port)?;
    let mut ask = [0u8; 600];
    let mut len = 0;
    for part in [
        "GET ",
        path,
        " HTTP/1.0\r\nHost: ",
        host,
        "\r\nUser-Agent: HollowStarOS\r\nConnection: close\r\n\r\n",
    ] {
        let place = ask.get_mut(len..len + part.len()).ok_or(errno::EINVAL)?;
        place.copy_from_slice(part.as_bytes());
        len += part.len();
    }
    socket.send_all(&ask[..len])?;
    let mut head = [0u8; 4096];
    let mut head_len = 0;
    let body_start = loop {
        let count = socket.recv_timeout(&mut head[head_len..], 15_000)?;
        if count == 0 {
            return Err(errno::ECONNRESET);
        }
        head_len += count;
        if let Some(end) = head[..head_len].windows(4).position(|w| w == b"\r\n\r\n") {
            break end + 4;
        }
        if head_len == head.len() {
            return Err(errno::EIO);
        }
    };
    let text = core::str::from_utf8(&head[..body_start]).map_err(|_| errno::EIO)?;
    let status = text.split(' ').nth(1).and_then(|s| s.parse::<u16>().ok());
    if status != Some(200) {
        return Err(errno::ENOENT);
    }
    let length = text.lines().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("content-length")
            .then(|| body_length(value))
    });
    let length = length.transpose()?;
    let mut total = head_len - body_start;
    keep(length, &head[body_start..head_len])?;
    let mut part = [0u8; 8192];
    while length.is_none_or(|length| total < length) {
        let count = socket.recv_timeout(&mut part, 15_000)?;
        if count == 0 {
            break;
        }
        keep(length, &part[..count])?;
        total += count;
    }
    if length.is_some_and(|length| total < length) {
        return Err(errno::ECONNRESET);
    }
    Ok(total)
}

/// Downloads `url` into the file `path` and returns its size. The file may be larger than the memory.
pub fn download(url: &str, path: &str) -> Result<usize> {
    let mut file = None;
    let size = http_get(url, |length, part| {
        let file = match &mut file {
            Some(file) => file,
            none => none.insert(NewFile::new(path, length.map(|length| length as u64))?),
        };
        file.write(part)
    })?;
    if let Some(file) = file {
        file.finish()?;
    }
    Ok(size)
}
