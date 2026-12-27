//! Slow hashes of passwords. A thread of its own computes them, so that the files of other programs
//! do not wait for somebody who logs in. The request then starts again and finds the hash here.

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use libcrypto::argon2::{Block, Input, argon2id};
use libdelta::delta_abi::{IpcMessage, errno, vm_prot};
use libdelta::{
    Result, Shm, port_create, port_recv, port_send, port_try_send, sleep, thread_create,
    thread_exit, uptime_ms, vm_allocate, vm_protect, yield_now,
};
use vfs_core::accounts::{Hash, PASSWORD_MAX, SLOW_KIB, SLOW_PASSES, Salt};

const PAGE: usize = 4096;
const STACK_PAGES: usize = 16;
/// Requests that wait for a hash. Each program has one at most.
const MOST: usize = 8;
/// A login follows this soon after the check of its password by Guardian, and needs the same hash.
const REMEMBER_MS: u64 = 2000;
/// How long the thread waits for memory, which other programs may still give back.
const TRIES: u32 = 30;
const TRY_MS: usize = 100;

/// Nothing to do; `WORK` belongs to the server.
const IDLE: u32 = 0;
/// The thread computes, and `WORK` belongs to it.
const BUSY: u32 = 1;
const DONE: u32 = 2;

static STATE: AtomicU32 = AtomicU32::new(IDLE);
/// Port that wakes the thread, plus one.
static BELL: AtomicUsize = AtomicUsize::new(0);
/// In `BELL` when there was no port for the thread.
const NO_BELL: usize = usize::MAX;
static WORK: Work = Work(UnsafeCell::new((Key::EMPTY, None)));

struct Work(UnsafeCell<(Key, Option<Hash>)>);

// SAFETY: `STATE` says which of the two threads may use it, see `BUSY`.
unsafe impl Sync for Work {}

/// What a hash is made of.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    salt: Salt,
    password: [u8; PASSWORD_MAX],
    len: usize,
}

impl Key {
    const EMPTY: Self = Self {
        salt: [0; 16],
        password: [0; PASSWORD_MAX],
        len: 0,
    };

    fn new(salt: &Salt, password: &str) -> Option<Self> {
        let mut key = Self::EMPTY;
        key.salt = *salt;
        key.len = password.len();
        key.password
            .get_mut(..key.len)?
            .copy_from_slice(password.as_bytes());
        Some(key)
    }
}

/// The hashes that are known for one request, and the one that it needs next.
#[derive(Clone, Copy, Default)]
pub struct Known {
    /// A new password needs the hash of the old one, too.
    all: [Option<(Key, Hash)>; 3],
    wanted: Option<Key>,
    /// Makes the same salt each time that the request starts again.
    pub seed: Option<u64>,
}

impl Known {
    /// For `vfs_core::accounts::Slow`.
    pub fn hash(&mut self, salt: &Salt, password: &str) -> Option<Hash> {
        let key = Key::new(salt, password)?;
        let found = self.all.iter().flatten().find(|(k, _)| *k == key);
        let hash = found.map(|(_, hash)| *hash);
        if hash.is_none() {
            self.wanted = Some(key);
        }
        hash
    }

    pub fn wants(&self) -> bool {
        self.wanted.is_some()
    }
}

struct Waiting {
    msg: IpcMessage,
    known: Known,
    key: Key,
    /// Logging in does not wait for ordinary programs.
    system: bool,
}

pub struct Passwords {
    /// Port of the server, to which the thread says that it is done.
    port: usize,
    waiting: [Option<Waiting>; MOST],
    /// The place of the one that is computed.
    now: Option<usize>,
    /// The last hash for the system, and until when it is kept.
    last: Option<(Key, Hash, u64)>,
}

impl Passwords {
    pub fn new(port: usize) -> Self {
        Self {
            port,
            waiting: [const { None }; MOST],
            now: None,
            last: None,
        }
    }

    /// Gives a request of the system the hash that the one before needed.
    pub fn remind(&mut self, known: &mut Known) {
        if let Some((key, hash, until)) = self.last {
            if uptime_ms() > until {
                self.last = None;
            } else if known.all[0].is_none() {
                known.all[0] = Some((key, hash));
            }
        }
    }

    /// Takes a request until the hash that it wants is known. An error is the answer to it.
    pub fn compute(&mut self, msg: &IpcMessage, mut known: Known, system: bool) -> Result<()> {
        let key = known.wanted.take().ok_or(errno::EINVAL)?;
        // Its password changed each time: that is no honest program.
        if known.all.iter().all(Option::is_some) {
            return Err(errno::EINVAL);
        }
        start_thread(self.port)?;
        let free = self.waiting.iter_mut().find(|place| place.is_none());
        *free.ok_or(errno::EAGAIN)? = Some(Waiting {
            msg: *msg,
            known,
            key,
            system,
        });
        self.next();
        Ok(())
    }

    /// The next request whose hash is known now.
    pub fn ready(&mut self) -> Option<(IpcMessage, Known)> {
        if STATE.load(Ordering::Acquire) != DONE {
            return None;
        }
        // SAFETY: the thread is done and waits for the next work.
        let work = unsafe { &mut *WORK.0.get() };
        let (key, hash) = core::mem::replace(work, (Key::EMPTY, None));
        STATE.store(IDLE, Ordering::Release);
        let waiting = self.now.take().and_then(|now| self.waiting[now].take());
        self.next();
        let Waiting {
            msg,
            mut known,
            system,
            ..
        } = waiting?;
        let Some(hash) = hash else {
            // No memory. It would not get further than before.
            refuse(&msg, errno::ENOMEM);
            return None;
        };
        if system {
            self.last = Some((key, hash, uptime_ms() + REMEMBER_MS));
        }
        if let Some(free) = known.all.iter_mut().find(|place| place.is_none()) {
            *free = Some((key, hash));
        }
        Some((msg, known))
    }

    /// Gives the thread the next work, if it has none.
    fn next(&mut self) {
        if self.now.is_some() {
            return;
        }
        let place = |system: bool| {
            let mut all = self.waiting.iter();
            all.position(|w| w.as_ref().is_some_and(|w| w.system || !system))
        };
        let Some(number) = place(true).or_else(|| place(false)) else {
            return;
        };
        let Some(waiting) = &self.waiting[number] else {
            return;
        };
        // SAFETY: `now` is empty, so the thread has no work and waits.
        unsafe { *WORK.0.get() = (waiting.key, None) };
        self.now = Some(number);
        STATE.store(BUSY, Ordering::Release);
        let bell = BELL.load(Ordering::Acquire) - 1;
        // It has room for one message, and the thread took the last one before it was done.
        let _ = port_send(bell, &IpcMessage::new(0));
    }
}

fn refuse(msg: &IpcMessage, code: isize) {
    use libdelta::delta_abi::{MSG_VFS_ACK, VfsPacket, pack_msg};
    let mut packet = VfsPacket::for_path(b"");
    packet.status = code as i32;
    let _ = libdelta::port_reply(msg, &pack_msg(MSG_VFS_ACK, &packet));
}

/// Starts the thread before the first hash. It never ends.
fn start_thread(port: usize) -> Result<()> {
    if BELL.load(Ordering::Acquire) != 0 {
        return Ok(());
    }
    let stack = vm_allocate(STACK_PAGES)?;
    // SAFETY: nothing uses the new pages yet. A thread that needs more than the others is stopped
    // here and does not write over other memory.
    unsafe { vm_protect(stack, 1, vm_prot::RO) }?;
    let top = stack as usize + STACK_PAGES * PAGE;
    // SAFETY: `top` is the end of a new stack of its own; `run` never returns.
    unsafe { thread_create(run, top, port) }?;
    loop {
        match BELL.load(Ordering::Acquire) {
            0 => yield_now(),
            NO_BELL => {
                BELL.store(0, Ordering::Release);
                return Err(errno::ENOMEM);
            }
            _ => return Ok(()),
        }
    }
}

extern "C" fn run(server: usize) -> ! {
    // The kernel wakes the thread that has made a port.
    let bell = port_create(2);
    BELL.store(bell.map_or(NO_BELL, |port| port + 1), Ordering::Release);
    let Ok(bell) = bell else { thread_exit(1) };
    loop {
        let _ = port_recv(bell);
        if STATE.load(Ordering::Acquire) != BUSY {
            continue;
        }
        // SAFETY: `BUSY` means that it belongs to this thread.
        let work = unsafe { &mut *WORK.0.get() };
        work.1 = compute(&work.0);
        STATE.store(DONE, Ordering::Release);
        // Without room for the message, the server is awake anyway.
        let _ = port_try_send(server, &IpcMessage::new(0));
    }
}

fn compute(key: &Key) -> Option<Hash> {
    let mut tries = 0;
    let mut memory = loop {
        match Shm::new(SLOW_KIB * size_of::<Block>()) {
            Ok(memory) => break memory,
            Err(_) if tries < TRIES => {
                tries += 1;
                sleep(TRY_MS);
            }
            Err(_) => return None,
        }
    };
    // SAFETY: the memory starts at a page, has this size, belongs to nobody else, and every number is
    // a valid `u64`.
    let blocks =
        unsafe { core::slice::from_raw_parts_mut(memory.as_mut_ptr().cast::<Block>(), SLOW_KIB) };
    let input = Input {
        password: &key.password[..key.len],
        salt: &key.salt,
        passes: SLOW_PASSES,
        lanes: 1,
        ..Input::default()
    };
    let mut hash = [0; 32];
    argon2id(&input, blocks, &mut hash);
    Some(hash)
}
