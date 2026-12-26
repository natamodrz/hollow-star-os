#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! Display server (`svc.fb`). Copies finished frames from shared memory to the screen that the
//! bootloader has set up. Runs in Ring 3 and can reach only the pixels.

mod engine;
mod flip;
mod gma;
mod mode;
mod render;

use flip::Flip;
use gma::Gma;
use libdelta::delta_abi::{
    BlitterInfo, FB_BLITTER, FB_CPU, FB_FLIP, FB_FLIP_3D, FB_FLIP_COPY, FB_MORE, FB_STOPPED,
    FbPacket, IpcMessage, MSG_FB_ACK, MSG_FB_CURSOR_IMAGE, MSG_FB_CURSOR_MOVE, MSG_FB_GET_INFO,
    MSG_FB_GPU_3D_DRAW, MSG_FB_GPU_3D_PING, MSG_FB_PRESENT, MSG_FB_SET_MODE, MSG_FB_SET_POSITION,
    SVC_FB, ScreenInfo, errno, pack_msg, unpack_msg,
};
use libdelta::{
    Result, Shm, port_create, port_recv, port_reply, println, process_user, screen_info,
    service_register,
};
use libgma::Area;

/// Frames always have 32-bit pixels: `0x00RRGGBB`.
const FRAME_BPP: u32 = 32;

struct Screen {
    info: ScreenInfo,
    /// The last frame stays mapped, because most requests use the same memory.
    frame: Option<Shm>,
    gma: Option<Gma>,
    flip: Option<Flip>,
    /// `hw_active` in replies.
    state: u8,
    /// How far the picture is moved to the right and down.
    shift: [i32; 2],
}

impl Screen {
    fn present(&mut self, request: &FbPacket) -> Result<()> {
        let (width, height) = (self.info.width as usize, self.info.height as usize);
        let id = request.shm_id as usize;
        if self.frame.as_ref().is_none_or(|frame| frame.id() != id) {
            self.frame = None;
            self.frame = Some(Shm::open(id)?);
        }
        if self.frame.as_ref().map_or(0, |frame| frame.len()) < width * height * 4 {
            self.frame = None;
            return Err(errno::EINVAL);
        }
        let area = match request.dirty.map(i32::from) {
            [_, _, 0, _] | [_, _, _, 0] => [0, 0, width as i32, height as i32],
            [x, y, w, h] => {
                let [right, down] = self.shift;
                let (left, top) = ((x + right).max(0), (y + down).max(0));
                [left, top, x + right + w - left, y + down + h - top]
            }
        };
        self.show(area, request._pad[0] & FB_MORE != 0);
        Ok(())
    }

    /// Moves the picture and shows all of it again.
    fn set_position(&mut self, request: &FbPacket) {
        let [right, down, ..] = request.dirty.map(|way| i32::from(way as i16));
        let (w, h) = (self.info.width as i32, self.info.height as i32);
        let shift = [right.clamp(-w / 4, w / 4), down.clamp(-h / 4, h / 4)];
        if core::mem::replace(&mut self.shift, shift) != shift && self.frame.is_some() {
            self.show([0, 0, w, h], false);
        }
    }

    /// Brings an area of the screen up to date. `more`: other areas of the same picture follow.
    fn show(&mut self, [x, y, w, h]: [i32; 4], more: bool) {
        let frame = self.frame.take();
        self.show_frame(frame.as_deref().unwrap_or_default(), [x, y, w, h], more);
        self.frame = frame;
    }

    fn show_frame(&mut self, frame: &[u8], [x, y, w, h]: [i32; 4], more: bool) {
        let (width, height) = (self.info.width as usize, self.info.height as usize);
        let (mut right, mut bottom) = (
            (x + w).clamp(0, width as i32) as usize,
            (y + h).clamp(0, height as i32) as usize,
        );
        let (mut x, mut y) = (x as usize, y as usize);
        if x >= right || y >= bottom {
            if !more && let Some(flip) = &mut self.flip {
                flip.show();
            }
            return;
        }
        let area = Area {
            x: x as u32,
            y: y as u32,
            w: (right - x) as u32,
            h: (bottom - y) as u32,
        };
        if let Some(mut flip) = self.flip.take() {
            if let Some(memory) = flip.prepare() {
                let missing = flip.draw(area);
                for other in missing {
                    if !flip.copy(other, area) {
                        self.copy(memory, frame, other);
                    }
                }
                self.copy(memory, frame, area);
                if !flip.finish() {
                    // Nobody knows how much of the copies has arrived.
                    for other in missing.chain([area]) {
                        self.copy(memory, frame, other);
                    }
                }
                if matches!(self.state, FB_FLIP_COPY | FB_FLIP_3D) && !flip.copies() {
                    println!("[fb]     The blitter hangs, the CPU copies now");
                    self.state = FB_FLIP;
                }
                if !more {
                    flip.show();
                }
                self.flip = Some(flip);
                return;
            }
            println!("[fb]     The adapter does not change pictures, the CPU draws now");
            flip.stop();
            self.state = FB_STOPPED;
            // The first picture may be older.
            (x, y, right, bottom) = (0, 0, width, height);
        }
        let mut target = self.info.virt_base;
        if let Some(gma) = &mut self.gma {
            match gma.prepare(area) {
                Some(memory) => target = memory,
                None => {
                    println!("[fb]     The blitter hangs, the CPU draws now");
                    gma.stop();
                    (self.gma, self.state) = (None, FB_STOPPED);
                    // Earlier areas may be missing.
                    (x, y, right, bottom) = (0, 0, width, height);
                }
            }
        }
        let all = Area {
            x: x as u32,
            y: y as u32,
            w: (right - x) as u32,
            h: (bottom - y) as u32,
        };
        self.copy(target, frame, all);
        if let Some(gma) = &mut self.gma {
            gma.show(area);
        }
    }

    /// Copies an area of the screen from `frame` to a picture at `target`. Where the frame does not
    /// reach because it was moved, the screen gets black.
    fn copy(&self, target: usize, frame: &[u8], area: Area) {
        const BLACK: [u8; 1024] = [0; 1024];
        let (width, height) = (self.info.width as i32, self.info.height as i32);
        let [x, y, w, h] = [area.x, area.y, area.w, area.h].map(|value| value as i32);
        let [shift, down] = self.shift;
        for row in y..y + h {
            // The part of the row that the frame has.
            let from = shift.clamp(x, x + w);
            let to = (width + shift).clamp(from, x + w);
            let (from, to) = match (0..height).contains(&(row - down)) {
                true => (from, to),
                false => (x, x),
            };
            for (mut at, end) in [(x, from), (to, x + w)] {
                while at < end {
                    let count = (end - at).min(256);
                    self.draw(
                        target,
                        at as usize,
                        row as usize,
                        &BLACK[..count as usize * 4],
                    );
                    at += count;
                }
            }
            if from < to {
                let start = (((row - down) * width + from - shift) * 4) as usize;
                if let Some(pixels) = frame.get(start..start + (to - from) as usize * 4) {
                    self.draw(target, from as usize, row as usize, pixels);
                }
            }
        }
    }

    /// Writes 32-bit pixels to a picture at `target`, starting at column `x`. They must fit into the
    /// row.
    fn draw(&self, target: usize, x: usize, y: usize, pixels: &[u8]) {
        let bytes = self.info.bpp.div_ceil(8) as usize;
        let start = target + y * self.info.pitch as usize + x * bytes;
        if self.info.bpp == 32 && self.info.colors == [[16, 8], [8, 8], [0, 8]] {
            // SAFETY: `target` is the screen or a copy of the same size, and the pixels lie inside this row.
            unsafe {
                core::ptr::copy_nonoverlapping(pixels.as_ptr(), start as *mut u8, pixels.len());
            }
            return;
        }
        for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let [blue, green, red, _] = *pixel;
            let mut value = 0;
            for (color, [shift, bits]) in [red, green, blue].into_iter().zip(self.info.colors) {
                value |= u32::from(color) >> (8 - bits.min(8)) << (shift & 31);
            }
            // SAFETY: as above.
            unsafe {
                let target = (start + i * bytes) as *mut u8;
                core::ptr::copy_nonoverlapping(value.to_le_bytes().as_ptr(), target, bytes);
            }
        }
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    serve().map_or(1, |()| 0)
}

fn serve() -> Result<()> {
    let info = screen_info()?;
    if !(15..=32).contains(&info.bpp) {
        return Err(errno::ENODEV);
    }
    let (gma, flip, state) = match info.blitter {
        BlitterInfo { registers: 0, .. } => (None, None, FB_CPU),
        BlitterInfo { flips: 0, .. } => match Gma::open(&info) {
            Ok(gma) => (Some(gma), None, FB_BLITTER),
            Err(state) => (None, None, state),
        },
        _ => match Flip::open(&info) {
            Ok(flip) if flip.copies() && flip.has_3d() => (None, Some(flip), FB_FLIP_3D),
            Ok(flip) if flip.copies() => (None, Some(flip), FB_FLIP_COPY),
            Ok(flip) => (None, Some(flip), FB_FLIP),
            Err(state) => (None, None, state),
        },
    };
    match state {
        FB_CPU => {}
        FB_BLITTER => println!("[fb]     The blitter copies pictures"),
        FB_FLIP_3D => {
            println!("[fb]     Two pictures, blitter, and Haswell 3D engine (RCS0) ready")
        }
        FB_FLIP_COPY => println!("[fb]     Two pictures, in time with the screen, and the blitter"),
        FB_FLIP => println!("[fb]     Two pictures, in time with the screen"),
        _ => println!("[fb]     The adapter does not work ({state}), the CPU draws"),
    }
    let mut screen = Screen {
        info,
        frame: None,
        gma,
        flip,
        state,
        shift: [0; 2],
    };
    let port = port_create(16)?;
    service_register(SVC_FB, port)?;
    loop {
        let msg = port_recv(port)?;
        let reply = match unpack_msg::<FbPacket>(&msg) {
            Some(mut packet) => {
                let result = match msg.tag {
                    MSG_FB_GET_INFO => Ok(()),
                    // Only the desktop changes what is on the screen. Another program could draw
                    // over the question of Guardian.
                    MSG_FB_PRESENT | MSG_FB_SET_MODE | MSG_FB_SET_POSITION
                    | MSG_FB_CURSOR_IMAGE | MSG_FB_CURSOR_MOVE
                        if process_user(msg.sender_pid as usize) != Ok(0) =>
                    {
                        Err(errno::EPERM)
                    }
                    MSG_FB_PRESENT => screen.present(&packet),
                    MSG_FB_SET_MODE => {
                        // The frame is too small or large now.
                        (screen.frame, screen.shift) = (None, [0; 2]);
                        mode::set(&mut screen.info, packet.width, packet.height)
                    }
                    MSG_FB_SET_POSITION => {
                        screen.set_position(&packet);
                        Ok(())
                    }
                    MSG_FB_CURSOR_IMAGE => {
                        if let Some(flip) = &mut screen.flip {
                            let shm = Shm::open(packet.shm_id as usize);
                            match shm {
                                Ok(buf) if flip.set_cursor_image(&buf) => Ok(()),
                                Ok(_) => Err(errno::EINVAL),
                                Err(e) => Err(e),
                            }
                        } else {
                            Err(errno::ENODEV)
                        }
                    }
                    MSG_FB_CURSOR_MOVE => {
                        if let Some(flip) = &mut screen.flip {
                            let [x, y, visible, _] = packet.dirty;
                            let [sx, sy] = screen.shift;
                            if flip.move_cursor(
                                i32::from(x as i16) + sx,
                                i32::from(y as i16) + sy,
                                visible != 0,
                            ) {
                                Ok(())
                            } else {
                                Err(errno::ENODEV)
                            }
                        } else {
                            Err(errno::ENODEV)
                        }
                    }
                    MSG_FB_GPU_3D_PING => {
                        if let Some(flip) = &mut screen.flip {
                            if flip.ping_3d() {
                                Ok(())
                            } else {
                                if screen.state == FB_FLIP_3D {
                                    screen.state =
                                        if flip.copies() { FB_FLIP_COPY } else { FB_FLIP };
                                }
                                Err(errno::ENODEV)
                            }
                        } else {
                            Err(errno::ENODEV)
                        }
                    }
                    MSG_FB_GPU_3D_DRAW => {
                        if let Some(flip) = &mut screen.flip {
                            match Shm::open(packet.shm_id as usize) {
                                Ok(mut buf) => {
                                    if flip.draw_3d(&screen.info, &mut buf) {
                                        Ok(())
                                    } else {
                                        if screen.state == FB_FLIP_3D && !flip.has_3d() {
                                            screen.state =
                                                if flip.copies() { FB_FLIP_COPY } else { FB_FLIP };
                                        }
                                        Err(errno::ENODEV)
                                    }
                                }
                                Err(e) => Err(e),
                            }
                        } else {
                            Err(errno::ENODEV)
                        }
                    }
                    _ => Err(errno::ENOSYS),
                };
                let info = &screen.info;
                packet.width = info.width;
                packet.height = info.height;
                packet.pitch = info.width * 4;
                packet.bpp = FRAME_BPP;
                packet.shm_bytes = info.width * info.height * 4;
                packet.hw_active = screen.state;
                packet.status = result.err().unwrap_or(0) as i32;
                pack_msg(MSG_FB_ACK, &packet)
            }
            None => IpcMessage::new(MSG_FB_ACK),
        };
        let _ = port_reply(&msg, &reply);
    }
}
