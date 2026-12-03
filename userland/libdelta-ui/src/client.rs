//! Windows on the desktop (`svc.desktop`).

use libdelta::delta_abi::{
    DESKTOP_POLL_WAIT, DesktopPacket, KeyCode, MSG_DESKTOP_CONNECT, MSG_DESKTOP_EXIT_TO_SHELL,
    MSG_DESKTOP_POLL_KEY, MSG_DESKTOP_PRESENT, SVC_DESKTOP, errno, pack_msg, unpack_msg,
};
use libdelta::{Result, Shm, exit, port_call, service_lookup};

use crate::{Canvas, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Key, and the character of [`KeyCode::Char`].
    Key(KeyCode, u8),
    /// Positions are relative to the window.
    Click {
        x: i32,
        y: i32,
        buttons: u8,
    },
    Drag {
        x: i32,
        y: i32,
        buttons: u8,
    },
    Release {
        x: i32,
        y: i32,
        buttons: u8,
    },
    /// Positive = up.
    Scroll(i8),
}

pub struct Window {
    port: usize,
    frame: Shm,
    width: usize,
}

impl Window {
    /// Opens a window for a picture of about this size. The desktop may choose a smaller one.
    pub fn open(title: &str, width: usize, height: usize) -> Result<Self> {
        let port = service_lookup(SVC_DESKTOP)?;
        let mut request = DesktopPacket::with_text(title.as_bytes());
        request.width = width as u32;
        request.height = height as u32;
        let granted = call(port, MSG_DESKTOP_CONNECT, 0, &request)?;
        request.width = granted.width;
        request.height = granted.height;
        let width = granted.width as usize;
        let frame = Shm::new(width * granted.height as usize * 4)?;
        frame.allow(port)?;
        request.shm_id = frame.id() as u64;
        call(port, MSG_DESKTOP_CONNECT, 0, &request)?;
        Ok(Self { port, frame, width })
    }

    pub fn canvas(&mut self) -> Canvas<'_> {
        Canvas::new(pixels(&mut self.frame), self.width)
    }

    /// Shows what was drawn. Returns when the picture may be changed again.
    pub fn present(&self) {
        self.present_part(Rect::new(0, 0, 0, 0));
    }

    /// Shows only `area`. An empty one means everything.
    pub fn present_part(&self, area: Rect) {
        let mut request = DesktopPacket::empty();
        request.shm_id = self.frame.id() as u64;
        if !area.is_empty() {
            let Rect { x, y, w, h } = area;
            request.set_damage(x as u32, y as u32, w as u32, h as u32);
        }
        let _ = call(self.port, MSG_DESKTOP_PRESENT, 0, &request);
    }

    /// Next event. Waits for one at most `ms` milliseconds. Ends the program when the window was
    /// closed or the desktop is gone.
    pub fn event(&self, ms: u32) -> Option<Event> {
        let mut request = DesktopPacket::empty();
        request.arg = ms.into();
        let flags = if ms > 0 { DESKTOP_POLL_WAIT } else { 0 };
        let Ok(reply) = call(self.port, MSG_DESKTOP_POLL_KEY, flags, &request) else {
            exit(0)
        };
        let (x, y) = reply.pointer_xy();
        let (x, y, buttons) = (x as i32, y as i32, reply.key_ch);
        match KeyCode::from_u8(reply.key_kind) {
            KeyCode::None => None,
            KeyCode::SessionEnd => exit(0),
            KeyCode::PointerClick => Some(Event::Click { x, y, buttons }),
            KeyCode::PointerDrag => Some(Event::Drag { x, y, buttons }),
            KeyCode::PointerRelease => Some(Event::Release { x, y, buttons }),
            KeyCode::Scroll => Some(Event::Scroll(reply.key_ch as i8)),
            key => Some(Event::Key(key, reply.key_ch)),
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let request = DesktopPacket::empty();
        let _ = call(self.port, MSG_DESKTOP_EXIT_TO_SHELL, 0, &request);
    }
}

/// Shared memory as pixels.
pub fn pixels(memory: &mut Shm) -> &mut [u32] {
    // SAFETY: every bit pattern is a valid `u32`.
    unsafe { memory.align_to_mut().1 }
}

fn call(port: usize, tag: u64, flags: u32, request: &DesktopPacket) -> Result<DesktopPacket> {
    let mut msg = pack_msg(tag, request);
    msg.flags = flags;
    let reply = unpack_msg::<DesktopPacket>(&port_call(port, &msg)?).ok_or(errno::EIO)?;
    if reply.status < 0 {
        Err(reply.status as isize)
    } else {
        Ok(reply)
    }
}
