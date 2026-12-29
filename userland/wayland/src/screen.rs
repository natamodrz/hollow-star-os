//! Windows on the desktop (`svc.desktop`). This program has several, each with a number.

use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::{c_int, c_void};

use libdelta::delta_abi::{
    CLIPBOARD_SIZE, DESKTOP_ALPHA, DESKTOP_ASKS_CLOSE, DESKTOP_BORDERLESS, DESKTOP_LINUX,
    DESKTOP_POLL_ALL, DESKTOP_POPUP, DESKTOP_PRESENT_LATER, DESKTOP_RESIZABLE, DesktopPacket,
    ICON_OF_WINDOW, ICON_SIZE, KeyCode, MSG_DESKTOP_CLIP_GET, MSG_DESKTOP_CLIP_SET,
    MSG_DESKTOP_CONNECT, MSG_DESKTOP_EXIT_TO_SHELL, MSG_DESKTOP_ICON, MSG_DESKTOP_MINIMIZE,
    MSG_DESKTOP_MOVE, MSG_DESKTOP_POINTER, MSG_DESKTOP_POLL_KEY, MSG_DESKTOP_PRESENT,
    POINTER_IMAGE_SIZE, SVC_DESKTOP, errno, pack_msg, unpack_msg,
};
use libdelta::{Result, Shm, port_call, service_lookup};

use libmedia::icon;

use crate::surface::Area;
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
            Ok(reply) => {
                if reply.height > 0 {
                    // Its picture is on the screen.
                    let mut shown = [0; Input::SIZE];
                    shown[..2].copy_from_slice(&[reply.height as u8, KeyCode::Presented as u8]);
                    if !sys::write_all(fd, &shown) {
                        return core::ptr::null_mut();
                    }
                }
                if reply.key_kind == KeyCode::None as u8 {
                    continue;
                }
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
    /// The program was made for Linux.
    pub linux: bool,
    /// Premultiplied ARGB8888 pixels alpha-blended onto the desktop.
    pub alpha: bool,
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
        if self.linux {
            flags |= DESKTOP_LINUX;
        }
        if self.alpha {
            flags |= DESKTOP_ALPHA;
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
        linux: false,
        alpha: false,
    };
    let reply = call(MSG_DESKTOP_CONNECT, style.flags(), &DesktopPacket::empty()).ok()?;
    Some((reply.width as i32, reply.height as i32))
}

/// The room for menus on the screen, seen from the picture of this window.
pub fn popup_room(window: u8) -> Option<Area> {
    let mut request = DesktopPacket::empty();
    request.reserved = window;
    // Any number: nothing opens without a picture.
    request.key_ch = if window == u8::MAX { 1 } else { u8::MAX };
    let reply = call(MSG_DESKTOP_CONNECT, DESKTOP_POPUP, &request).ok()?;
    let (x, y) = reply.pointer_xy();
    let (x, y) = (x as i32, y as i32);
    Some(Area::new(-x, -y, reply.width as i32, reply.height as i32))
}

/// How the pointer looks over a window: a `POINTER_LOOK_*` value. A picture has the size that the
/// desktop wants, and the place that clicks.
pub fn set_pointer(window: u8, look: u64, image: Option<(&[u32], (u32, u32))>) {
    let set = || -> Result<()> {
        let mut request = DesktopPacket::empty();
        (request.key_ch, request.arg) = (window, look);
        let mut memory = None;
        if let Some((pixels, hot)) = image {
            let mut new = Shm::new(POINTER_IMAGE_SIZE * POINTER_IMAGE_SIZE * 4)?;
            for (to, pixel) in new.as_chunks_mut().0.iter_mut().zip(pixels) {
                *to = pixel.to_ne_bytes();
            }
            new.allow(service_lookup(SVC_DESKTOP)?)?;
            request.shm_id = new.id() as u64;
            (request.width, request.height) = hot;
            memory = Some(new);
        }
        let reply = call(MSG_DESKTOP_POINTER, 0, &request);
        drop(memory);
        reply.map(drop)
    };
    // The window may be gone already.
    let _ = set();
}

/// The picture of a program in the dock.
#[derive(Clone)]
pub struct Icon {
    side: usize,
    pixels: Vec<u32>,
}

impl Icon {
    /// Takes the best one of the property `_NET_WM_ICON`.
    pub fn choose(property: &[u32]) -> Option<Self> {
        const _: () = assert!(icon::SIDE == ICON_SIZE);
        let (pixels, size) = icon::choose(property)?;
        let mut out = [0; icon::SIDE * icon::SIDE];
        let side = icon::fit(pixels, size, &mut out)?;
        Some(Self {
            side,
            pixels: out[..side * side].into(),
        })
    }
}

/// Puts text on the clipboard of the desktop.
pub fn copy(text: &str) -> Result<()> {
    if text.len() > CLIPBOARD_SIZE {
        return Err(errno::ENOMEM);
    }
    for (i, part) in text.as_bytes().chunks(64).enumerate() {
        let mut request = DesktopPacket::with_text(part);
        request.arg = i as u64 * 64;
        request.width = text.len() as u32;
        call(MSG_DESKTOP_CLIP_SET, 0, &request)?;
    }
    Ok(())
}

/// The text on the clipboard of the desktop.
pub fn paste() -> Result<String> {
    let mut text = Vec::new();
    loop {
        let mut request = DesktopPacket::empty();
        request.arg = text.len() as u64;
        let reply = call(MSG_DESKTOP_CLIP_GET, 0, &request)?;
        let part = &reply.text[..usize::from(reply.text_len).min(64)];
        text.extend_from_slice(part);
        if part.is_empty() || text.len() >= (reply.width as usize).min(CLIPBOARD_SIZE) {
            return Ok(String::from_utf8_lossy(&text).into_owned());
        }
    }
}

/// The window that a menu belongs to, and the place in its picture.
pub type Parent = Option<(u8, i32, i32)>;

pub struct Window {
    pub number: u8,
    pub width: i32,
    pub height: i32,
    /// The size of the picture that was asked for; the window is smaller if there is no room.
    pub wanted: (i32, i32),
    pub style: Style,
    pub parent: Parent,
    /// What the desktop reads. Only finished pictures go there.
    frame: Shm,
}

impl Window {
    /// Opens the window `number`, or gives it another size. It appears with the first picture.
    pub fn open(
        number: u8,
        title: &str,
        size: (i32, i32),
        style: Style,
        parent: Parent,
    ) -> Result<Self> {
        let port = service_lookup(SVC_DESKTOP)?;
        let mut request = DesktopPacket::with_text(short(title));
        request.key_ch = number;
        (request.width, request.height) = (size.0 as u32, size.1 as u32);
        let mut flags = style.flags();
        if let Some((window, x, y)) = parent {
            flags = DESKTOP_POPUP | if style.alpha { DESKTOP_ALPHA } else { 0 };
            request.reserved = window;
            request.set_pointer_xy(x as u32, y as u32);
        }
        let mut granted = call(MSG_DESKTOP_CONNECT, flags, &request)?;
        if parent.is_some() {
            // Without a picture that was a question about the whole room.
            granted.width = granted.width.min(request.width);
            granted.height = granted.height.min(request.height);
        }
        (request.width, request.height) = (granted.width, granted.height);
        let frame = Shm::new(granted.width as usize * granted.height as usize * 4)?;
        frame.allow(port)?;
        request.shm_id = frame.id() as u64;
        call(MSG_DESKTOP_CONNECT, flags, &request)?;
        Ok(Self {
            number,
            width: granted.width as i32,
            height: granted.height as i32,
            wanted: size,
            style,
            parent,
            frame,
        })
    }

    /// Moves a menu to another place in its window.
    pub fn move_to(&mut self, parent: Parent) {
        let Some((window, x, y)) = parent.filter(|_| parent != self.parent) else {
            return;
        };
        self.parent = parent;
        let mut request = self.request();
        request.reserved = window;
        (request.width, request.height) = (self.width as u32, self.height as u32);
        request.shm_id = self.frame.id() as u64;
        request.set_pointer_xy(x as u32, y as u32);
        let flags = DESKTOP_POPUP | if self.style.alpha { DESKTOP_ALPHA } else { 0 };
        let _ = call(MSG_DESKTOP_CONNECT, flags, &request);
        self.present(0, 0, self.width, self.height);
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

    /// Tells the desktop which program this is, and its icon if it has brought one along.
    pub fn set_icon(&self, program: &str, icon: Option<&Icon>) {
        if self.parent.is_some() || program.is_empty() && icon.is_none() {
            return;
        }
        let set = || -> Result<()> {
            let mut request = DesktopPacket::with_text(short(program));
            (request.key_ch, request.arg) = (self.number, ICON_OF_WINDOW);
            let mut memory = None;
            if let Some(icon) = icon {
                let mut new = Shm::new(ICON_SIZE * ICON_SIZE * 4)?;
                for (to, pixel) in new.as_chunks_mut().0.iter_mut().zip(&icon.pixels) {
                    *to = pixel.to_ne_bytes();
                }
                new.allow(service_lookup(SVC_DESKTOP)?)?;
                request.shm_id = new.id() as u64;
                (request.width, request.height) = (icon.side as u32, icon.side as u32);
                memory = Some(new);
            }
            let reply = call(MSG_DESKTOP_ICON, 0, &request);
            drop(memory);
            reply.map(drop)
        };
        // Without it the desktop shows a letter.
        let _ = set();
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
    /// Only these edges do that if there are any (`DESKTOP_HOLD_*`).
    pub fn follow_pointer(&self, edges: u32) {
        let _ = call(MSG_DESKTOP_MOVE, edges, &self.request());
    }

    /// Minimizes the window to the dock.
    pub fn minimize(&self) {
        let _ = call(MSG_DESKTOP_MINIMIZE, 0, &self.request());
    }

    pub fn close(self) {
        let _ = call(MSG_DESKTOP_EXIT_TO_SHELL, 0, &self.request());
    }
}
