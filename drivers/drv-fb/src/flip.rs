//! Intel HD Graphics: the next picture is drawn to hidden memory, and the adapter shows it from the
//! next refresh of the screen on.

use core::ptr::{read_volatile, write_bytes, write_volatile};
use core::sync::atomic::{Ordering, fence};

use libdelta::delta_abi::{FB_BAD_MEMORY, FB_BAD_WAIT, ScreenInfo};
use libgma::Area;
use libgma::cursor::{CURSOR_BYTES, CursorPlane};
use libgma::flip::{Areas, Flipper, Registers};

use crate::engine::{EXTRA, Engine};
use crate::gma::{memory_works, wait};
use crate::render::Render3d;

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
    /// Haswell 3D Render Command Streamer (`RCS0`), if active and fence-verified.
    render: Option<Render3d>,
    /// Hardware 64×64 ARGB cursor plane + its CPU-accessible 16 KiB buffer in `info.memory`.
    cursor: Option<(CursorPlane<Planes>, usize)>,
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
            render: None,
            cursor: None,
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
        flip.render = Render3d::open(screen);
        // Place the 16 KiB 64×64 ARGB cursor buffer at `+32 KiB` inside `EXTRA` (128 KiB at the
        // tail of `info.memory`), between the BCS ring (`0..32 KiB`) and RCS0 (`64..128 KiB`).
        const CURSOR_OFF: usize = 32 << 10;
        if let Some(extra_start) = info.bytes.checked_sub(EXTRA)
            && bytes <= extra_start
        {
            let cur_cpu = info.memory + extra_start + CURSOR_OFF;
            let cur_gpu = info.place + (extra_start + CURSOR_OFF) as u32;
            flip.cursor = Some((
                CursorPlane::new(Planes(info.registers), info.pipe, cur_gpu),
                cur_cpu,
            ));
        }
        Ok(flip)
    }

    pub fn copies(&self) -> bool {
        self.engine.is_some()
    }

    pub fn has_3d(&self) -> bool {
        self.render.is_some()
    }

    /// Runs a live `PIPE_CONTROL` fence ping on the Haswell 3D `RCS0` engine.
    pub fn ping_3d(&mut self) -> bool {
        let Some(render) = &mut self.render else {
            return false;
        };
        if render.ping() {
            true
        } else {
            render.stop();
            self.render = None;
            false
        }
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
        if let Some(render) = &mut self.render {
            render.stop();
        }
        if let Some((cursor, _)) = &mut self.cursor {
            cursor.hide();
        }
        self.flipper.stop();
    }

    /// Uploads a 64×64 ARGB32 cursor bitmap (`CURSOR_BYTES` bytes) into the hardware cursor buffer.
    pub fn set_cursor_image(&mut self, pixels: &[u8]) -> bool {
        let Some((cursor, buf)) = &mut self.cursor else {
            return false;
        };
        if pixels.len() < CURSOR_BYTES {
            return false;
        }
        // SAFETY: `buf` points to the dedicated 16 KiB cursor buffer inside `info.memory`.
        unsafe {
            core::ptr::copy_nonoverlapping(pixels.as_ptr(), *buf as *mut u8, CURSOR_BYTES);
        }
        fence(Ordering::SeqCst);
        cursor.commit_image();
        true
    }

    /// Moves or hides the hardware cursor plane without redrawing the framebuffer.
    pub fn move_cursor(&mut self, x: i32, y: i32, visible: bool) -> bool {
        let Some((cursor, _)) = &mut self.cursor else {
            return false;
        };
        cursor.move_to(x, y, visible);
        true
    }

    /// Safe `MSG_FB_GPU_3D_DRAW` entrypoint: verifies `RCS0` liveness via `PIPE_CONTROL` without
    /// touching the live display flip buffers, returning `false` so callers fall back to CPU
    /// rasterization until a dedicated offscreen GGTT render surface is allocated.
    pub fn draw_3d(&mut self, _screen: &ScreenInfo, _shm: &mut [u8]) -> bool {
        let _ = self.ping_3d();
        false
    }
}
