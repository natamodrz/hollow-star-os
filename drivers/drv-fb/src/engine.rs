//! The blitter of Haswell: it copies parts of one picture to the other one, while the CPU draws what
//! is new. It sleeps when it has nothing to do, and must be woken first.

use core::hint::spin_loop;
use core::ptr::{read_volatile, write_volatile};

use libdelta::delta_abi::ScreenInfo;
use libgma::{Area, Blitter, RING};

use crate::gma::{Registers, wait};

/// Total extra GPU memory at the tail of `info.memory` (`0..64 KiB` BCS + cursor, `64..128 KiB` RCS0).
pub const EXTRA: usize = 128 << 10;
// Places inside the memory for commands.
const COUNTER: usize = RING as usize;
const TEST: usize = RING as usize + 4096;

/// In the page that wakes it. The upper half tells which bits change.
const WAKE: usize = 0x188;
/// In the page that tells whether it is awake.
const AWAKE: usize = 0x44;
const US: u32 = 1;

pub struct Engine {
    blitter: Blitter<Registers>,
    /// Pages with [`WAKE`] and [`AWAKE`].
    wake: usize,
    awake: usize,
    counter: usize,
    busy: bool,
}

impl Engine {
    /// Tests it first. `None` if the adapter has none or it does not work.
    pub fn open(screen: &ScreenInfo) -> Option<Self> {
        let info = screen.blitter;
        let [registers, wake, awake] = info.engine;
        let start = info.bytes.checked_sub(EXTRA)?;
        if registers == 0 {
            return None;
        }
        let place = info.place + start as u32;
        let ring = info.memory + start;
        set_awake(wake, true);
        // SAFETY: the kernel mapped this page.
        let answered = wait(|| unsafe { read_volatile((awake + AWAKE) as *const u32) } & US != 0);
        let hardware = Registers { registers, ring };
        let blitter = answered
            .then(|| Blitter::new(hardware, place, Some(place + COUNTER as u32)))
            .flatten();
        let Some(blitter) = blitter else {
            set_awake(wake, false);
            return None;
        };
        let mut engine = Self {
            blitter,
            wake,
            awake,
            counter: ring + COUNTER,
            busy: true,
        };
        if engine.test(ring + TEST, place + TEST as u32) {
            return Some(engine);
        }
        engine.stop();
        None
    }

    /// Copies a few rows of numbers.
    fn test(&mut self, memory: usize, place: u32) -> bool {
        const PITCH: u32 = 512;
        const POINTS: usize = 1024;
        let target = POINTS * 4;
        let point = |start: usize, i: usize| (memory + start + i * 4) as *mut u32;
        for i in 0..POINTS {
            // SAFETY: the kernel mapped this memory, and nobody else uses it.
            unsafe {
                write_volatile(point(0, i), 0x5AC3_0000 | i as u32);
                write_volatile(point(target, i), 0);
            }
        }
        let area = Area {
            x: 3,
            y: 1,
            w: 100,
            h: 6,
        };
        self.copy(place, place + target as u32, PITCH, area);
        self.finish()
            && (0..POINTS).all(|i| {
                let (x, y) = (i as u32 % (PITCH / 4), i as u32 / (PITCH / 4));
                let inside = (3..103).contains(&x) && (1..7).contains(&y);
                let expected = if inside { 0x5AC3_0000 | i as u32 } else { 0 };
                // SAFETY: as above.
                unsafe { read_volatile(point(target, i)) == expected }
            })
    }

    /// Starts a copy between two pictures. [`Self::finish`] tells whether it has worked.
    pub fn copy(&mut self, from: u32, to: u32, pitch: u32, area: Area) {
        if !self.busy {
            self.busy = true;
            set_awake(self.wake, true);
            // SAFETY: the kernel mapped this page.
            wait(|| unsafe { read_volatile((self.awake + AWAKE) as *const u32) } & US != 0);
        }
        // There are only a few copies for each picture.
        if wait(|| self.blitter.has_room()) {
            self.blitter.copy(from, to, pitch, area, None);
        }
    }

    /// Waits for the end of all copies, and lets the blitter sleep. Returns false if that takes too
    /// long.
    pub fn finish(&mut self) -> bool {
        if !self.busy {
            return true;
        }
        let copies = self.blitter.copies();
        // SAFETY: the kernel mapped this memory, and only the adapter writes there.
        let done = || unsafe { read_volatile(self.counter as *const u32) } == copies;
        // Nearly all end before the program could sleep.
        for _ in 0..20_000 {
            if done() {
                break;
            }
            spin_loop();
        }
        if !wait(done) {
            self.stop();
            return false;
        }
        self.busy = false;
        set_awake(self.wake, false);
        true
    }

    fn stop(&mut self) {
        self.blitter.stop();
        self.busy = false;
        set_awake(self.wake, false);
    }
}

fn set_awake(page: usize, on: bool) {
    // SAFETY: the kernel mapped this page.
    unsafe { write_volatile((page + WAKE) as *mut u32, US << 16 | u32::from(on)) };
}
