//! Windows on the desktop (`svc.desktop`).

use libdelta::delta_abi::{
    DESKTOP_BACKGROUND, DESKTOP_POLL_HOVER, DESKTOP_POLL_WAIT, DesktopPacket, KeyCode,
    MSG_DESKTOP_CONNECT, MSG_DESKTOP_DRAG, MSG_DESKTOP_EXIT_TO_SHELL, MSG_DESKTOP_LAUNCH,
    MSG_DESKTOP_POLL_KEY, MSG_DESKTOP_PRESENT, MSG_DESKTOP_REFRESH_CFG, SVC_DESKTOP, errno,
    pack_msg, unpack_msg,
};
use libdelta::{Result, Shm, exit, port_call, service_lookup};

use crate::{Canvas, Rect, Text, i18n, settings};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Key, and the character of [`KeyCode::Char`].
    Key(KeyCode, char),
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
    /// Moved without a button.
    Hover {
        x: i32,
        y: i32,
    },
    Release {
        x: i32,
        y: i32,
        buttons: u8,
    },
    /// Positive = up.
    Scroll(i8),
    /// A file was dropped here.
    Drop {
        x: i32,
        y: i32,
        path: Text<64>,
    },
    /// The language or another setting has changed.
    Settings,
    /// The program must end now. Only sent if [`Window::reports_close`] is set.
    Close,
}

pub struct Window {
    port: usize,
    frame: Shm,
    width: usize,
    pub reports_close: bool,
}

impl Window {
    /// Opens a window for a picture of about this size. The desktop may choose a smaller one.
    pub fn open(title: &str, width: usize, height: usize) -> Result<Self> {
        Self::connect(title, width, height, 0)
    }

    /// Path that the desktop has started this program for, before it opens a window.
    pub fn argument() -> Result<Text<64>> {
        let port = service_lookup(SVC_DESKTOP)?;
        let reply = call(port, MSG_DESKTOP_CONNECT, 0, &DesktopPacket::empty())?;
        Ok(Text::from(reply.text_str()))
    }

    /// Opens the picture behind all windows. Only one program may do this.
    pub fn background() -> Result<Self> {
        Self::connect("Desktop", 0, 0, DESKTOP_BACKGROUND)
    }

    fn connect(title: &str, width: usize, height: usize, flags: u32) -> Result<Self> {
        settings::load();
        let port = service_lookup(SVC_DESKTOP)?;
        let mut request = DesktopPacket::with_text(title.as_bytes());
        request.width = width as u32;
        request.height = height as u32;
        let granted = call(port, MSG_DESKTOP_CONNECT, flags, &request)?;
        request.width = granted.width;
        request.height = granted.height;
        let width = granted.width as usize;
        let frame = Shm::new(width * granted.height as usize * 4)?;
        frame.allow(port)?;
        request.shm_id = frame.id() as u64;
        call(port, MSG_DESKTOP_CONNECT, flags, &request)?;
        Ok(Self {
            port,
            frame,
            width,
            reports_close: false,
        })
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
        let wait = if ms > 0 { DESKTOP_POLL_WAIT } else { 0 };
        let flags = wait | DESKTOP_POLL_HOVER;
        let Ok(reply) = call(self.port, MSG_DESKTOP_POLL_KEY, flags, &request) else {
            exit(0)
        };
        let (x, y) = reply.pointer_xy();
        let (x, y, buttons) = (x as i32, y as i32, reply.key_ch);
        match KeyCode::from_u8(reply.key_kind) {
            KeyCode::None => None,
            KeyCode::SessionEnd if self.reports_close => Some(Event::Close),
            KeyCode::SessionEnd => exit(0),
            KeyCode::PointerClick => Some(Event::Click { x, y, buttons }),
            KeyCode::PointerDrag if buttons == 0 => Some(Event::Hover { x, y }),
            KeyCode::PointerDrag => Some(Event::Drag { x, y, buttons }),
            KeyCode::PointerRelease => Some(Event::Release { x, y, buttons }),
            KeyCode::Drop => Some(Event::Drop {
                x,
                y,
                path: Text::from(reply.text_str()),
            }),
            KeyCode::Settings => {
                settings::load();
                Some(Event::Settings)
            }
            KeyCode::Scroll => Some(Event::Scroll(reply.key_ch as i8)),
            key => Some(Event::Key(key, i18n::character(reply.key_ch))),
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let request = DesktopPacket::empty();
        let _ = call(self.port, MSG_DESKTOP_EXIT_TO_SHELL, 0, &request);
    }
}

/// Tells the desktop and all open programs that the settings have changed.
pub fn settings_changed() -> Result<()> {
    let port = service_lookup(SVC_DESKTOP)?;
    call(port, MSG_DESKTOP_REFRESH_CFG, 0, &DesktopPacket::empty()).map(drop)
}

/// Starts the program for `path`. `kind` is one of the `LAUNCH_*` values.
pub fn open_path(kind: u64, path: &str) -> Result<()> {
    let mut request = DesktopPacket::with_text(path.as_bytes());
    request.arg = kind;
    call(
        service_lookup(SVC_DESKTOP)?,
        MSG_DESKTOP_LAUNCH,
        0,
        &request,
    )
    .map(drop)
}

/// Lets the user drag a file to any window. `kind` is the `LAUNCH_*` value for its icon, or 0.
pub fn drag_path(kind: u64, path: &str) -> Result<()> {
    let mut request = DesktopPacket::with_text(path.as_bytes());
    request.arg = kind;
    call(service_lookup(SVC_DESKTOP)?, MSG_DESKTOP_DRAG, 0, &request).map(drop)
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
