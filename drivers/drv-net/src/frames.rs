//! Shared-memory Ethernet frame rings between `svc.net` (`drv-net`) and `svc.usb` (`drv-usb`).
//!
//! Single-producer / single-consumer per direction: `received` is written by `drv-usb` and read
//! by `drv-net`; `to_send` is written by `drv-net` and read by `drv-usb`.

use core::cell::UnsafeCell;
use core::ops::Deref;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering, fence};

use libdelta::delta_abi::errno;
use libdelta::{Result, Shm};

/// Largest Ethernet frame without FCS, rounded up.
pub const FRAME: usize = 1536;
const PLACES: usize = 32;

/// Bit above the 6-byte MAC address in [`Frames::state`] indicating carrier / link UP.
const CONNECTED: u64 = 1 << 48;

#[repr(C)]
pub struct Queue {
    written: AtomicU32,
    taken: AtomicU32,
    lengths: [AtomicU32; PLACES],
    frames: [UnsafeCell<[u8; FRAME]>; PLACES],
}

impl Queue {
    fn waiting(&self) -> usize {
        let written = self.written.load(Ordering::Acquire);
        written.wrapping_sub(self.taken.load(Ordering::Acquire)) as usize
    }

    pub fn is_full(&self) -> bool {
        self.waiting() >= PLACES
    }

    /// Enqueues a frame if space is available. Returns `true` if the consumer may be asleep.
    pub fn put(&self, frame: &[u8]) -> bool {
        if self.is_full() || frame.len() > FRAME {
            return false;
        }
        let number = self.written.load(Ordering::Relaxed);
        let place = number as usize % PLACES;
        // SAFETY: SPSC protocol guarantees the consumer only reads slots strictly before `written`.
        unsafe { (&mut *self.frames[place].get())[..frame.len()].copy_from_slice(frame) };
        self.lengths[place].store(frame.len() as u32, Ordering::Relaxed);
        self.written
            .store(number.wrapping_add(1), Ordering::Release);
        fence(Ordering::SeqCst);
        self.taken.load(Ordering::Relaxed) == number
    }

    /// Dequeues the next frame into `out`, returning its byte length.
    pub fn take(&self, out: &mut [u8; FRAME]) -> Option<usize> {
        fence(Ordering::SeqCst);
        if self.waiting() == 0 {
            return None;
        }
        let number = self.taken.load(Ordering::Relaxed);
        let place = number as usize % PLACES;
        let length = (self.lengths[place].load(Ordering::Relaxed) as usize).min(FRAME);
        // SAFETY: slot `place` is committed by producer (`Release`) and untouched until `taken` advances.
        let frame = unsafe { &*self.frames[place].get() };
        out[..length].copy_from_slice(&frame[..length]);
        self.taken.store(number.wrapping_add(1), Ordering::Release);
        Some(length)
    }
}

#[repr(C)]
pub struct Frames {
    state: AtomicU64,
    pub received: Queue,
    pub to_send: Queue,
}

impl Frames {
    /// Active USB network adapter MAC address and link state, or `None` when unplugged.
    pub fn adapter(&self) -> Option<([u8; 6], bool)> {
        let state = self.state.load(Ordering::Relaxed);
        let [a, b, c, d, e, f, _, _] = state.to_le_bytes();
        (state != 0).then_some(([a, b, c, d, e, f], state & CONNECTED != 0))
    }

    #[allow(dead_code)]
    pub fn set_adapter(&self, adapter: Option<([u8; 6], bool)>) {
        let state = adapter.map_or(0, |([a, b, c, d, e, f], connected)| {
            let flag = if connected { CONNECTED } else { 0 };
            u64::from_le_bytes([a, b, c, d, e, f, 0, 0]) | flag
        });
        self.state.store(state, Ordering::Relaxed);
    }
}

/// Shared-memory handle holding [`Frames`].
pub struct Shared(Shm);

impl Shared {
    pub const BYTES: usize = size_of::<Frames>();

    pub fn new(memory: Shm) -> Result<Self> {
        match memory.len() >= Self::BYTES {
            true => Ok(Self(memory)),
            false => Err(errno::EINVAL),
        }
    }
}

impl Deref for Shared {
    type Target = Frames;

    fn deref(&self) -> &Frames {
        // SAFETY: `Shm` is page-aligned and validated to be at least `size_of::<Frames>()` bytes.
        unsafe { &*self.0.as_ptr().cast::<Frames>() }
    }
}
