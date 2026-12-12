//! Screens of Intel netbooks: the picture is first written to memory that is not shown. The
//! graphics adapter copies it to the screen at the right time, so that it is never torn.

use core::hint::spin_loop;
use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{Ordering, fence};

use libdelta::delta_abi::{
    BlitterInfo, FB_BAD_COPY, FB_BAD_MEMORY, FB_BAD_START, FB_BAD_WAIT, ScreenInfo,
};
use libdelta::{sleep, uptime_ms};
use libgma::{Area, Blitter, Hardware, Output, RING};

const PAGE: usize = 4096;
/// Longer than any copy, which can wait for the next picture.
const TIMEOUT_MS: u64 = 150;

pub struct Registers {
    pub registers: usize,
    pub ring: usize,
}

impl Hardware for Registers {
    fn read(&self, register: u32) -> u32 {
        // SAFETY: the kernel mapped the page with these registers.
        unsafe { read_volatile((self.registers + register as usize) as *const u32) }
    }

    fn write(&mut self, register: u32, value: u32) {
        // SAFETY: as above. The adapter only gets places inside its own memory.
        unsafe { write_volatile((self.registers + register as usize) as *mut u32, value) };
    }

    fn put(&mut self, offset: u32, value: u32) {
        // SAFETY: the ring has `RING` bytes.
        unsafe { write_volatile((self.ring + offset as usize) as *mut u32, value) };
    }

    fn finish_writes(&mut self) {
        fence(Ordering::SeqCst);
        // Waits until they have left the chipset, too.
        // SAFETY: as above.
        unsafe { read_volatile(self.ring as *const u32) };
    }
}

pub struct Gma {
    blitter: Blitter<Registers>,
    info: BlitterInfo,
    pitch: u32,
    output: Output,
    /// Part of the screen that is being copied.
    pending: Option<Area>,
}

impl Gma {
    /// Tests everything first. Returns an `FB_BAD_*` value if something does not work.
    pub fn open(screen: &ScreenInfo) -> Result<Self, u8> {
        let info = screen.blitter;
        let frame = (screen.pitch * screen.height) as usize;
        let ring = frame.next_multiple_of(PAGE);
        if ring + RING as usize + 2 * PAGE > info.bytes || !memory_works(&info) {
            return Err(FB_BAD_MEMORY);
        }
        // SAFETY: the kernel mapped this memory, and nobody else uses it.
        unsafe { core::ptr::write_bytes(info.memory as *mut u8, 0, info.bytes) };
        let hardware = Registers {
            registers: info.registers,
            ring: info.memory + ring,
        };
        let blitter = Blitter::new(hardware, info.place + ring as u32, None).ok_or(FB_BAD_START)?;
        let mut gma = Self {
            blitter,
            info,
            pitch: screen.pitch,
            output: Output {
                pipe: info.pipe,
                rows: screen.height,
            },
            pending: None,
        };
        let result = gma.test(ring + RING as usize, screen.height);
        if result.is_err() {
            gma.blitter.stop();
        }
        result.map(|()| gma)
    }

    /// Copies a few pixels, at once and after waiting for the screen.
    fn test(&mut self, target: usize, rows: u32) -> Result<(), u8> {
        const PIXELS: usize = 16;
        let row = Area {
            x: 0,
            y: 0,
            w: PIXELS as u32,
            h: 1,
        };
        let memory = self.info.memory;
        let pixel = |start: usize, i: usize| (memory + start + i * 4) as *mut u32;
        for i in 0..PIXELS {
            // SAFETY: `open` has checked that there is memory for this, and cleared it.
            unsafe { write_volatile(pixel(0, i), 0xA5C3_0F00 + i as u32) };
        }
        fence(Ordering::SeqCst);
        let place = self.info.place;
        self.blitter
            .copy(place, place + target as u32, self.pitch, row, None);
        if !self.finish() {
            return Err(FB_BAD_COPY);
        }
        // SAFETY: as above.
        let same = |i| unsafe { read_volatile(pixel(target, i)) } == 0xA5C3_0F00 + i as u32;
        if !(0..PIXELS).all(same) {
            return Err(FB_BAD_COPY);
        }
        // The copy of a black picture to itself is not visible.
        let all = Area {
            x: 0,
            y: 0,
            w: 1,
            h: rows,
        };
        self.blitter
            .copy(place, place, self.pitch, all, Some(self.output));
        if self.finish() {
            Ok(())
        } else {
            Err(FB_BAD_WAIT)
        }
    }

    /// Waits for the end of all copies. Returns false if that takes too long.
    fn finish(&mut self) -> bool {
        self.pending = None;
        wait(|| !self.blitter.is_busy())
    }

    /// Where to write the pixels of an area before [`Self::show`]. `None` if the adapter hangs.
    pub fn prepare(&mut self, area: Area) -> Option<usize> {
        let touches = |pending: Area| pending.touches(&area);
        let ready = match self.pending {
            // What is being copied must not change.
            Some(pending) if touches(pending) => self.finish(),
            _ => wait(|| self.blitter.has_room()),
        };
        ready.then_some(self.info.memory)
    }

    /// Lets the adapter copy an area to the screen.
    pub fn show(&mut self, area: Area) {
        let (from, to) = (self.info.place, self.info.screen);
        self.blitter
            .copy(from, to, self.pitch, area, Some(self.output));
        let pending = self.pending.filter(|_| self.blitter.is_busy());
        self.pending = Some(pending.map_or(area, |pending| pending.union(&area)));
    }

    pub fn stop(&mut self) {
        self.blitter.stop();
    }
}

/// Whether the memory keeps different values in all pages.
pub fn memory_works(info: &BlitterInfo) -> bool {
    let pages = info.bytes / PAGE;
    let place = |page: usize| (info.memory + page * PAGE) as *mut u32;
    let value = |page: usize| 0x5A00_0000 | page as u32;
    for page in 0..pages {
        // SAFETY: the kernel mapped this memory, and nobody else uses it.
        unsafe { write_volatile(place(page), value(page)) };
    }
    fence(Ordering::SeqCst);
    // SAFETY: as above.
    (0..pages).all(|page| unsafe { read_volatile(place(page)) } == value(page))
}

pub fn wait(ready: impl Fn() -> bool) -> bool {
    // Most copies end before the program could sleep.
    for _ in 0..2000 {
        if ready() {
            return true;
        }
        spin_loop();
    }
    let end = uptime_ms() + TIMEOUT_MS;
    while uptime_ms() < end {
        if ready() {
            return true;
        }
        sleep(1);
    }
    ready()
}
