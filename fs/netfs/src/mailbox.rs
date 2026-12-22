//! Requests on their way from the main thread to the thread of a drive.

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use libdelta::delta_abi::{IpcMessage, errno};
use libdelta::{Result, port_create, port_recv, port_send, yield_now};

use crate::Name;

/// Free for a new drive, once the mailbox is empty.
pub const CLOSED: u32 = 0;
pub const CONNECTING: u32 = 1;
pub const OPEN: u32 = 2;
/// Finishes the requests that it has.
pub const CLOSING: u32 = 3;

/// As many callers as can wait at a drive.
const ROOM: usize = 16;

/// In `bell` when there was no port for the thread.
const NO_BELL: usize = usize::MAX;

struct Queue {
    messages: [Option<IpcMessage>; ROOM],
    /// Also counts the message that the thread works on.
    waiting: usize,
    name: Option<Name>,
}

pub struct Mailbox {
    state: AtomicU32,
    /// Port that wakes the thread, plus one.
    bell: AtomicUsize,
    locked: AtomicBool,
    queue: UnsafeCell<Queue>,
}

// SAFETY: `queue` is only used in `with`, by one thread at a time.
unsafe impl Sync for Mailbox {}

impl Mailbox {
    pub const fn new() -> Self {
        Self {
            state: AtomicU32::new(CLOSED),
            bell: AtomicUsize::new(0),
            locked: AtomicBool::new(false),
            queue: UnsafeCell::new(Queue {
                messages: [None; ROOM],
                waiting: 0,
                name: None,
            }),
        }
    }

    fn with<T>(&self, action: impl FnOnce(&mut Queue) -> T) -> T {
        while self.locked.swap(true, Ordering::Acquire) {
            yield_now();
        }
        // SAFETY: the lock keeps the other thread out, and `action` cannot keep the reference.
        let result = action(unsafe { &mut *self.queue.get() });
        self.locked.store(false, Ordering::Release);
        result
    }

    pub fn state(&self) -> u32 {
        self.state.load(Ordering::Acquire)
    }

    pub fn set_state(&self, state: u32) {
        self.state.store(state, Ordering::Release);
    }

    pub fn is_empty(&self) -> bool {
        self.with(|queue| queue.waiting == 0)
    }

    /// Makes the port that wakes the thread. The thread does it itself, because the kernel wakes
    /// the one that has made a port.
    pub fn prepare(&self) -> bool {
        let port = port_create(ROOM);
        self.bell
            .store(port.map_or(NO_BELL, |port| port + 1), Ordering::Release);
        port.is_ok()
    }

    /// Waits until the new thread has called [`Mailbox::prepare`].
    pub fn wait_for_thread(&self) -> Result<()> {
        loop {
            match self.bell.load(Ordering::Acquire) {
                0 => yield_now(),
                NO_BELL => {
                    self.bell.store(0, Ordering::Release);
                    return Err(errno::ENOMEM);
                }
                _ => return Ok(()),
            }
        }
    }

    /// Takes the mailbox for a new drive.
    pub fn open(&self, name: &Name) {
        self.with(|queue| queue.name = Some(*name));
        self.set_state(CONNECTING);
    }

    pub fn close(&self) {
        self.set_state(CLOSING);
    }

    pub fn name(&self) -> Name {
        self.with(|queue| queue.name).unwrap_or_default()
    }

    /// Gives a request to the thread.
    pub fn send(&self, message: &IpcMessage) -> Result<()> {
        self.with(|queue| {
            let free = queue.messages.iter_mut().find(|place| place.is_none());
            // The thread may still work on one that is no longer in the list.
            let free = free.filter(|_| queue.waiting < ROOM).ok_or(errno::EBUSY)?;
            *free = Some(*message);
            queue.waiting += 1;
            Ok::<(), isize>(())
        })?;
        port_send(self.bell.load(Ordering::Acquire) - 1, &IpcMessage::new(0))
    }

    /// Waits for the next request.
    pub fn receive(&self) -> IpcMessage {
        loop {
            // After an interruption, the list may have something all the same.
            let _ = port_recv(self.bell.load(Ordering::Acquire) - 1);
            let first = self.with(|queue| {
                let first = queue.messages[0].take();
                queue.messages.rotate_left(1);
                first
            });
            if let Some(first) = first {
                return first;
            }
        }
    }

    /// The request from [`Mailbox::receive`] has its answer.
    pub fn done(&self) {
        self.with(|queue| queue.waiting -= 1);
    }
}
