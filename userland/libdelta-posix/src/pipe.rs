//! Client of the pipe server (`svc.pipe`).
//!
//! A few bytes go in the message. More go through shared memory, which the program makes once and
//! then uses for every request (`with_memory`), because making and mapping it takes longer than
//! copying what is in it.

use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use libdelta::delta_abi::{
    IPC_MAX_DATA, IpcMessage, MSG_PIPE_ACCEPT, MSG_PIPE_BIND, MSG_PIPE_CLOSE, MSG_PIPE_CONNECT,
    MSG_PIPE_CREATE, MSG_PIPE_END, MSG_PIPE_GIVE, MSG_PIPE_LISTEN, MSG_PIPE_PEER, MSG_PIPE_POLL,
    MSG_PIPE_READ, MSG_PIPE_RECEIVE, MSG_PIPE_SEND, MSG_PIPE_SHARE, MSG_PIPE_WRITE, PIPE_INLINE,
    PIPE_KEPT, PIPE_NOW, PIPE_PACKETS, PIPE_PART, PIPE_PASS_MAX, PIPE_PEEK, PIPE_POLL_ENTRY,
    PIPE_REPLACE, PIPE_SIZE, PIPE_WHOLE, PipeBlock, SVC_PIPE, errno,
};
use libdelta::{Result, Shm, port_call, service_lookup};

use crate::Global;

/// The port of `svc.pipe` plus one, or 0 before the first request.
static PORT: AtomicUsize = AtomicUsize::new(0);

fn server() -> Result<usize> {
    match PORT.load(Ordering::Relaxed) {
        0 => {
            let port = service_lookup(SVC_PIPE)?;
            PORT.store(port + 1, Ordering::Relaxed);
            Ok(port)
        }
        port => Ok(port - 1),
    }
}

/// Sends a request and waits for the answer, whatever that says.
fn ask(request: &IpcMessage) -> Result<IpcMessage> {
    let answer = port_call(server()?, request);
    if answer.as_ref().is_err_and(|error| *error != errno::EINTR) {
        PORT.store(0, Ordering::Relaxed);
    }
    answer
}

/// An answer that says that the request went well.
fn good(reply: IpcMessage) -> Result<IpcMessage> {
    match reply.flags as i32 as isize {
        status if status < 0 => Err(status),
        _ => Ok(reply),
    }
}

pub fn call(tag: u64, id: u32, data: &[u8]) -> Result<IpcMessage> {
    let mut request = IpcMessage::new(tag);
    request.flags = id;
    request.data[..data.len()].copy_from_slice(data);
    request.len = data.len() as u32;
    good(ask(&request)?)
}

pub fn create() -> Result<u32> {
    call(MSG_PIPE_CREATE, 0, &[]).map(|reply| reply.flags)
}

/// As [`create`], but every message that is written stays apart from the others.
pub fn create_packets() -> Result<u32> {
    call(MSG_PIPE_CREATE, 0, &[PIPE_PACKETS]).map(|reply| reply.flags)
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

/// Writes all of `data`, or what went in before an error.
pub fn write(id: u32, data: &[u8]) -> Result<usize> {
    match data.len() {
        0 => Ok(0),
        1..=IPC_MAX_DATA => call(MSG_PIPE_WRITE, id, data).map(|_| data.len()),
        _ => send_all(id, data, &[], false),
    }
}

/// Some bytes. None at the end.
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

// Shared memory for more than a message holds.

/// Room for data in the memory of a program that never moves more than this at once, and of the
/// others.
const SIZES: [usize; 2] = [PIPE_WHOLE, PIPE_SIZE];
/// What follows the data: descriptors, and the mark for `svc.pipe` ([`PIPE_KEPT`]).
const AFTER: usize = PIPE_PASS_MAX + PIPE_KEPT.len() + size_of::<u32>();

static KEPT: Global<Option<Shm>> = Global::new(None);
/// Whether a request uses `KEPT`.
static BUSY: AtomicBool = AtomicBool::new(false);
/// Whether this program has moved much already, so that `KEPT` is there.
static MOVES_MUCH: AtomicBool = AtomicBool::new(false);

/// In the copy after `fork`, which has neither the shared memory of the original nor its permission to
/// use the port.
pub fn forked() {
    PORT.store(0, Ordering::Relaxed);
    // SAFETY: the copy has one thread, and it is here.
    core::mem::forget(unsafe { KEPT.get() }.take());
    MOVES_MUCH.store(false, Ordering::Relaxed);
    BUSY.store(false, Ordering::Release);
}

/// Memory with room for `len` bytes of data that the program will use for many requests.
fn new_kept(len: usize) -> Result<Shm> {
    let size = SIZES.into_iter().find(|size| *size >= len);
    let mut shm = Shm::new(size.ok_or(errno::EINVAL)? + AFTER)?;
    shm.allow(server()?)?;
    let mark = shm.len() - PIPE_KEPT.len() - size_of::<u32>();
    let (kept, pid) = shm[mark..].split_at_mut(PIPE_KEPT.len());
    kept.copy_from_slice(&PIPE_KEPT);
    pid.copy_from_slice(&(libdelta::getpid() as u32).to_le_bytes());
    Ok(shm)
}

/// Runs `what` with shared memory for `len` bytes of data, and [`PIPE_PASS_MAX`] more. It fails only
/// when its request got no answer.
fn with_memory<T>(len: usize, what: impl FnOnce(&mut Shm) -> Result<T>) -> Result<T> {
    if BUSY.swap(true, Ordering::Acquire) {
        // Another thread waits for its answer, or a signal handler runs on top of a request.
        let mut shm = Shm::new(len + PIPE_PASS_MAX)?;
        shm.allow(server()?)?;
        return what(&mut shm);
    }
    // SAFETY: only the one that has set `BUSY` uses it, and `what` does not come back here.
    let kept = unsafe { KEPT.get() };
    if kept.as_ref().is_none_or(|shm| shm.len() < len + AFTER) {
        *kept = None;
        *kept = new_kept(len).ok();
    }
    let result = match kept {
        Some(shm) => what(shm),
        None => Err(errno::ENOMEM),
    };
    if result.is_err() {
        // A signal has ended the wait, and `svc.pipe` may still write to it.
        *kept = None;
    }
    MOVES_MUCH.store(kept.is_some(), Ordering::Relaxed);
    BUSY.store(false, Ordering::Release);
    result
}

/// Sends a request about `shm`, which `svc.pipe` may use already.
fn ask_with(
    tag: u64,
    id: u32,
    shm: &Shm,
    len: usize,
    extra: usize,
    mode: u32,
) -> Result<IpcMessage> {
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
    ask(&request)
}

/// Memory for one request.
pub fn shared(len: usize) -> Result<Shm> {
    let shm = Shm::new(len)?;
    shm.allow(server()?)?;
    Ok(shm)
}

/// As [`ask_with`], for memory that is used once.
fn call_with(tag: u64, id: u32, shm: &Shm, len: usize, mode: u32) -> Result<IpcMessage> {
    shm.allow(server()?)?;
    good(ask_with(tag, id, shm, len, 0, mode)?)
}

// Sockets of `AF_UNIX`.

/// A request like that of [`ask_with`] without shared memory: `data` goes in the message.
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
        call_with(MSG_PIPE_SEND, id, &shm, part.len(), 0)?;
    }
    Ok(data.len())
}

/// Reads from shared memory at its common place.
pub fn read_memory(id: u32, out: &mut [u8]) -> Result<usize> {
    let mut done = 0;
    for part in out.chunks_mut(PART) {
        let shm = Shm::new(part.len())?;
        let reply = call_with(MSG_PIPE_RECEIVE, id, &shm, part.len(), 0)?;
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
    call_with(tag, 0, &shm, name.len(), mode)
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

/// Whether every message in a pipe stays apart from the others.
pub fn keeps_messages(id: u32) -> bool {
    call(MSG_PIPE_PEER, id, &[]).is_ok_and(|reply| reply.data[8] == PIPE_PACKETS)
}

/// Process and user that write to a pipe.
pub fn peer(id: u32) -> Result<(u32, u32)> {
    let reply = call(MSG_PIPE_PEER, id, &[])?;
    Ok((word(&reply, 0), word(&reply, 4)))
}

/// Writes some of `data`, with the descriptors in `about`. With `now` it does not wait.
pub fn send(id: u32, data: &[u8], about: &[u8], now: bool) -> Result<usize> {
    let mode = u32::from(now) * PIPE_NOW;
    let few = |data: &[u8]| {
        let few = &data[..data.len().min(PIPE_INLINE)];
        let part = u32::from(few.len() < data.len()) * PIPE_PART;
        let reply = call_inline(MSG_PIPE_SEND, id, few, few.len(), mode | part)?;
        Ok(reply.flags as usize)
    };
    if data.len() <= PIPE_INLINE && about.is_empty() {
        return few(data);
    }
    let data = &data[..data.len().min(PIPE_SIZE)];
    let sent = with_memory(data.len(), |shm| {
        shm[..data.len()].copy_from_slice(data);
        shm[data.len()..data.len() + about.len()].copy_from_slice(about);
        ask_with(MSG_PIPE_SEND, id, shm, data.len(), about.len(), mode)
    });
    match sent {
        // There is no shared memory left.
        Err(errno::ENOMEM) if about.is_empty() => few(data),
        sent => Ok(good(sent?)?.flags as usize),
    }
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
    let most = out.len().min(PIPE_SIZE);
    let mode = (u32::from(now) * PIPE_NOW) | (u32::from(peek) * PIPE_PEEK);
    let mut received = Received {
        len: 0,
        about: [0; PIPE_PASS_MAX],
        about_len: 0,
    };
    // Most messages are short, and most programs never need the memory.
    if most <= PIPE_INLINE || !MOVES_MUCH.load(Ordering::Relaxed) {
        match call_inline(MSG_PIPE_RECEIVE, id, &[], most, mode) {
            Ok(reply) => {
                received.len = (reply.flags as usize).min(most).min(PIPE_INLINE);
                out[..received.len].copy_from_slice(&reply.data[4..4 + received.len]);
                return Ok(received);
            }
            Err(errno::EMSGSIZE) => {}
            Err(error) => return Err(error),
        }
    }
    let status = with_memory(most, |shm| {
        let reply = ask_with(MSG_PIPE_RECEIVE, id, shm, most, PIPE_PASS_MAX, mode)?;
        Ok(good(reply).map(|reply| {
            received.len = (reply.flags as usize).min(most);
            received.about_len = (word(&reply, 0) as usize).min(PIPE_PASS_MAX);
            out[..received.len].copy_from_slice(&shm[..received.len]);
            let about = &shm[most..most + received.about_len];
            received.about[..received.about_len].copy_from_slice(about);
        }))
    });
    match status {
        // There is no shared memory left.
        Err(errno::ENOMEM) if !peek => {
            let few = most.min(PIPE_INLINE);
            let part = u32::from(few < most) * PIPE_PART;
            let reply = call_inline(MSG_PIPE_RECEIVE, id, &[], few, mode | part)?;
            received.len = (reply.flags as usize).min(few);
            out[..received.len].copy_from_slice(&reply.data[4..4 + received.len]);
        }
        status => status??,
    }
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
    let reply = ask(&request)?;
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
