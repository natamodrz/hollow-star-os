//! Client of the pipe server (`svc.pipe`).

use libdelta::delta_abi::{
    IPC_MAX_DATA, IpcMessage, MSG_PIPE_ACCEPT, MSG_PIPE_BIND, MSG_PIPE_CLOSE, MSG_PIPE_CONNECT,
    MSG_PIPE_CREATE, MSG_PIPE_END, MSG_PIPE_GIVE, MSG_PIPE_LISTEN, MSG_PIPE_PEER, MSG_PIPE_POLL,
    MSG_PIPE_READ, MSG_PIPE_RECEIVE, MSG_PIPE_SEND, MSG_PIPE_SHARE, MSG_PIPE_WRITE, PIPE_INLINE,
    PIPE_NOW, PIPE_PASS_MAX, PIPE_PEEK, PIPE_POLL_ENTRY, PIPE_REPLACE, PipeBlock, SVC_PIPE, errno,
};
use libdelta::{Result, Shm, port_call, service_lookup};

pub fn call(tag: u64, id: u32, data: &[u8]) -> Result<IpcMessage> {
    let mut request = IpcMessage::new(tag);
    request.flags = id;
    request.data[..data.len()].copy_from_slice(data);
    request.len = data.len() as u32;
    let reply = port_call(service_lookup(SVC_PIPE)?, &request)?;
    match reply.flags as i32 as isize {
        status if status < 0 => Err(status),
        _ => Ok(reply),
    }
}

pub fn create() -> Result<u32> {
    call(MSG_PIPE_CREATE, 0, &[]).map(|reply| reply.flags)
}

pub fn share(id: u32, write: bool) {
    let _ = call(MSG_PIPE_SHARE, id, &[u8::from(write)]);
}

/// One end of this program belongs to the process `pid`, which it has started.
pub fn give(id: u32, write: bool, pid: usize) {
    let [a, b, c, d] = (pid as u32).to_le_bytes();
    let _ = call(MSG_PIPE_GIVE, id, &[u8::from(write), a, b, c, d]);
}

pub fn close(id: u32, write: bool) {
    let _ = call(MSG_PIPE_CLOSE, id, &[u8::from(write)]);
}

pub fn write(id: u32, data: &[u8]) -> Result<usize> {
    for part in data.chunks(IPC_MAX_DATA) {
        call(MSG_PIPE_WRITE, id, part)?;
    }
    Ok(data.len())
}

/// Some bytes, at most [`IPC_MAX_DATA`]. None at the end.
pub fn read(id: u32, out: &mut [u8]) -> Result<usize> {
    if out.is_empty() {
        return Err(errno::EINVAL);
    }
    let most = out.len().min(IPC_MAX_DATA) as u8;
    let reply = call(MSG_PIPE_READ, id, &[most])?;
    let len = (reply.len as usize).min(out.len());
    out[..len].copy_from_slice(&reply.data[..len]);
    Ok(len)
}

// Sockets of `AF_UNIX`.

/// Sends a request about `shm`.
fn call_with(
    tag: u64,
    id: u32,
    shm: &Shm,
    len: usize,
    extra: usize,
    mode: u32,
) -> Result<IpcMessage> {
    let port = service_lookup(SVC_PIPE)?;
    shm.allow(port)?;
    let mut request = IpcMessage::new(tag);
    request.flags = id;
    let block = PipeBlock {
        shm: shm.id() as u64,
        len: len as u32,
        extra: extra as u32,
        mode,
    };
    block.write(&mut request.data);
    request.len = PipeBlock::SIZE as u32;
    let reply = port_call(port, &request)?;
    match reply.flags as i32 as isize {
        status if status < 0 => Err(status),
        _ => Ok(reply),
    }
}

/// As [`call_with`] without shared memory: `data` goes in the message.
fn call_inline(tag: u64, id: u32, data: &[u8], len: usize, mode: u32) -> Result<IpcMessage> {
    let mut request = [0; IPC_MAX_DATA];
    let block = PipeBlock {
        shm: 0,
        len: len as u32,
        extra: 0,
        mode,
    };
    block.write(&mut request);
    let end = PipeBlock::SIZE + data.len();
    request[PipeBlock::SIZE..end].copy_from_slice(data);
    call(tag, id, &request[..end])
}

pub fn word(reply: &IpcMessage, at: usize) -> u32 {
    let data = &reply.data;
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

pub fn long(reply: &IpcMessage, at: usize) -> u64 {
    u64::from(word(reply, at)) | (u64::from(word(reply, at + 4)) << 32)
}

/// Most bytes of shared memory that are read or written at once.
const PART: usize = 256 * 1024;

/// Writes to shared memory at its common place.
pub fn write_memory(id: u32, data: &[u8]) -> Result<usize> {
    for part in data.chunks(PART) {
        let mut shm = Shm::new(part.len())?;
        shm[..part.len()].copy_from_slice(part);
        call_with(MSG_PIPE_SEND, id, &shm, part.len(), 0, 0)?;
    }
    Ok(data.len())
}

/// Reads from shared memory at its common place.
pub fn read_memory(id: u32, out: &mut [u8]) -> Result<usize> {
    let mut done = 0;
    for part in out.chunks_mut(PART) {
        let shm = Shm::new(part.len())?;
        let reply = call_with(MSG_PIPE_RECEIVE, id, &shm, part.len(), 0, 0)?;
        let count = (reply.flags as usize).min(part.len());
        part[..count].copy_from_slice(&shm[..count]);
        done += count;
        if count < part.len() {
            break;
        }
    }
    Ok(done)
}

fn with_name(tag: u64, name: &[u8], mode: u32) -> Result<IpcMessage> {
    let mut shm = Shm::new(name.len())?;
    shm[..name.len()].copy_from_slice(name);
    call_with(tag, 0, &shm, name.len(), 0, mode)
}

/// A socket with a name that can listen.
pub fn bind(name: &[u8], replace: bool) -> Result<u32> {
    let mode = if replace { PIPE_REPLACE } else { 0 };
    with_name(MSG_PIPE_BIND, name, mode).map(|reply| reply.flags)
}

pub fn listen(id: u32, backlog: u8) -> Result<()> {
    call(MSG_PIPE_LISTEN, id, &[backlog]).map(drop)
}

/// The pipe to read and the pipe to write.
pub fn connect(name: &[u8], now: bool) -> Result<(u32, u32)> {
    let reply = with_name(MSG_PIPE_CONNECT, name, u32::from(now) * PIPE_NOW)?;
    Ok((word(&reply, 0), word(&reply, 4)))
}

/// As [`connect`].
pub fn accept(id: u32, now: bool) -> Result<(u32, u32)> {
    let reply = call(MSG_PIPE_ACCEPT, id, &[u8::from(now) * PIPE_NOW as u8])?;
    Ok((word(&reply, 0), word(&reply, 4)))
}

/// Nothing more is written.
pub fn end(id: u32) -> Result<()> {
    call(MSG_PIPE_END, id, &[]).map(drop)
}

/// Process and user that write to a pipe.
pub fn peer(id: u32) -> Result<(u32, u32)> {
    let reply = call(MSG_PIPE_PEER, id, &[])?;
    Ok((word(&reply, 0), word(&reply, 4)))
}

/// Most bytes of one request with shared memory.
const BLOCK: usize = 4096;

/// Writes some of `data`, with the descriptors in `about`. With `now` it does not wait.
pub fn send(id: u32, data: &[u8], about: &[u8], now: bool) -> Result<usize> {
    let data = &data[..data.len().min(BLOCK)];
    if data.len() <= PIPE_INLINE && about.is_empty() {
        let mode = u32::from(now) * PIPE_NOW;
        let reply = call_inline(MSG_PIPE_SEND, id, data, data.len(), mode)?;
        return Ok(reply.flags as usize);
    }
    let mut shm = Shm::new(data.len() + about.len())?;
    shm[..data.len()].copy_from_slice(data);
    shm[data.len()..data.len() + about.len()].copy_from_slice(about);
    let mode = u32::from(now) * PIPE_NOW;
    let reply = call_with(MSG_PIPE_SEND, id, &shm, data.len(), about.len(), mode)?;
    Ok(reply.flags as usize)
}

/// Writes all of `data`, or with `now` what fits.
pub fn send_all(id: u32, data: &[u8], about: &[u8], now: bool) -> Result<usize> {
    let mut sent = 0;
    while sent < data.len() {
        let about = if sent == 0 { about } else { &[] };
        match send(id, &data[sent..], about, now) {
            Ok(count) => sent += count,
            Err(_) if sent > 0 => break,
            Err(error) => return Err(error),
        }
    }
    Ok(sent)
}

/// What [`receive`] got.
pub struct Received {
    pub len: usize,
    about: [u8; PIPE_PASS_MAX],
    about_len: usize,
}

impl Received {
    /// The descriptors that came with it.
    pub fn about(&self) -> &str {
        core::str::from_utf8(&self.about[..self.about_len]).unwrap_or("")
    }
}

/// Reads some bytes. With `now` it does not wait, and with `peek` they stay in the pipe.
pub fn receive(id: u32, out: &mut [u8], now: bool, peek: bool) -> Result<Received> {
    let most = out.len().min(BLOCK);
    let mode = (u32::from(now) * PIPE_NOW) | (u32::from(peek) * PIPE_PEEK);
    // Most messages are short, and memory that comes and goes takes longer than all the rest.
    match call_inline(MSG_PIPE_RECEIVE, id, &[], most, mode) {
        Ok(reply) => {
            let len = (reply.flags as usize).min(most).min(PIPE_INLINE);
            out[..len].copy_from_slice(&reply.data[4..4 + len]);
            return Ok(Received {
                len,
                about: [0; PIPE_PASS_MAX],
                about_len: 0,
            });
        }
        Err(errno::EMSGSIZE) => {}
        Err(error) => return Err(error),
    }
    let shm = Shm::new(most + PIPE_PASS_MAX)?;
    let reply = call_with(MSG_PIPE_RECEIVE, id, &shm, most, PIPE_PASS_MAX, mode)?;
    let mut received = Received {
        len: (reply.flags as usize).min(most),
        about: [0; PIPE_PASS_MAX],
        about_len: (word(&reply, 0) as usize).min(PIPE_PASS_MAX),
    };
    out[..received.len].copy_from_slice(&shm[..received.len]);
    received
        .about
        .copy_from_slice(&shm[most..most + PIPE_PASS_MAX]);
    Ok(received)
}

/// What to wait for: the pipe to read or a listening socket, the pipe to write, and the events.
#[derive(Clone, Copy)]
pub struct Wanted {
    pub read: Option<u32>,
    pub write: Option<u32>,
    pub events: u8,
}

/// Waits at most `ms` milliseconds, or one second, until one of up to [`PIPE_POLL_MOST`] is
/// ready. Writes the events of each to `ready`, with a number that changes when something new
/// arrives, and returns how many have some.
pub fn poll(wanted: &[Wanted], ready: &mut [(u8, u32)], ms: u32) -> Result<usize> {
    let mut request = IpcMessage::new(MSG_PIPE_POLL);
    request.data[..4].copy_from_slice(&ms.to_le_bytes());
    let places = request.data[4..].as_chunks_mut::<PIPE_POLL_ENTRY>().0;
    for (place, wanted) in places.iter_mut().zip(wanted) {
        let number = |id: Option<u32>| id.map_or(0xFFFF, |id| id as u16).to_le_bytes();
        place[..2].copy_from_slice(&number(wanted.read));
        place[2..4].copy_from_slice(&number(wanted.write));
        place[4] = wanted.events;
    }
    request.len = (4 + wanted.len() * PIPE_POLL_ENTRY) as u32;
    let reply = port_call(service_lookup(SVC_PIPE)?, &request)?;
    match reply.flags as i32 as isize {
        status if status < 0 => Err(status),
        count => {
            let answers = reply.data.as_chunks::<PIPE_POLL_ENTRY>().0;
            for (place, [events, arrived @ ..]) in ready.iter_mut().zip(answers) {
                *place = match count {
                    0 => (0, 0),
                    _ => (*events, u32::from_le_bytes(*arrived)),
                };
            }
            Ok(count as usize)
        }
    }
}
