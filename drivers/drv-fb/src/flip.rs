//! Intel HD Graphics: the next picture is drawn to hidden memory, and the adapter shows it from the
//! next refresh of the screen on.

use core::ptr::{read_volatile, write_bytes, write_volatile};
use core::sync::atomic::{Ordering, fence};

use libdelta::delta_abi::{FB_BAD_MEMORY, FB_BAD_WAIT, ScreenInfo};
use libgma::Area;
use libgma::flip::{Areas, Flipper, Registers};

use crate::engine::Engine;
use crate::gma::{memory_works, wait};

struct Planes(usize);

impl Registers for Planes {
    fn read(&self, register: u32) -> u32 {
        // SAFETY: the kernel mapped the pages with the registers of all planes.
        unsafe { read_volatile((self.0 + register as usize) as *const u32) }
    }

    fn write(&mut self, register: u32, value: u32) {
        // SAFETY: as above. The adapter only gets the two places that the kernel has prepared.
        unsafe { write_volatile((self.0 + register as usize) as *mut u32, value) };
    }
}

pub struct Flip {
    flipper: Flipper<Planes>,
    /// Where the CPU sees both pictures.
    pictures: [usize; 2],
    places: [u32; 2],
    pitch: u32,
    /// Copies what the hidden picture misses, if the adapter can do that.
    engine: Option<Engine>,
}

impl Flip {
    /// Tests everything first. Returns an `FB_BAD_*` value if something does not work.
    pub fn open(screen: &ScreenInfo) -> Result<Self, u8> {
        let info = screen.blitter;
        let bytes = (screen.pitch * screen.height) as usize;
        if bytes > info.bytes || !memory_works(&info) {
            return Err(FB_BAD_MEMORY);
        }
        // SAFETY: the kernel mapped this memory, and nobody else uses it.
        unsafe { write_bytes(info.memory as *mut u8, 0, info.bytes) };
        let all = Area {
            x: 0,
            y: 0,
            w: screen.width,
            h: screen.height,
        };
        let places = [info.screen, info.place];
        let mut flip = Self {
            flipper: Flipper::new(Planes(info.registers), info.pipe, places, all),
            pictures: [screen.virt_base, info.memory],
            places,
            pitch: screen.pitch,
            engine: None,
        };
        // Shows the black picture for a moment.
        flip.draw(all);
        let mut works = flip.prepare().is_some();
        flip.show();
        works &= flip.prepare().is_some();
        flip.stop();
        works &= flip.prepare().is_some();
        if !works {
            return Err(FB_BAD_WAIT);
        }
        flip.engine = Engine::open(screen);
        Ok(flip)
    }

    pub fn copies(&self) -> bool {
        self.engine.is_some()
    }

    /// Lets the adapter copy `area` from the picture on the screen to the hidden one. Returns false
    /// if the CPU must draw it. `next` is drawn by the CPU afterwards.
    pub fn copy(&mut self, area: Area, next: Area) -> bool {
        let Some(engine) = &mut self.engine else {
            return false;
        };
        let hidden = self.flipper.hidden();
        let (from, to) = (self.places[1 - hidden], self.places[hidden]);
        engine.copy(from, to, self.pitch, area);
        if !area.touches(&next) || engine.finish() {
            return true;
        }
        self.engine = None;
        false
    }

    /// Waits for the copies of the adapter. Returns false if they did not end, and never uses it
    /// again then.
    pub fn finish(&mut self) -> bool {
        let done = self.engine.as_mut().is_none_or(Engine::finish);
        if !done {
            self.engine = None;
        }
        done
    }

    /// Waits until the hidden picture is free, and returns its address. `None` if the adapter does
    /// not change to the newest one.
    pub fn prepare(&mut self) -> Option<usize> {
        wait(|| self.flipper.is_ready()).then(|| self.pictures[self.flipper.hidden()])
    }

    /// See [`Flipper::draw`].
    pub fn draw(&mut self, area: Area) -> Areas {
        self.flipper.draw(area)
    }

    /// Shows everything that was drawn.
    pub fn show(&mut self) {
        // The pixels must arrive first.
        fence(Ordering::SeqCst);
        self.flipper.flip();
    }

    pub fn stop(&mut self) {
        self.flipper.stop();
    }
}
