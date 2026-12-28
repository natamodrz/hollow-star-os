//! Pipes and sockets of `AF_UNIX` between programs in C (`svc.pipe`). Each pipe keeps up to 64 KiB
//! (`buffer.rs`), and a connection of sockets is two pipes. It also has the memory that programs
//! share (`memory.rs`) and the numbers of `eventfd` and `timerfd` (`counter.rs`). Readers of an empty
//! pipe, writers of a full one and those that wait for a connection get their answer later, when there
//! is something to do.

#![no_std]
#![no_main]

use core::cell::UnsafeCell;

use libdelta::delta_abi::{
    COUNTER_NOTIFY, COUNTER_TIMER, IPC_MAX_DATA, IpcMessage, MEMORY_CREATE, MEMORY_EMPTY,
    MEMORY_NEW, MEMORY_SEALABLE, MSG_COUNTER_ADD, MSG_COUNTER_NEW, MSG_COUNTER_TELL,
    MSG_COUNTER_TIMER, MSG_MEMORY_MAP, MSG_MEMORY_OPEN, MSG_MEMORY_SEAL, MSG_MEMORY_SEEK,
    MSG_MEMORY_SIZE, MSG_MEMORY_UNLINK, MSG_MEMORY_UNMAP, MSG_PIPE_ACCEPT, MSG_PIPE_BIND,
    MSG_PIPE_CLOSE, MSG_PIPE_CONNECT, MSG_PIPE_CREATE, MSG_PIPE_END, MSG_PIPE_GIVE,
    MSG_PIPE_LISTEN, MSG_PIPE_PEER, MSG_PIPE_POLL, MSG_PIPE_PTY, MSG_PIPE_READ, MSG_PIPE_RECEIVE,
    MSG_PIPE_SEND, MSG_PIPE_SHARE, MSG_PIPE_WRITE, MSG_SYSV_CANCEL, MSG_SYSV_GET, MSG_SYSV_RECEIVE,
    MSG_SYSV_SEND, PIPE_COUNTER, PIPE_INLINE, PIPE_LISTENER, PIPE_MEMORY, PIPE_NOTIFY, PIPE_NOW,
    PIPE_PACKETS, PIPE_PART, PIPE_PASS_MAX, PIPE_PEEK, PIPE_POLL_ENTRY, PIPE_POLL_MOST,
    PIPE_POLL_MS, PIPE_REPLACE, PIPE_SIZE, PIPE_WHOLE, PTY_GROUP, PTY_NEW, PTY_SIZE, PipeBlock,
    SVC_PIPE, errno,
};
use libdelta::{
    net, port_create, port_recv_timeout, port_reply, println, process_user, service_register,
    uptime_ms,
};

use buffer::{Buffer, Spare};
use counter::Counter;
use kept::Kept;
use memory::Memory;
use slots::Slots;
use sysv::SystemV;
use uses::Uses;

mod buffer;
mod counter;
mod kept;
mod memory;
mod sysv;
mod uses;

/// Whether there may be large programs for Linux, which want hundreds of everything.
const WIDE: bool = cfg!(target_pointer_width = "64");
const MOST: usize = if WIDE { 1024 } else { 64 };
const WAITING: usize = 8;
const LISTENERS: usize = 16;
const BACKLOG: usize = 8;
const POLLS: usize = if WIDE { 512 } else { 24 };
/// Messages with descriptors that nobody has read yet.
const PASSED: usize = if WIDE { 512 } else { 32 };
/// Longest name of a socket.
const NAME: usize = 256;
const MEMORIES: usize = if WIDE { 1024 } else { 64 };
const COUNTERS: usize = if WIDE { 1024 } else { 64 };
/// How often ended programs are looked for.
const SWEEP_MS: u64 = 1000;
const EMFILE: isize = -24;
const EEXIST: isize = -17;
const ENOTTY: isize = -25;

const POLLIN: u8 = 0x01;
const POLLOUT: u8 = 0x04;
const POLLERR: u8 = 0x08;
const POLLHUP: u8 = 0x10;
const POLLNVAL: u8 = 0x20;
const NONE: u32 = 0xFFFF;
/// The length in front of a message in a pipe that keeps them apart.
const HEAD: usize = 4;

struct Pipe {
    buffer: Buffer,
    /// Bytes that were read since the pipe was made.
    taken: u64,
    /// Open ends.
    readers: u32,
    writers: u32,
    /// `shutdown`: nothing more is written.
    ended: bool,
    /// Every message is kept apart, with its length ([`HEAD`] bytes) in front.
    packets: bool,
    /// Process and user that write.
    peer: (u32, u32),
    waiting: [Option<IpcMessage>; WAITING],
    /// Size and foreground group of a pseudoterminal.
    pty: Option<([u16; 2], i64)>,
}

impl Pipe {
    const EMPTY: Self = Self {
        buffer: Buffer::EMPTY,
        taken: 0,
        readers: 0,
        writers: 0,
        ended: false,
        packets: false,
        peer: (0, 0),
        waiting: [None; WAITING],
        pty: None,
    };

    fn used(&self) -> bool {
        self.readers > 0 || self.writers > 0
    }

    /// Whether nothing more will come.
    fn at_end(&self) -> bool {
        self.writers == 0 || self.ended
    }

    fn broken(&self) -> bool {
        self.readers == 0 || self.ended
    }

    /// Room for how many of `len` bytes there is now. Of a message it is all or nothing.
    fn prepare(&mut self, len: usize, spare: &mut Spare) -> usize {
        if !self.packets {
            return self.buffer.prepare(len, spare);
        }
        if self.buffer.room() < HEAD + len {
            return 0;
        }
        let fits = self.buffer.prepare(HEAD + len, spare) == HEAD + len;
        if fits { len } else { 0 }
    }

    /// Adds what [`Self::prepare`] has made room for, and returns how much longer the pipe is now.
    fn put(&mut self, data: &[u8]) -> usize {
        if !self.packets {
            self.buffer.put(data);
            return data.len();
        }
        self.buffer.put(&(data.len() as u32).to_le_bytes());
        self.buffer.put(data);
        HEAD + data.len()
    }

    /// The length of the first message, if they are kept apart and there is one.
    fn first(&self) -> Option<usize> {
        if !self.packets || self.buffer.len() < HEAD {
            return None;
        }
        let mut head = [0; HEAD];
        self.buffer.copy(&mut head);
        Some(u32::from_le_bytes(head) as usize)
    }
}

struct Listener {
    name: [u8; NAME],
    /// 0: another socket has taken the name.
    name_len: usize,
    /// Process and account that made it.
    owner: (u32, u32),
    users: u32,
    /// Connections that may wait; 0 before `listen`.
    backlog: usize,
    /// The ends for the one that accepts: the pipe to read and the pipe to write. The oldest first.
    queue: [Option<(u32, u32)>; BACKLOG],
    /// Connections so far.
    arrived: u32,
    waiting: [Option<IpcMessage>; WAITING],
}

impl Listener {
    const EMPTY: Self = Self {
        name: [0; NAME],
        name_len: 0,
        owner: (0, 0),
        users: 0,
        backlog: 0,
        queue: [None; BACKLOG],
        arrived: 0,
        waiting: [None; WAITING],
    };

    fn queued(&self) -> usize {
        self.queue.iter().flatten().count()
    }
}

/// Descriptors on their way through a pipe.
struct Passed {
    pipe: u32,
    /// The first byte of their message, counted as [`Pipe::taken`], and its length.
    at: u64,
    size: usize,
    /// As in `DELTA_FDS`, without numbers: `p3w;u4,5;`.
    text: [u8; PIPE_PASS_MAX],
    len: usize,
}

impl Passed {
    fn text(&self) -> &str {
        core::str::from_utf8(&self.text[..self.len]).unwrap_or("")
    }
}

struct Poll {
    request: IpcMessage,
    /// [`mark`] of everything it waits for.
    marks: u64,
    until: u64,
}

/// One of 64 bits for a pipe or another thing with a number. Several may share one.
fn mark(id: u32) -> u64 {
    1 << ((id & !PIPE_NOTIFY).wrapping_mul(0x9E37_79B1) >> 26)
}

struct State {
    pipes: Slots<Pipe, MOST>,
    spare: Spare,
    kept: Kept,
    listeners: [Listener; LISTENERS],
    passed: Slots<Option<Passed>, PASSED>,
    polls: Slots<Option<Poll>, POLLS>,
    memories: Slots<Memory, MEMORIES>,
    counters: Slots<Counter, COUNTERS>,
    sysv: SystemV,
    uses: Uses,
    /// When to look for what ended programs had.
    sweep: u64,
    /// Uptime when the current request came.
    now: u64,
    /// [`mark`] of everything that has changed since [`State::check_polls`]. Large programs wait for
    /// hundreds of things, and looking at all of them after each request took nearly all the time.
    changed: u64,
    /// No poll and no timer ends before these.
    polls_next: u64,
    timers_next: u64,
    /// Whether there may be requests that wait for a pipe or a counter, and mapped memory. Found out
    /// again with each sweep.
    reads: bool,
    counts: bool,
    mapped: bool,
}

/// Too large for the stack.
struct Shared(UnsafeCell<State>);

// SAFETY: this program has one thread.
unsafe impl Sync for Shared {}

static STATE: Shared = Shared(UnsafeCell::new(State {
    pipes: Slots::new([const { Pipe::EMPTY }; MOST]),
    spare: Spare::EMPTY,
    kept: Kept::EMPTY,
    listeners: [const { Listener::EMPTY }; LISTENERS],
    passed: Slots::new([const { None }; PASSED]),
    polls: Slots::new([const { None }; POLLS]),
    memories: Slots::new([const { Memory::EMPTY }; MEMORIES]),
    counters: Slots::new([const { Counter::EMPTY }; COUNTERS]),
    sysv: SystemV::EMPTY,
    uses: Uses::EMPTY,
    sweep: 0,
    now: 0,
    changed: 0,
    polls_next: u64::MAX,
    timers_next: u64::MAX,
    reads: false,
    counts: false,
    mapped: false,
}));

/// Answers a request for a counter if that is possible now.
fn count_now(counter: &mut Counter, request: &IpcMessage) -> bool {
    let mut reply = status(request, 0);
    if request.tag == MSG_COUNTER_ADD {
        if counter.add(long(&request.data, 0)) {
            let _ = port_reply(request, &reply);
            return true;
        }
        return false;
    }
    let Some(taken) = counter.take() else {
        return false;
    };
    reply.data[..8].copy_from_slice(&taken.to_le_bytes());
    reply.len = 8;
    if port_reply(request, &reply).is_err() {
        counter.put_back(taken);
    }
    true
}

/// Answers those that waited, as far as possible.
fn serve_counter(counter: &mut Counter) {
    loop {
        let mut served = false;
        for place in 0..counter.waiting.len() {
            if let Some(request) = counter.waiting[place]
                && count_now(counter, &request)
            {
                counter.waiting[place] = None;
                served = true;
            }
        }
        if !served {
            return;
        }
    }
}

fn status(request: &IpcMessage, status: isize) -> IpcMessage {
    let mut reply = IpcMessage::new(request.tag);
    reply.flags = status as i32 as u32;
    reply
}

/// The answer that names the two pipes of a connection.
fn ends(request: &IpcMessage, (read, write): (u32, u32)) -> IpcMessage {
    let mut reply = status(request, 0);
    reply.data[..4].copy_from_slice(&read.to_le_bytes());
    reply.data[4..8].copy_from_slice(&write.to_le_bytes());
    reply.len = 8;
    reply
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let Ok(port) = port_create(16) else {
        return 1;
    };
    if service_register(SVC_PIPE, port).is_err() {
        println!("[pipes] svc.pipe is taken");
        return 1;
    }
    // SAFETY: this program has one thread, and this is the only reference.
    let state = unsafe { &mut *STATE.0.get() };
    loop {
        state.tidy();
        let next = state.next_time();
        let wait = next.map_or(0, |until| until.saturating_sub(uptime_ms()).max(1));
        let request = port_recv_timeout(port, wait as usize);
        state.now = uptime_ms();
        // Requests see timers as they are now.
        state.check_timers();
        if let Ok(request) = request
            && let Some(reply) = state.handle(&request)
        {
            let _ = port_reply(&request, &reply);
        }
        state.check_timers();
        state.check_polls();
        state.check_lost();
    }
}

impl State {
    fn pipe(&mut self, id: u32) -> Option<&mut Pipe> {
        self.pipes.get_mut(id as usize).filter(|pipe| pipe.used())
    }

    fn listener(&mut self, id: u32) -> Option<&mut Listener> {
        let place = (id & !PIPE_LISTENER) as usize;
        let found = self.listeners.get_mut(place).filter(|l| l.users > 0);
        found.filter(|_| id & PIPE_LISTENER != 0 && id != NONE)
    }

    /// An answer for now, or `None` if it was sent already or must wait.
    fn handle(&mut self, request: &IpcMessage) -> Option<IpcMessage> {
        let id = request.flags;
        let done = |code| Some(status(request, code));
        if !matches!(request.tag, MSG_PIPE_POLL | MSG_PIPE_PEER) {
            self.changed |= mark(id);
        }
        match request.tag {
            MSG_PIPE_CREATE => {
                let peer = who(request);
                let Some(id) = self.create(peer) else {
                    return done(EMFILE);
                };
                self.pipes[id as usize].packets =
                    request.len > 0 && request.data[0] == PIPE_PACKETS;
                self.uses.change(peer.0, (id, false), 1);
                self.uses.change(peer.0, (id, true), 1);
                done(id as isize)
            }
            MSG_PIPE_BIND => done(self.bind(request).unwrap_or_else(|code| code)),
            MSG_PIPE_LISTEN => {
                let Some(listener) = self.listener(id) else {
                    return done(errno::EBADF);
                };
                listener.backlog = usize::from(request.data[0]).clamp(1, BACKLOG);
                done(0)
            }
            MSG_PIPE_CONNECT => match self.find(request) {
                Err(code) => done(code),
                Ok(place) => self.or_wait_listener(place, request),
            },
            MSG_PIPE_ACCEPT => {
                if self.listener(id).is_none() {
                    return done(errno::EBADF);
                }
                self.or_wait_listener((id & !PIPE_LISTENER) as usize, request)
            }
            MSG_PIPE_SHARE | MSG_PIPE_CLOSE => {
                let writing = request.data[0] != 0;
                let (known, by) = match request.tag {
                    MSG_PIPE_SHARE => (self.share(id, writing), 1),
                    _ => (self.close(id, writing), -1),
                };
                if !known {
                    return done(errno::EBADF);
                }
                let end = one_end(id, writing);
                self.uses.change(request.sender_pid as u32, end, by);
                done(0)
            }
            MSG_PIPE_GIVE => {
                let [writing, pid @ ..] = &request.data[..5] else {
                    return done(errno::EINVAL);
                };
                let pid = pid.iter().rev().fold(0, |all, b| all << 8 | u32::from(*b));
                let end = one_end(id, *writing != 0);
                self.uses.change(request.sender_pid as u32, end, -1);
                self.uses.change(pid, end, 1);
                done(0)
            }
            MSG_PIPE_END => {
                let Some(pipe) = self.pipe(id) else {
                    return done(errno::EBADF);
                };
                pipe.ended = true;
                self.serve(id);
                done(0)
            }
            MSG_PIPE_PEER => {
                let Some(pipe) = self.pipe(id) else {
                    return done(errno::EBADF);
                };
                let mut reply = ends(request, pipe.peer);
                reply.data[8] = u8::from(pipe.packets) * PIPE_PACKETS;
                reply.len = 9;
                Some(reply)
            }
            MSG_PIPE_PTY => {
                let Some(pipe) = self.pipe(id) else {
                    return done(errno::EBADF);
                };
                Some(about_pty(pipe, request).unwrap_or_else(|| status(request, ENOTTY)))
            }
            MSG_PIPE_POLL => self.poll(request),
            MSG_PIPE_SEND | MSG_PIPE_RECEIVE if id & PIPE_MEMORY != 0 => {
                done(self.move_memory(request).unwrap_or_else(|code| code))
            }
            MSG_MEMORY_OPEN..=MSG_MEMORY_SEAL => Some(
                self.about_memory(request)
                    .unwrap_or_else(|code| status(request, code)),
            ),
            MSG_COUNTER_NEW..=MSG_COUNTER_ADD => self.about_counter(request),
            MSG_SYSV_GET..=MSG_SYSV_SEND | MSG_SYSV_RECEIVE | MSG_SYSV_CANCEL => {
                self.sysv.handle(request)
            }
            MSG_COUNTER_TELL => {
                if let Some(counter) = self.counter(id) {
                    counter.tell(long(&request.data, 0) as u32);
                    serve_counter(counter);
                }
                None
            }
            MSG_PIPE_READ | MSG_PIPE_WRITE | MSG_PIPE_SEND | MSG_PIPE_RECEIVE => {
                if self.pipe(id).is_none() {
                    return done(errno::EBADF);
                }
                if self.try_answer(id, request) {
                    self.serve(id);
                    return None;
                }
                let waiting = &mut self.pipes[id as usize].waiting;
                match waiting.iter_mut().find(|w| w.is_none()) {
                    Some(free) => *free = Some(*request),
                    None => return done(errno::EAGAIN),
                }
                self.reads = true;
                None
            }
            _ => done(errno::EINVAL),
        }
    }

    fn create(&mut self, peer: (u32, u32)) -> Option<u32> {
        let id = self.pipes.find_free(|p| !p.used())?;
        self.changed |= mark(id as u32);
        self.uses.forget(id as u32);
        self.pipes[id].buffer.release(&mut self.spare);
        self.pipes[id] = Pipe {
            readers: 1,
            writers: 1,
            peer,
            ..Pipe::EMPTY
        };
        Some(id as u32)
    }

    // Reading and writing.

    /// Answers a request if that is possible now. A reader that is gone takes nothing out, and one that
    /// wrote (a signal has ended its call, and it will write again) leaves nothing here.
    fn try_answer(&mut self, id: u32, request: &IpcMessage) -> bool {
        let (mut taken, mut added) = (0, 0);
        let reply = match request.tag {
            MSG_PIPE_WRITE => self.write(id, request, &mut added),
            MSG_PIPE_READ => self.read(id, request, &mut taken),
            MSG_PIPE_SEND => self.send(id, request, &mut added),
            _ => self.receive(id, request, &mut taken),
        };
        let Some(reply) = reply else {
            return false;
        };
        let answered = port_reply(request, &reply).is_ok();
        if !answered {
            self.pipes[id as usize].buffer.take_back(added);
        }
        if answered && taken > 0 {
            // The reader has the descriptors at the start only if it asked for them.
            let has_text = request.tag == MSG_PIPE_RECEIVE && reply.data[..4] != [0; 4];
            if has_text {
                self.now_with(id, request.sender_pid as u32);
            }
            self.take(id, taken, has_text);
        }
        true
    }

    fn write(&mut self, id: u32, request: &IpcMessage, added: &mut usize) -> Option<IpcMessage> {
        let pipe = &mut self.pipes[id as usize];
        if pipe.broken() {
            return Some(status(request, errno::EPIPE));
        }
        let data = &request.data[..(request.len as usize).min(IPC_MAX_DATA)];
        if pipe.prepare(data.len(), &mut self.spare) < data.len() {
            return None;
        }
        *added = pipe.put(data);
        Some(status(request, data.len() as isize))
    }

    /// How many bytes a reader may have at once: a message with descriptors is read alone. Also where
    /// they begin, and how many leave the pipe then.
    fn readable(&self, id: u32, most: usize) -> (usize, usize, usize) {
        let pipe = &self.pipes[id as usize];
        if let Some(len) = pipe.first() {
            return (len.min(most), HEAD, HEAD + len);
        }
        let mut count = pipe.buffer.len().min(most);
        for passed in self.passed.iter().flatten().filter(|p| p.pipe == id) {
            let end = match passed.at.checked_sub(pipe.taken) {
                Some(0) => passed.size,
                Some(before) => before as usize,
                None => continue,
            };
            count = count.min(end);
        }
        (count, 0, count)
    }

    fn read(&mut self, id: u32, request: &IpcMessage, taken: &mut usize) -> Option<IpcMessage> {
        // The reader may want fewer bytes, in `data[0]`.
        let most = match request.len {
            0 => IPC_MAX_DATA,
            _ => usize::from(request.data[0]).clamp(1, IPC_MAX_DATA),
        };
        let (count, start, whole) = self.readable(id, most);
        let pipe = &self.pipes[id as usize];
        if whole == 0 && !pipe.at_end() {
            return None;
        }
        let mut reply = status(request, count as isize);
        pipe.buffer.copy_from(start, &mut reply.data[..count]);
        reply.len = count as u32;
        *taken = whole;
        Some(reply)
    }

    fn send(&mut self, id: u32, request: &IpcMessage, added: &mut usize) -> Option<IpcMessage> {
        let block = PipeBlock::read(&request.data);
        let pipe = &mut self.pipes[id as usize];
        if pipe.broken() {
            return Some(status(request, errno::EPIPE));
        }
        let (len, extra) = (block.len as usize, block.extra as usize);
        if len == 0 || extra > PIPE_PASS_MAX {
            return Some(status(request, errno::EINVAL));
        }
        if pipe.packets && block.mode & PIPE_PART != 0 {
            return Some(status(request, errno::ENOMEM));
        }
        if pipe.packets && len > PIPE_SIZE - HEAD {
            return Some(status(request, errno::EMSGSIZE));
        }
        let count = pipe.prepare(len, &mut self.spare);
        if count == 0 {
            return (block.mode & PIPE_NOW != 0).then(|| status(request, errno::EAGAIN));
        }
        if block.shm == 0 {
            let start = PipeBlock::SIZE;
            let Some(data) = request.data.get(start..start.saturating_add(count)) else {
                return Some(status(request, errno::EINVAL));
            };
            if extra > 0 {
                return Some(status(request, errno::EINVAL));
            }
            *added = pipe.put(data);
            return Some(status(request, count as isize));
        }
        // A sender that no longer waits may have taken its memory away.
        let Ok(shm) = self.kept.open(block.shm, request.sender_pid) else {
            return Some(status(request, errno::EINVAL));
        };
        let (Some(data), Some(about)) = (shm.get(..count), shm.get(len..len + extra)) else {
            return Some(status(request, errno::EINVAL));
        };
        if extra > 0 {
            let Some(free) = self.passed.find_free(Option::is_none) else {
                return Some(status(request, errno::ENOBUFS));
            };
            let mut text = [0; PIPE_PASS_MAX];
            text[..extra].copy_from_slice(about);
            self.passed[free] = Some(Passed {
                pipe: id,
                at: pipe.taken + pipe.buffer.len() as u64,
                size: count,
                text,
                len: extra,
            });
            // They are on their way, whatever happens to the sender.
            let text = core::str::from_utf8(about).unwrap_or("");
            for end in passed_ends(text) {
                self.uses.change(request.sender_pid as u32, end, -1);
            }
        }
        let longer = pipe.put(data);
        if extra == 0 {
            *added = longer;
        }
        Some(status(request, count as isize))
    }

    fn receive(&mut self, id: u32, request: &IpcMessage, taken: &mut usize) -> Option<IpcMessage> {
        let block = PipeBlock::read(&request.data);
        let (count, start, whole) = self.readable(id, block.len as usize);
        let pipe = &self.pipes[id as usize];
        if whole == 0 && !pipe.at_end() {
            return (block.mode & PIPE_NOW != 0).then(|| status(request, errno::EAGAIN));
        }
        if pipe.first().is_some_and(|len| len > count) && block.mode & PIPE_PART != 0 {
            return Some(status(request, errno::ENOMEM));
        }
        if block.shm == 0 {
            let mut passed = self.passed.iter().flatten();
            if count > PIPE_INLINE || passed.any(|p| p.pipe == id && p.at == pipe.taken) {
                return Some(status(request, errno::EMSGSIZE));
            }
            let mut reply = status(request, count as isize);
            pipe.buffer.copy_from(start, &mut reply.data[4..4 + count]);
            reply.len = 4 + count as u32;
            if block.mode & PIPE_PEEK == 0 {
                *taken = whole;
            }
            return Some(reply);
        }
        let Ok(mut shm) = self.kept.open(block.shm, request.sender_pid) else {
            return Some(status(request, errno::EINVAL));
        };
        let behind = block.len as usize;
        if shm.len() < behind.saturating_add(block.extra as usize) {
            return Some(status(request, errno::EINVAL));
        }
        pipe.buffer.copy_from(start, &mut shm[..count]);
        let mut reply = status(request, count as isize);
        reply.len = 4;
        if block.mode & PIPE_PEEK != 0 {
            return Some(reply);
        }
        let mut passed = self.passed.iter().flatten();
        if let Some(passed) = passed.find(|p| p.pipe == id && p.at == pipe.taken)
            && passed.len <= block.extra as usize
            && whole > 0
        {
            shm[behind..behind + passed.len].copy_from_slice(&passed.text[..passed.len]);
            reply.data[..4].copy_from_slice(&(passed.len as u32).to_le_bytes());
        }
        *taken = whole;
        Some(reply)
    }

    /// The process gets the descriptors at the first byte of a pipe.
    fn now_with(&mut self, id: u32, pid: u32) {
        let taken = self.pipes[id as usize].taken;
        let mut passed = self.passed.iter().flatten();
        if let Some(passed) = passed.find(|p| p.pipe == id && p.at == taken) {
            for end in passed_ends(passed.text()) {
                self.uses.change(pid, end, 1);
            }
        }
    }

    /// Takes `count` bytes out. Descriptors in front of them are gone; `kept` says that the reader
    /// has those at the first byte.
    fn take(&mut self, id: u32, count: usize, kept: bool) {
        let pipe = &mut self.pipes[id as usize];
        let first = pipe.taken;
        pipe.buffer.drop_first(count);
        pipe.taken += count as u64;
        let now = pipe.taken;
        for place in 0..self.passed.len() {
            let gone = |p: &Passed| p.pipe == id && p.at < now;
            if self.passed[place].as_ref().is_some_and(gone)
                && let Some(passed) = self.passed[place].take()
                && !(kept && passed.at == first)
            {
                self.let_go(&passed);
            }
        }
    }

    /// Answers those that waited for a pipe, as far as possible now.
    fn serve(&mut self, id: u32) {
        loop {
            let mut served = false;
            for place in 0..WAITING {
                let Some(request) = self.pipes[id as usize].waiting[place] else {
                    continue;
                };
                if self.try_answer(id, &request) {
                    self.pipes[id as usize].waiting[place] = None;
                    served = true;
                }
            }
            if !served {
                return;
            }
        }
    }

    // Users of pipes.

    fn share(&mut self, id: u32, writing: bool) -> bool {
        if let Some(listener) = self.listener(id) {
            listener.users += 1;
            return true;
        }
        if let Some(memory) = self.memory(id) {
            memory.users += 1;
            return true;
        }
        if let Some(counter) = self.counter(id) {
            counter.users += 1;
            return true;
        }
        let Some(pipe) = self.pipe(id) else {
            return false;
        };
        match writing {
            true => pipe.writers += 1,
            false => pipe.readers += 1,
        }
        true
    }

    fn close(&mut self, id: u32, writing: bool) -> bool {
        self.changed |= mark(id);
        if let Some(listener) = self.listener(id) {
            listener.users -= 1;
            if listener.users == 0 {
                self.end_listener((id & !PIPE_LISTENER) as usize);
            }
            return true;
        }
        if let Some(memory) = self.memory(id) {
            memory.users = memory.users.saturating_sub(1);
            memory.end_unless_used();
            return true;
        }
        if let Some(counter) = self.counter(id) {
            counter.users -= 1;
            if counter.users == 0 {
                for request in counter.waiting.iter_mut().filter_map(Option::take) {
                    let _ = port_reply(&request, &status(&request, errno::EBADF));
                }
                *counter = Counter::EMPTY;
            }
            return true;
        }
        let Some(pipe) = self.pipe(id) else {
            return false;
        };
        let count = match writing {
            true => &mut pipe.writers,
            false => &mut pipe.readers,
        };
        *count = count.saturating_sub(1);
        // Readers see the end, writers see that nobody reads.
        self.serve(id);
        let pipe = &mut self.pipes[id as usize];
        if !pipe.used() {
            pipe.buffer.release(&mut self.spare);
        }
        if self.pipes[id as usize].readers == 0 {
            for waiting in self.pipes[id as usize].waiting.iter_mut() {
                if let Some(request) = waiting.take() {
                    let _ = port_reply(&request, &status(&request, errno::EPIPE));
                }
            }
            for place in 0..self.passed.len() {
                if self.passed[place].as_ref().is_some_and(|p| p.pipe == id)
                    && let Some(passed) = self.passed[place].take()
                {
                    self.let_go(&passed);
                }
            }
        }
        true
    }

    /// Closes descriptors that nobody got.
    fn let_go(&mut self, passed: &Passed) {
        for (id, writing) in passed_ends(passed.text()) {
            self.close(id, writing);
        }
        let sockets = passed.text().split(';').filter_map(|w| w.strip_prefix('s'));
        for id in sockets.filter_map(number) {
            let _ = net::close(id);
        }
    }

    // Sockets.

    fn bind(&mut self, request: &IpcMessage) -> Result<isize, isize> {
        let block = PipeBlock::read(&request.data);
        let owner = who(request);
        let len = block.len as usize;
        let shm = self.kept.open(block.shm, request.sender_pid)?;
        let name = shm.get(..len).ok_or(errno::EINVAL)?;
        if name.is_empty() || len > NAME {
            return Err(errno::EINVAL);
        }
        for listener in self.listeners.iter_mut().filter(|l| l.users > 0) {
            if listener.owner.1 == owner.1 && &listener.name[..listener.name_len] == name {
                if block.mode & PIPE_REPLACE == 0 {
                    return Err(errno::EADDRINUSE);
                }
                listener.name_len = 0;
            }
        }
        let place = self.listeners.iter().position(|l| l.users == 0);
        let place = place.ok_or(EMFILE)?;
        let listener = &mut self.listeners[place];
        *listener = Listener::EMPTY;
        listener.name[..len].copy_from_slice(name);
        (listener.name_len, listener.owner, listener.users) = (len, owner, 1);
        let id = place as u32 | PIPE_LISTENER;
        self.uses.forget(id);
        self.uses.change(owner.0, (id, false), 1);
        Ok(id as isize)
    }

    /// The listening socket with the name in the request.
    fn find(&mut self, request: &IpcMessage) -> Result<usize, isize> {
        let block = PipeBlock::read(&request.data);
        let (_, user) = who(request);
        let shm = self.kept.open(block.shm, request.sender_pid)?;
        let name = shm.get(..block.len as usize).ok_or(errno::EINVAL)?;
        let named = |l: &Listener| {
            l.users > 0 && l.backlog > 0 && l.name_len > 0 && &l.name[..l.name_len] == name
        };
        let mut listeners = self.listeners.iter();
        let found = listeners.position(|l| named(l) && l.owner.1 == user);
        // The system may use the sockets of the account in front of the computer.
        let theirs: [&[u8]; 2] = [b"/run/user/", b"/tmp/.X11-unix/"];
        let any = user == 0 && theirs.iter().any(|folder| name.starts_with(folder));
        let found = found.or_else(|| self.listeners.iter().position(|l| any && named(l)));
        found.ok_or(errno::ECONNREFUSED)
    }

    /// Answers `connect` or `accept` now, or keeps it until that is possible.
    fn or_wait_listener(&mut self, place: usize, request: &IpcMessage) -> Option<IpcMessage> {
        if self.try_socket(place, request) {
            self.serve_listener(place);
            return None;
        }
        let mode = match request.tag {
            MSG_PIPE_ACCEPT => u32::from(request.data[0]),
            _ => PipeBlock::read(&request.data).mode,
        };
        let mut waiting = self.listeners[place].waiting.iter_mut();
        match waiting.find(|w| w.is_none()) {
            Some(free) if mode & PIPE_NOW == 0 => {
                *free = Some(*request);
                None
            }
            _ => Some(status(request, errno::EAGAIN)),
        }
    }

    fn try_socket(&mut self, place: usize, request: &IpcMessage) -> bool {
        self.changed |= mark(place as u32 | PIPE_LISTENER);
        if request.tag == MSG_PIPE_ACCEPT {
            let listener = &mut self.listeners[place];
            if listener.backlog == 0 {
                let _ = port_reply(request, &status(request, errno::EINVAL));
                return true;
            }
            let Some(connection) = listener.queue[0] else {
                return false;
            };
            // It stays for others if this one no longer waits.
            if port_reply(request, &ends(request, connection)).is_ok() {
                listener.queue[0] = None;
                listener.queue.rotate_left(1);
                self.both_ends(request, connection);
            }
            return true;
        }
        let listener = &self.listeners[place];
        let (queued, owner) = (listener.queued(), listener.owner);
        if queued >= listener.backlog {
            return false;
        }
        let Some(there) = self.create(who(request)) else {
            let _ = port_reply(request, &status(request, EMFILE));
            return true;
        };
        let Some(back) = self.create(owner) else {
            self.close(there, false);
            self.close(there, true);
            let _ = port_reply(request, &status(request, EMFILE));
            return true;
        };
        if port_reply(request, &ends(request, (back, there))).is_ok() {
            let listener = &mut self.listeners[place];
            listener.queue[queued] = Some((there, back));
            listener.arrived = listener.arrived.wrapping_add(1);
            self.both_ends(request, (back, there));
        } else {
            for (id, writing) in [(there, false), (there, true), (back, false), (back, true)] {
                self.close(id, writing);
            }
        }
        true
    }

    /// The sender of the request has this connection now.
    fn both_ends(&mut self, request: &IpcMessage, (read, write): (u32, u32)) {
        let pid = request.sender_pid as u32;
        self.uses.change(pid, (read, false), 1);
        self.uses.change(pid, (write, true), 1);
    }

    fn serve_listener(&mut self, place: usize) {
        loop {
            let mut served = false;
            for i in 0..WAITING {
                if let Some(request) = self.listeners[place].waiting[i]
                    && self.try_socket(place, &request)
                {
                    self.listeners[place].waiting[i] = None;
                    served = true;
                }
            }
            if !served {
                return;
            }
        }
    }

    /// Nobody has the listening socket any more.
    fn end_listener(&mut self, place: usize) {
        self.changed |= mark(place as u32 | PIPE_LISTENER);
        let ended = core::mem::replace(&mut self.listeners[place], Listener::EMPTY);
        for (read, write) in ended.queue.into_iter().flatten() {
            self.close(read, false);
            self.close(write, true);
        }
        for request in ended.waiting.iter().flatten() {
            let _ = port_reply(request, &status(request, errno::ECONNREFUSED));
        }
    }

    // Shared memory.

    fn memory(&mut self, id: u32) -> Option<&mut Memory> {
        self.memory_at(id).map(|place| &mut self.memories[place])
    }

    fn memory_at(&self, id: u32) -> Option<usize> {
        let place = (id & !PIPE_MEMORY) as usize;
        let found = self.memories.get(place).is_some_and(Memory::used);
        (found && id & PIPE_MEMORY != 0 && id & PIPE_LISTENER == 0).then_some(place)
    }

    /// Reads or writes at the common place.
    fn move_memory(&mut self, request: &IpcMessage) -> Result<isize, isize> {
        let block = PipeBlock::read(&request.data);
        let place = self.memory_at(request.flags).ok_or(errno::EBADF)?;
        let memory = &mut self.memories[place];
        let mut shm = self.kept.open(block.shm, request.sender_pid)?;
        let bytes = shm.get_mut(..block.len as usize).ok_or(errno::EINVAL)?;
        match request.tag {
            MSG_PIPE_SEND if block.extra == 0 => memory.write(bytes).map(|count| count as isize),
            MSG_PIPE_RECEIVE => Ok(memory.read(bytes) as isize),
            _ => Err(errno::EINVAL),
        }
    }

    fn about_memory(&mut self, request: &IpcMessage) -> Result<IpcMessage, isize> {
        self.mapped = true;
        let (pid, user) = who(request);
        let data = &request.data;
        let len = (request.len as usize).min(IPC_MAX_DATA);
        let word = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        let mut reply = status(request, 0);
        let named = |name: &[u8], m: &Memory| {
            !name.is_empty() && m.name_len > 0 && m.owner == user && m.name() == name
        };
        match request.tag {
            MSG_MEMORY_OPEN => {
                let name = data.get(4..len).ok_or(errno::EINVAL)?;
                if name.len() > memory::NAME {
                    return Err(errno::EINVAL);
                }
                let place = match self.memories.iter().position(|m| named(name, m)) {
                    Some(_) if word & MEMORY_NEW != 0 => return Err(EEXIST),
                    Some(place) => {
                        if word & MEMORY_EMPTY != 0 {
                            self.memories[place].resize(0)?;
                        }
                        self.memories[place].users += 1;
                        place
                    }
                    None if word & MEMORY_CREATE == 0 => return Err(errno::ENOENT),
                    None => {
                        let place = self.memories.find_free(|m| !m.used());
                        let place = place.ok_or(EMFILE)?;
                        let sealable = word & MEMORY_SEALABLE != 0;
                        self.memories[place] = Memory::new(name, user, sealable);
                        self.uses.forget(place as u32 | PIPE_MEMORY);
                        place
                    }
                };
                reply.flags = place as u32 | PIPE_MEMORY;
                self.uses.change(pid, (reply.flags, false), 1);
                return Ok(reply);
            }
            MSG_MEMORY_UNLINK => {
                let mut memories = self.memories.iter_mut();
                let memory = memories.find(|m| named(&data[..len], m));
                let memory = memory.ok_or(errno::ENOENT)?;
                memory.name_len = 0;
                memory.end_unless_used();
                return Ok(reply);
            }
            _ => {}
        }
        let memory = self.memory(request.flags).ok_or(errno::EBADF)?;
        let value = match request.tag {
            MSG_MEMORY_MAP => {
                let (shm, size, pages) = memory.map(pid)?;
                reply.data[..4].copy_from_slice(&shm.to_le_bytes());
                reply.data[4..12].copy_from_slice(&size.to_le_bytes());
                reply.data[12..16].copy_from_slice(&pages.to_le_bytes());
                reply.len = 16;
                return Ok(reply);
            }
            MSG_MEMORY_UNMAP => {
                memory.unmap(pid);
                return Ok(reply);
            }
            MSG_MEMORY_SIZE => {
                if len >= 8 {
                    memory.resize(long(data, 0))?;
                }
                // Without programs that have just ended.
                memory.sweep();
                reply.data[8..12].copy_from_slice(&memory.maps().to_le_bytes());
                memory.size()
            }
            MSG_MEMORY_SEEK => memory.seek(word, long(data, 4) as i64)?,
            _ => u64::from(memory.seal(word)?),
        };
        reply.data[..8].copy_from_slice(&value.to_le_bytes());
        reply.len = if request.tag == MSG_MEMORY_SIZE {
            12
        } else {
            8
        };
        Ok(reply)
    }

    /// Programs that were killed do not say that they no longer use something.
    fn check_lost(&mut self) {
        let now = self.now;
        self.sysv.check(now >= self.sweep);
        if now < self.sweep {
            return;
        }
        self.sweep = now + SWEEP_MS;
        self.memories.iter_mut().for_each(Memory::sweep);
        self.kept.sweep(now);
        while let Some(((id, writing), count)) = self.uses.take_lost() {
            for _ in 0..count {
                self.close(id, writing);
            }
        }
        let waits = |all: &[Option<IpcMessage>]| all.iter().any(Option::is_some);
        self.reads = self.pipes.iter().any(|p| waits(&p.waiting));
        self.counts = self.counters.iter().any(|c| waits(&c.waiting));
        self.mapped = self.memories.iter().any(Memory::mapped);
    }

    // Counters.

    fn counter(&mut self, id: u32) -> Option<&mut Counter> {
        let place = (id & !(PIPE_COUNTER | PIPE_NOTIFY)) as usize;
        let found = self.counters.get_mut(place).filter(|c| c.users > 0);
        let notifies = id & PIPE_NOTIFY != 0;
        let found = found.filter(|c| (c.kind == COUNTER_NOTIFY) == notifies);
        found.filter(|_| id & PIPE_COUNTER != 0)
    }

    fn about_counter(&mut self, request: &IpcMessage) -> Option<IpcMessage> {
        let done = |code| Some(status(request, code));
        let data = &request.data;
        if request.tag == MSG_COUNTER_NEW {
            let Some(place) = self.counters.find_free(|c| c.users == 0) else {
                return done(EMFILE);
            };
            self.counters[place] = Counter::new(u32::from(data[0]), long(data, 4));
            let counter = &self.counters[place];
            let mut id = place as u32 | PIPE_COUNTER;
            if counter.kind == COUNTER_NOTIFY {
                id |= PIPE_NOTIFY;
            }
            let mut reply = status(request, id as isize);
            reply.data[..4].copy_from_slice(&counter.serial.to_le_bytes());
            reply.len = 4;
            self.uses.forget(id);
            self.uses.change(request.sender_pid as u32, (id, false), 1);
            return Some(reply);
        }
        let Some(counter) = self.counter(request.flags) else {
            return done(errno::EBADF);
        };
        if request.tag == MSG_COUNTER_TIMER {
            if counter.kind != COUNTER_TIMER {
                return done(errno::EINVAL);
            }
            let (next, every) = match request.len {
                0 => counter.times(),
                _ => counter.set(long(data, 0), long(data, 8)),
            };
            let mut reply = status(request, 0);
            reply.data[..8].copy_from_slice(&next.to_le_bytes());
            reply.data[8..16].copy_from_slice(&every.to_le_bytes());
            reply.data[16] = counter.clock;
            reply.len = 17;
            self.timers_next = 0;
            return Some(reply);
        }
        let now = match request.tag {
            MSG_COUNTER_ADD if !counter.is_open() => return done(errno::EINVAL),
            MSG_COUNTER_ADD => data[8],
            _ => data[0],
        };
        if count_now(counter, request) {
            serve_counter(counter);
            return None;
        }
        match counter.waiting.iter_mut().find(|w| w.is_none()) {
            Some(free) if u32::from(now) & PIPE_NOW == 0 => {
                *free = Some(*request);
                self.counts = true;
                None
            }
            _ => done(errno::EAGAIN),
        }
    }

    /// Counts the ends of timers and answers those that wait for them.
    fn check_timers(&mut self) {
        if self.now < self.timers_next {
            return;
        }
        self.timers_next = u64::MAX;
        for (place, counter) in self.counters.iter_mut().enumerate() {
            let Some(next) = counter.next() else {
                continue;
            };
            if next <= self.now {
                counter.look(self.now);
                serve_counter(counter);
                self.changed |= mark(place as u32 | PIPE_COUNTER);
            }
            self.timers_next = self.timers_next.min(counter.next().unwrap_or(u64::MAX));
        }
    }

    fn tidy(&mut self) {
        self.pipes.tidy(|pipe| !pipe.used());
        self.passed.tidy(Option::is_none);
        self.polls.tidy(Option::is_none);
        self.memories.tidy(|memory| !memory.used());
        self.counters.tidy(|counter| counter.users == 0);
    }

    /// When there is something to do without a request.
    fn next_time(&self) -> Option<u64> {
        // `tidy` was there just now.
        let polls = !self.polls.is_empty();
        // Nobody waits: the ends are counted when somebody asks.
        let timers = (polls || self.counts) && self.timers_next != u64::MAX;
        // Somebody may wait for a program that is gone.
        let sweeps = polls || self.reads || self.counts || self.mapped || !self.kept.is_empty();
        let times = [
            polls.then_some(self.polls_next),
            timers.then_some(self.timers_next),
            sweeps.then_some(self.sweep),
            self.sysv.next_time(),
        ];
        times.into_iter().flatten().min()
    }

    // Waiting for several.

    fn poll(&mut self, request: &IpcMessage) -> Option<IpcMessage> {
        if let Some(reply) = self.look(request) {
            return Some(reply);
        }
        let ms = u32::from_le_bytes([
            request.data[0],
            request.data[1],
            request.data[2],
            request.data[3],
        ]);
        if ms == 0 {
            return Some(status(request, 0));
        }
        match self.polls.find_free(Option::is_none) {
            None => Some(status(request, errno::EAGAIN)),
            Some(free) => {
                let until = self.now + u64::from(ms.min(PIPE_POLL_MS));
                self.polls_next = self.polls_next.min(until);
                let ids = poll_entries(request).flat_map(|(read, write, _)| [read, write]);
                let ids = ids.filter(|id| *id != NONE);
                self.polls[free] = Some(Poll {
                    request: *request,
                    marks: ids.map(mark).fold(0, |all, one| all | one),
                    until,
                });
                None
            }
        }
    }

    /// Answers those that wait for something that has changed, or have waited long enough.
    fn check_polls(&mut self) {
        let (now, changed) = (self.now, core::mem::take(&mut self.changed));
        if changed == 0 && now < self.polls_next {
            return;
        }
        self.polls_next = u64::MAX;
        for place in 0..self.polls.len() {
            let Some(poll) = &self.polls[place] else {
                continue;
            };
            let (until, over) = (poll.until, now >= poll.until);
            if over || poll.marks & changed != 0 {
                let request = poll.request;
                let reply = self.look(&request);
                if let Some(reply) = reply.or_else(|| over.then(|| status(&request, 0))) {
                    let _ = port_reply(&request, &reply);
                    self.polls[place] = None;
                    continue;
                }
            }
            self.polls_next = self.polls_next.min(until);
        }
    }

    /// The answer to `poll`, if something is ready.
    fn look(&mut self, request: &IpcMessage) -> Option<IpcMessage> {
        let mut reply = status(request, 0);
        let mut ready = 0;
        for (i, (read, write, wanted)) in poll_entries(request).enumerate() {
            let events = self.events(read, write) & (wanted | POLLERR | POLLHUP | POLLNVAL);
            let at = i * PIPE_POLL_ENTRY;
            reply.data[at] = events;
            reply.data[at + 1..at + 5].copy_from_slice(&self.changes(read).to_le_bytes());
            reply.len = (at + PIPE_POLL_ENTRY) as u32;
            ready += u32::from(events != 0);
        }
        reply.flags = ready;
        (ready > 0).then_some(reply)
    }

    /// A number that changes when something new arrives.
    fn changes(&mut self, read: u32) -> u32 {
        if read == NONE {
            return 0;
        }
        if let Some(listener) = self.listener(read) {
            return listener.arrived;
        }
        if let Some(counter) = self.counter(read) {
            return counter.changes();
        }
        self.pipe(read).map_or(0, |pipe| {
            (pipe.taken as u32).wrapping_add(pipe.buffer.len() as u32)
        })
    }

    fn events(&mut self, read: u32, write: u32) -> u8 {
        let mut events = 0;
        if read != NONE && read & PIPE_COUNTER != 0 {
            let Some(counter) = self.counter(read) else {
                return POLLNVAL;
            };
            let input = if counter.ready() { POLLIN } else { 0 };
            return input | if counter.has_room() { POLLOUT } else { 0 };
        }
        if read != NONE && read & PIPE_LISTENER != 0 {
            return match self.listener(read) {
                Some(listener) if listener.queue[0].is_some() => POLLIN,
                Some(_) => 0,
                None => POLLNVAL,
            };
        }
        if read != NONE {
            let Some(pipe) = self.pipe(read) else {
                return POLLNVAL;
            };
            if pipe.buffer.len() > 0 {
                events |= POLLIN;
            }
            if pipe.at_end() {
                // A socket at its end can be read at once, a pipe only hangs up.
                events |= POLLHUP | if write != NONE { POLLIN } else { 0 };
            }
        }
        if write != NONE {
            let Some(pipe) = self.pipe(write) else {
                return POLLNVAL;
            };
            if pipe.broken() {
                events |= if read != NONE { POLLOUT } else { POLLERR };
            } else if pipe.buffer.room() >= PIPE_WHOLE {
                events |= POLLOUT;
            }
        }
        events
    }
}

/// What `poll` asks for: the pipe to read, the pipe to write and the events.
fn poll_entries(request: &IpcMessage) -> impl Iterator<Item = (u32, u32, u8)> {
    let len = (request.len as usize).clamp(4, IPC_MAX_DATA);
    let entries = request.data[4..len].as_chunks::<PIPE_POLL_ENTRY>().0;
    entries.iter().take(PIPE_POLL_MOST).map(|entry| {
        let id = |at: usize| u32::from(u16::from_le_bytes([entry[at], entry[at + 1]]));
        (id(0), id(2), entry[4])
    })
}

/// `None` if the pipe is not one of a pseudoterminal.
fn about_pty(pipe: &mut Pipe, request: &IpcMessage) -> Option<IpcMessage> {
    let data = &request.data;
    if data[0] == PTY_NEW {
        pipe.pty = Some(([80, 24], 0));
    }
    let (size, group) = pipe.pty.as_mut()?;
    if matches!(data[0], PTY_NEW | PTY_SIZE) && (data[1], data[2]) != (0, 0) {
        *size = [1, 3].map(|at| u16::from_le_bytes([data[at], data[at + 1]]));
    }
    if data[0] == PTY_GROUP {
        *group = long(data, 5) as i64;
    }
    let mut reply = status(request, 0);
    reply.data[..2].copy_from_slice(&size[0].to_le_bytes());
    reply.data[2..4].copy_from_slice(&size[1].to_le_bytes());
    reply.data[4..12].copy_from_slice(&group.to_le_bytes());
    reply.len = 12;
    Some(reply)
}

/// A number of 8 bytes in `data`.
fn long(data: &[u8; IPC_MAX_DATA], at: usize) -> u64 {
    let mut bytes = [0; 8];
    bytes.copy_from_slice(&data[at..at + 8]);
    u64::from_le_bytes(bytes)
}

/// Process and account of a request.
fn who(request: &IpcMessage) -> (u32, u32) {
    let pid = request.sender_pid as u32;
    (pid, process_user(pid as usize).unwrap_or(0))
}

/// An end as [`Uses`] knows it: only pipes have one to write.
fn one_end(id: u32, writing: bool) -> (u32, bool) {
    let pipe = id & (PIPE_LISTENER | PIPE_MEMORY | PIPE_COUNTER) == 0;
    (id, writing && pipe)
}

/// The number at the start of `text`, before letters.
fn number(text: &str) -> Option<u32> {
    text.trim_end_matches(|c: char| !c.is_ascii_digit())
        .parse()
        .ok()
}

/// The ends that a text about descriptors names.
fn passed_ends(text: &str) -> impl Iterator<Item = (u32, bool)> {
    let one = |what: &str| {
        let kind = what.chars().next()?;
        let rest = &what[kind.len_utf8()..];
        Some(match kind {
            'p' => [number(rest).map(|id| (id, rest.contains('w'))), None],
            'u' => {
                let (read, write) = rest.split_once(',')?;
                [
                    number(read).map(|id| (id, false)),
                    number(write).map(|id| (id, true)),
                ]
            }
            'l' | 'm' | 'e' => [number(rest).map(|id| (id, false)), None],
            'f' => {
                // `<flags>,<place>,<note>:<path>`
                let numbers = rest.split(':').next()?;
                let note = numbers.split(',').nth(2).and_then(number)?;
                [Some((note, false)), Some((note, true))]
            }
            _ => return None,
        })
    };
    text.split(';').filter_map(one).flatten().flatten()
}
