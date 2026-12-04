#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! Display server (`svc.fb`). Copies finished frames from shared memory to the screen that the
//! bootloader has set up. Runs in Ring 3 and can reach only the pixels.

mod gma;

use gma::Gma;
use libdelta::delta_abi::{
    FB_BLITTER, FB_CPU, FB_STOPPED, FbPacket, IpcMessage, MSG_FB_ACK, MSG_FB_GET_INFO,
    MSG_FB_PRESENT, SVC_FB, ScreenInfo, errno, pack_msg, unpack_msg,
};
use libdelta::{
    Result, Shm, port_create, port_recv, port_reply, println, screen_info, service_register,
};
use libgma::Area;

/// Frames always have 32-bit pixels: `0x00RRGGBB`.
const FRAME_BPP: u32 = 32;

struct Screen {
    info: ScreenInfo,
    /// The last frame stays mapped, because most requests use the same memory.
    frame: Option<Shm>,
    gma: Option<Gma>,
    /// `hw_active` in replies.
    state: u8,
}

impl Screen {
    fn present(&mut self, request: &FbPacket) -> Result<()> {
        let (width, height) = (self.info.width as usize, self.info.height as usize);
        let id = request.shm_id as usize;
        if self.frame.as_ref().is_none_or(|frame| frame.id() != id) {
            self.frame = None;
            self.frame = Some(Shm::open(id)?);
        }
        let frame = self.frame.as_deref().unwrap_or_default();
        if frame.len() < width * height * 4 {
            return Err(errno::EINVAL);
        }
        let [mut x, mut y, w, h] = match request.dirty.map(usize::from) {
            [_, _, 0, _] | [_, _, _, 0] => [0, 0, width, height],
            dirty => dirty,
        };
        let (mut right, mut bottom) = ((x + w).min(width), (y + h).min(height));
        if x >= right || y >= bottom {
            return Ok(());
        }
        let area = Area {
            x: x as u32,
            y: y as u32,
            w: (right - x) as u32,
            h: (bottom - y) as u32,
        };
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
        for row in y..bottom {
            let row_start = row * width * 4;
            if let Some(pixels) = frame.get(row_start + x * 4..row_start + right * 4) {
                self.draw(target, x, row, pixels);
            }
        }
        if let Some(gma) = &mut self.gma {
            gma.show(area);
        }
        Ok(())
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
    let (gma, state) = match info.blitter.registers {
        0 => (None, FB_CPU),
        _ => match Gma::open(&info) {
            Ok(gma) => (Some(gma), FB_BLITTER),
            Err(state) => (None, state),
        },
    };
    let mut screen = Screen {
        info,
        frame: None,
        gma,
        state,
    };
    let port = port_create(16)?;
    service_register(SVC_FB, port)?;
    loop {
        let msg = port_recv(port)?;
        let reply = match unpack_msg::<FbPacket>(&msg) {
            Some(mut packet) => {
                let result = match msg.tag {
                    MSG_FB_GET_INFO => Ok(()),
                    MSG_FB_PRESENT => screen.present(&packet),
                    _ => Err(errno::ENOSYS),
                };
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
