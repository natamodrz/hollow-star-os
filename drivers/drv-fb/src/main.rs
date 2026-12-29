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
use libdelta::delta_abi::gpu::{
    GPU_CAP_CURSOR, GPU_CAP_MODES, GPU_CAP_VSYNC, GPU_MODE_VSYNC, GPU_PRESENT_MORE,
    GPU_PRESENT_VSYNC, GpuPresentPacket,
};
use libdelta::delta_abi::{
    BlitterInfo, FB_BLITTER, FB_CPU, FB_EXTERNAL_GPU, FB_FLIP, FB_FLIP_3D, FB_FLIP_COPY, FB_MORE,
    FB_STOPPED, FbPacket, IpcMessage, MSG_FB_ACK, MSG_FB_CURSOR_IMAGE, MSG_FB_CURSOR_MOVE,
    MSG_FB_GET_INFO, MSG_FB_GPU_3D_DRAW, MSG_FB_GPU_3D_PING, MSG_FB_PRESENT, MSG_FB_SET_MODE,
    MSG_FB_SET_POSITION, SVC_FB, ScreenInfo, errno, pack_msg, unpack_msg,
};
use libdelta::{
    Result, Shm, gpu, port_create, port_recv, port_reply, println, process_user, screen_info,
    service_register, shm_allow_port, uptime_ms,
};
use libgma::Area;

/// Frames always have 32-bit pixels: `0x00RRGGBB`.
const FRAME_BPP: u32 = 32;
/// Minimum interval (ms) between retries when probing for an external `svc.gpu` driver.
const GPU_PROBE_INTERVAL_MS: u64 = 1000;

struct ExternalGpu {
    port: usize,
    caps: u32,
    /// Scanout staging buffer owned by `drv-fb` and authorised for `svc.gpu`.
    frame: Option<Shm>,
    /// 64×64 ARGB32 cursor staging buffer owned by `drv-fb` and authorised for `svc.gpu`.
    cursor: Option<Shm>,
}

struct Screen {
    info: ScreenInfo,
    /// The last frame stays mapped, because most requests use the same memory.
    frame: Option<Shm>,
    gma: Option<Gma>,
    flip: Option<Flip>,
    /// Optional external `svc.gpu` driver backend. `drv-fb` retains `svc.fb` ownership and falls
    /// back automatically to the built-in display path if `svc.gpu` fails or disconnects.
    gpu: Option<ExternalGpu>,
    /// Last `uptime_ms()` when we probed `svc.gpu`.
    gpu_probe_ms: u64,
    /// Built-in `hw_active` state restored if the external GPU driver disconnects.
    base_state: u8,
    /// `hw_active` in replies.
    state: u8,
    /// How far the picture is moved to the right and down.
    shift: [i32; 2],
}

impl Screen {
    /// Checks whether an external `svc.gpu` driver with display scanout (`GPU_CAP_VSYNC`) is
    /// available and attaches to it. Throttled to once per second when none is present.
    fn probe_gpu(&mut self) {
        if self.gpu.is_some() {
            return;
        }
        let now = uptime_ms();
        if self.gpu_probe_ms != 0 && now.saturating_sub(self.gpu_probe_ms) < GPU_PROBE_INTERVAL_MS {
            return;
        }
        self.gpu_probe_ms = now;
        let Ok(port) = gpu::port() else {
            return;
        };
        let Ok(adapter) = gpu::adapter_on(port) else {
            return;
        };
        if adapter.caps & GPU_CAP_VSYNC == 0 {
            return;
        }
        println!(
            "[fb]     External GPU driver attached: {} ({})",
            adapter.name_str(),
            adapter.driver_str()
        );
        self.gpu = Some(ExternalGpu {
            port,
            caps: adapter.caps,
            frame: None,
            cursor: None,
        });
        self.state = FB_EXTERNAL_GPU;
    }

    /// Detaches a failed external `svc.gpu` driver and restores built-in VBE/GOP/Intel output.
    fn drop_gpu(&mut self, reason: isize) {
        if self.gpu.take().is_some() {
            println!("[fb]     External GPU driver failed ({reason}), falling back to built-in");
            self.state = self.base_state;
            self.gpu_probe_ms = uptime_ms();
        }
    }

    fn present(&mut self, request: &FbPacket) -> Result<()> {
        self.probe_gpu();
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
        let more = request._pad[0] & FB_MORE != 0;
        if self.gpu.is_some() {
            match self.present_external(request.dirty, more) {
                Ok(()) => return Ok(()),
                Err(e) => self.drop_gpu(e),
            }
        }
        let area = match request.dirty.map(i32::from) {
            [_, _, 0, _] | [_, _, _, 0] => [0, 0, width as i32, height as i32],
            [x, y, w, h] => {
                let [right, down] = self.shift;
                let (left, top) = ((x + right).max(0), (y + down).max(0));
                [left, top, x + right + w - left, y + down + h - top]
            }
        };
        self.show(area, more);
        Ok(())
    }

    /// Copies the updated region into `drv-fb`'s own staging `Shm` and forwards it to `svc.gpu`.
    fn present_external(&mut self, dirty: [u16; 4], more: bool) -> Result<()> {
        let (width, height) = (self.info.width as usize, self.info.height as usize);
        let bytes = width * height * 4;
        let src = self.frame.as_deref().ok_or(errno::EINVAL)?;
        let gpu_dev = self.gpu.as_mut().ok_or(errno::ENODEV)?;
        let mut full = dirty[2] == 0 || dirty[3] == 0;
        if gpu_dev.frame.as_ref().is_none_or(|f| f.len() < bytes) {
            let buf = Shm::new(bytes)?;
            shm_allow_port(buf.id(), gpu_dev.port)?;
            gpu_dev.frame = Some(buf);
            full = true;
        }
        let dst = gpu_dev.frame.as_mut().ok_or(errno::ENOMEM)?;
        let shm_id = dst.id() as u32;
        if full {
            dst[..bytes].copy_from_slice(&src[..bytes]);
        } else {
            let x0 = usize::from(dirty[0]).min(width);
            let y0 = usize::from(dirty[1]).min(height);
            let x1 = x0.saturating_add(usize::from(dirty[2])).min(width);
            let y1 = y0.saturating_add(usize::from(dirty[3])).min(height);
            let row_bytes = (x1 - x0) * 4;
            if row_bytes > 0 {
                for row in y0..y1 {
                    let off = (row * width + x0) * 4;
                    dst[off..off + row_bytes].copy_from_slice(&src[off..off + row_bytes]);
                }
            }
        }
        let pkt = GpuPresentPacket {
            shm_id,
            width: width as u16,
            height: height as u16,
            dirty: if full { [0; 4] } else { dirty },
            flags: GPU_PRESENT_VSYNC | if more { GPU_PRESENT_MORE } else { 0 },
            shift: [self.shift[0] as i16, self.shift[1] as i16],
            status: 0,
        };
        gpu::present_on(gpu_dev.port, &pkt)
    }

    fn set_mode(&mut self, width: u32, height: u32) -> Result<()> {
        self.probe_gpu();
        if let Some(gpu_dev) = &mut self.gpu
            && gpu_dev.caps & GPU_CAP_MODES != 0
        {
            gpu_dev.frame = None;
            let port = gpu_dev.port;
            match gpu::set_mode_on(port, width, height, 0, GPU_MODE_VSYNC) {
                Ok(m) => {
                    self.info.width = m.width;
                    self.info.height = m.height;
                    self.info.pitch = if m.pitch != 0 { m.pitch } else { m.width * 4 };
                    return Ok(());
                }
                Err(e) if e == errno::EINVAL || e == errno::EOPNOTSUPP => return Err(e),
                Err(e) => self.drop_gpu(e),
            }
        }
        mode::set(&mut self.info, width, height)
    }

    fn set_cursor_image(&mut self, shm_id: usize) -> Result<()> {
        if let Some(gpu_dev) = &mut self.gpu
            && gpu_dev.caps & GPU_CAP_CURSOR != 0
        {
            let src = Shm::open(shm_id)?;
            let len = src.len();
            if gpu_dev.cursor.as_ref().is_none_or(|c| c.len() < len) {
                let buf = Shm::new(len.max(64 * 64 * 4))?;
                shm_allow_port(buf.id(), gpu_dev.port)?;
                gpu_dev.cursor = Some(buf);
            }
            let dst = gpu_dev.cursor.as_mut().ok_or(errno::ENOMEM)?;
            dst[..len].copy_from_slice(&src[..len]);
            let dst_id = dst.id() as u32;
            let port = gpu_dev.port;
            match gpu::set_cursor_image_on(port, dst_id, 0, 0) {
                Ok(()) => return Ok(()),
                Err(e) if e == errno::EINVAL || e == errno::EOPNOTSUPP => return Err(e),
                Err(e) => self.drop_gpu(e),
            }
        }
        if let Some(flip) = &mut self.flip {
            let buf = Shm::open(shm_id)?;
            if flip.set_cursor_image(&buf) {
                Ok(())
            } else {
                Err(errno::EINVAL)
            }
        } else {
            Err(errno::ENODEV)
        }
    }

    fn move_cursor(&mut self, x: i32, y: i32, visible: bool) -> Result<()> {
        if let Some(gpu_dev) = &self.gpu
            && gpu_dev.caps & GPU_CAP_CURSOR != 0
        {
            let port = gpu_dev.port;
            match gpu::move_cursor_on(port, x, y, visible) {
                Ok(()) => return Ok(()),
                Err(e) if e == errno::EINVAL || e == errno::EOPNOTSUPP => return Err(e),
                Err(e) => self.drop_gpu(e),
            }
        }
        if let Some(flip) = &mut self.flip {
            if flip.move_cursor(x, y, visible) {
                Ok(())
            } else {
                Err(errno::ENODEV)
            }
        } else {
            Err(errno::ENODEV)
        }
    }

    /// Moves the picture and shows all of it again.
    fn set_position(&mut self, request: &FbPacket) {
        let [right, down, ..] = request.dirty.map(|way| i32::from(way as i16));
        let (w, h) = (self.info.width as i32, self.info.height as i32);
        let shift = [right.clamp(-w / 4, w / 4), down.clamp(-h / 4, h / 4)];
        if core::mem::replace(&mut self.shift, shift) != shift && self.frame.is_some() {
            if self.gpu.is_some() {
                if let Err(e) = self.present_external([0; 4], false) {
                    self.drop_gpu(e);
                    self.show([0, 0, w, h], false);
                }
            } else {
                self.show([0, 0, w, h], false);
            }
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
        gpu: None,
        gpu_probe_ms: 0,
        base_state: state,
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
                    MSG_FB_GET_INFO => {
                        screen.probe_gpu();
                        Ok(())
                    }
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
                        screen.set_mode(packet.width, packet.height)
                    }
                    MSG_FB_SET_POSITION => {
                        screen.set_position(&packet);
                        Ok(())
                    }
                    MSG_FB_CURSOR_IMAGE => screen.set_cursor_image(packet.shm_id as usize),
                    MSG_FB_CURSOR_MOVE => {
                        let [x, y, visible, _] = packet.dirty;
                        let [sx, sy] = screen.shift;
                        screen.move_cursor(
                            i32::from(x as i16) + sx,
                            i32::from(y as i16) + sy,
                            visible != 0,
                        )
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
