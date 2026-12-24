//! Windows on the desktop (`svc.desktop`). This program has several, each with a number.

use core::ffi::{c_int, c_void};

use libdelta::delta_abi::{
    DESKTOP_ASKS_CLOSE, DESKTOP_BORDERLESS, DESKTOP_POLL_ALL, DESKTOP_PRESENT_LATER,
    DESKTOP_RESIZABLE, DesktopPacket, KeyCode, MSG_DESKTOP_CONNECT, MSG_DESKTOP_EXIT_TO_SHELL,
    MSG_DESKTOP_MOVE, MSG_DESKTOP_POLL_KEY, MSG_DESKTOP_PRESENT, SVC_DESKTOP, errno, pack_msg,
    unpack_msg,
};
use libdelta::{Result, Shm, port_call, service_lookup};

use crate::sys;

fn call(tag: u64, flags: u32, request: &DesktopPacket) -> Result<DesktopPacket> {
    let mut message = pack_msg(tag, request);
    message.flags = flags;
    let reply = port_call(service_lookup(SVC_DESKTOP)?, &message)?;
    let reply = unpack_msg::<DesktopPacket>(&reply).ok_or(errno::EIO)?;
    match reply.status {
        status if status < 0 => Err(status as isize),
        _ => Ok(reply),
    }
}

/// What the desktop reports, in the bytes that go through the pipe from the second thread.
pub struct Input {
    pub window: u8,
    pub kind: KeyCode,
    pub ch: u8,
    pub x: i32,
    pub y: i32,
}

impl Input {
    pub const SIZE: usize = 12;

    pub fn read(bytes: &[u8; Self::SIZE]) -> Self {
        let word = |at: usize| {
            i32::from_ne_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
        };
        Self {
            window: bytes[0],
            kind: KeyCode::from_u8(bytes[1]),
            ch: bytes[2],
            x: word(4),
            y: word(8),
        }
    }
}

/// The second thread: waits for events of all windows and writes them to the pipe `fd`.
pub extern "C" fn listen(fd: *mut c_void) -> *mut c_void {
    let fd = fd as usize as c_int;
    let mut request = DesktopPacket::empty();
    request.arg = 10_000;
    loop {
        let mut bytes = [0; Input::SIZE];
        match call(MSG_DESKTOP_POLL_KEY, DESKTOP_POLL_ALL, &request) {
            Ok(reply) if reply.key_kind == KeyCode::None as u8 => continue,
            Ok(reply) => {
                let (x, y) = reply.pointer_xy();
                bytes[..3].copy_from_slice(&[reply.width as u8, reply.key_kind, reply.key_ch]);
                bytes[4..8].copy_from_slice(&x.to_ne_bytes());
                bytes[8..].copy_from_slice(&y.to_ne_bytes());
            }
            // Without a desktop there is nothing to do.
            Err(_) => bytes[1] = KeyCode::SessionEnd as u8,
        }
        if !sys::write_all(fd, &bytes) || bytes[1] == KeyCode::SessionEnd as u8 {
            return core::ptr::null_mut();
        }
    }
}

/// How a window is asked for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Style {
    pub resizable: bool,
    pub fullscreen: bool,
}

impl Style {
    fn flags(self) -> u32 {
        let mut flags = DESKTOP_ASKS_CLOSE;
        if self.resizable {
            flags |= DESKTOP_RESIZABLE;
        }
        if self.fullscreen {
            flags |= DESKTOP_BORDERLESS;
        }
        flags
    }
}

/// Text of at most 64 bytes, without half a letter at its end.
fn short(title: &str) -> &[u8] {
    let most = (0..=title.len().min(64)).rev();
    let end = most.into_iter().find(|end| title.is_char_boundary(*end));
    &title.as_bytes()[..end.unwrap_or(0)]
}

/// Size of the largest window, or of the whole screen.
pub fn room(fullscreen: bool) -> Option<(i32, i32)> {
    let style = Style {
        resizable: true,
        fullscreen,
    };
    let reply = call(MSG_DESKTOP_CONNECT, style.flags(), &DesktopPacket::empty()).ok()?;
    Some((reply.width as i32, reply.height as i32))
}

pub struct Window {
    pub number: u8,
    pub width: i32,
    pub height: i32,
    /// The size of the picture that was asked for; the window is smaller if there is no room.
    pub wanted: (i32, i32),
    pub style: Style,
    /// What the desktop reads. Only finished pictures go there.
    frame: Shm,
}

impl Window {
    /// Opens the window `number`, or gives it another size. It appears with the first picture.
    pub fn open(number: u8, title: &str, size: (i32, i32), style: Style) -> Result<Self> {
        let port = service_lookup(SVC_DESKTOP)?;
        let mut request = DesktopPacket::with_text(short(title));
        request.key_ch = number;
        (request.width, request.height) = (size.0 as u32, size.1 as u32);
        let granted = call(MSG_DESKTOP_CONNECT, style.flags(), &request)?;
        (request.width, request.height) = (granted.width, granted.height);
        let frame = Shm::new(granted.width as usize * granted.height as usize * 4)?;
        frame.allow(port)?;
        request.shm_id = frame.id() as u64;
        call(MSG_DESKTOP_CONNECT, style.flags(), &request)?;
        Ok(Self {
            number,
            width: granted.width as i32,
            height: granted.height as i32,
            wanted: size,
            style,
            frame,
        })
    }

    fn request(&self) -> DesktopPacket {
        let mut request = DesktopPacket::empty();
        request.key_ch = self.number;
        request
    }

    pub fn set_title(&self, title: &str) {
        let mut request = DesktopPacket::with_text(short(title));
        request.key_ch = self.number;
        let _ = call(MSG_DESKTOP_CONNECT, self.style.flags(), &request);
    }

    /// A row of the picture from `x` on, `width` pixels long, within the window.
    pub fn row(&mut self, x: i32, y: i32, width: i32) -> &mut [u8] {
        let start = (y * self.width + x) as usize * 4;
        &mut self.frame[start..start + width as usize * 4]
    }

    /// Shows a part of the picture. The window gets [`KeyCode::Presented`] afterwards.
    pub fn present(&self, x: i32, y: i32, width: i32, height: i32) {
        let mut request = self.request();
        request.shm_id = self.frame.id() as u64;
        request.set_damage(x as u32, y as u32, width as u32, height as u32);
        let _ = call(MSG_DESKTOP_PRESENT, DESKTOP_PRESENT_LATER, &request);
    }

    /// The window follows the pointer until the button is released.
    pub fn follow_pointer(&self) {
        let _ = call(MSG_DESKTOP_MOVE, 0, &self.request());
    }

    pub fn close(self) {
        let _ = call(MSG_DESKTOP_EXIT_TO_SHELL, 0, &self.request());
    }
}
