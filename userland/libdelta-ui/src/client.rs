//! Windows on the desktop (`svc.desktop`).

use libdelta::delta_abi::{
    CLIP_DRAGGED, CLIPBOARD_SIZE, DESKTOP_ASKS_CLOSE, DESKTOP_BACKGROUND, DESKTOP_BORDERLESS,
    DESKTOP_GAME_MODE, DESKTOP_GUARDIAN, DESKTOP_HIDDEN, DESKTOP_ON_TOP, DESKTOP_POLL_HAND,
    DESKTOP_POLL_HOVER, DESKTOP_POLL_LOCK, DESKTOP_POLL_MEDIA, DESKTOP_POLL_TEXT,
    DESKTOP_POLL_WAIT, DESKTOP_RESIZABLE, DESKTOP_SIDE_SHIFT, DesktopPacket, KeyCode, LAUNCH_ERROR,
    MSG_DESKTOP_CLIP_GET, MSG_DESKTOP_CLIP_SET, MSG_DESKTOP_CONNECT, MSG_DESKTOP_DRAG,
    MSG_DESKTOP_EXIT_TO_SHELL, MSG_DESKTOP_LAUNCH, MSG_DESKTOP_MOVE, MSG_DESKTOP_NOTIFY,
    MSG_DESKTOP_POLL_KEY, MSG_DESKTOP_POWER, MSG_DESKTOP_PRESENT, MSG_DESKTOP_REFRESH_CFG,
    MSG_DESKTOP_SET_MENU, MSG_DESKTOP_TRAY_POLL, MSG_DESKTOP_TRAY_REMOVE, MSG_DESKTOP_TRAY_SET,
    NOTIFY_ACTION, NOTIFY_INFO, NOTIFY_MAX_TEXT, SVC_DESKTOP, errno, pack_msg, unpack_msg,
};
use libdelta::{Result, Shm, exit, port_call, service_lookup, uptime_ms};

use crate::icons::Icon;
use crate::{Canvas, Rect, Text, i18n, press, settings};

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
    /// The window has a new size, and everything in it must be drawn again.
    Resize {
        width: i32,
        height: i32,
    },
    /// The language or another setting has changed.
    Settings,
    /// The program must end now. Only sent if [`Window::reports_close`] is set.
    Close,
}

/// How dark a pressed button gets, of 255.
const PRESS_SHADE: u8 = 70;

/// What the pointer looks like over a window.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Pointer {
    #[default]
    Arrow,
    /// Over text that can be selected.
    Text,
    /// Over something that can be clicked.
    Hand,
}

impl Pointer {
    pub fn hand(clickable: bool) -> Self {
        if clickable { Self::Hand } else { Self::Arrow }
    }
}

/// Menus of a program in the top bar.
#[derive(Clone, Copy)]
pub struct MenuBar {
    port: usize,
    menus: u8,
    /// Keys that the items stand for.
    keys: [(KeyCode, char); 32],
    count: usize,
}

impl MenuBar {
    fn send(&self, title: bool, item: usize, text: &str) {
        let mut request = DesktopPacket::with_text(text.as_bytes());
        request.reserved = self.menus;
        request.key_kind = title.into();
        request.arg = item as u64;
        let _ = call(self.port, MSG_DESKTOP_SET_MENU, 0, &request);
    }

    /// Starts the next menu. There can be four.
    pub fn menu(&mut self, title: &str) -> &mut Self {
        self.menus += 1;
        self.send(true, 0, title);
        self
    }

    /// Adds an item that does the same as a key. Use [`KeyCode::MenuAction`] with any character if
    /// there is no such key. The text can end with a tab character and the name of the key.
    pub fn item(&mut self, text: &str, key: KeyCode, character: char) -> &mut Self {
        if let Some(place) = self.keys.get_mut(self.count) {
            *place = (key, character);
            self.send(false, self.count, text);
            self.count += 1;
        }
        self
    }
}

pub struct Window {
    port: usize,
    menu_bar: MenuBar,
    /// Fills the menus, also when the language has changed.
    menus: Option<fn(&mut MenuBar)>,
    /// What the desktop shows. It reads this at any time, so only finished pictures go there.
    frame: Shm,
    /// What the program draws.
    picture: Shm,
    width: usize,
    flags: u32,
    /// Smallest and largest size that the user can choose.
    pub least: (usize, usize),
    pub most: (usize, usize),
    pub pointer: Pointer,
    /// The button that is shown pressed, and its radius.
    pressed: Option<(Rect, i32)>,
    /// Where the pointer was last seen over the window, for [`Event::Scroll`].
    pub place: (i32, i32),
    pub reports_close: bool,
    pointer_locked: bool,
    /// Gets [`KeyCode::Media`] as [`Event::Key`], also in the background.
    pub media_keys: bool,
}

impl Window {
    /// Opens a window for a picture of about this size. The desktop may choose a smaller one.
    pub fn open(title: &str, width: usize, height: usize) -> Result<Self> {
        Self::connect(title, width, height, 0)
    }

    /// Opens a window in Game Mode (`DESKTOP_GAME_MODE`): automatically disables blur/wallpaper
    /// motion while open and displays the monochrome gamepad icon in the system tray.
    pub fn game(title: &str, width: usize, height: usize) -> Result<Self> {
        Self::connect(title, width, height, DESKTOP_GAME_MODE)
    }

    /// Locks the cursor to the center of this window (hiding it and delivering relative `(dx, dy)`
    /// deltas in [`Event::Drag`]/[`Event::Hover`]) while focused, e.g. for 3D games / crosshairs.
    /// Automatically released when `Esc` is pressed.
    pub fn set_pointer_lock(&mut self, locked: bool) {
        self.pointer_locked = locked;
    }

    pub fn pointer_locked(&self) -> bool {
        self.pointer_locked
    }

    /// Like [`Self::open`], for programs that react to [`Event::Resize`].
    pub fn resizable(title: &str, width: usize, height: usize) -> Result<Self> {
        Self::connect(title, width, height, DESKTOP_RESIZABLE)
    }

    /// Like [`Self::resizable`], for programs that decide themselves whether they close: the ×
    /// gives them [`KeyCode::CloseWindow`]. When the account leaves, they end as others do.
    pub fn asking(title: &str, width: usize, height: usize) -> Result<Self> {
        Self::connect(title, width, height, DESKTOP_RESIZABLE | DESKTOP_ASKS_CLOSE)
    }

    /// Like [`Self::open`], but the window stays above the others.
    pub fn on_top(title: &str, width: usize, height: usize) -> Result<Self> {
        Self::connect(title, width, height, DESKTOP_ON_TOP)
    }

    /// Like [`Self::resizable`], but the window never gets smaller than this.
    pub fn growable(title: &str, width: usize, height: usize) -> Result<Self> {
        let mut window = Self::resizable(title, width, height)?;
        window.least = (width, height);
        Ok(window)
    }

    /// Like [`Self::growable`], with a list of pages `side` pixels wide at the left edge, which
    /// the desktop shows as glass in the Aurora theme.
    pub fn with_side(title: &str, width: usize, height: usize, side: i32) -> Result<Self> {
        let side = (side.clamp(0, 0xFFF) as u32) << DESKTOP_SIDE_SHIFT;
        let mut window = Self::connect(title, width, height, DESKTOP_RESIZABLE | side)?;
        window.least = (width, height);
        Ok(window)
    }

    /// Path that the desktop has started this program for, before it opens a window.
    pub fn argument() -> Result<Text<64>> {
        Self::purpose().map(|purpose| purpose.1)
    }

    /// Like [`Self::argument`], with the `LAUNCH_*` value.
    pub fn purpose() -> Result<(u64, Text<64>)> {
        let port = service_lookup(SVC_DESKTOP)?;
        let reply = call(port, MSG_DESKTOP_CONNECT, 0, &DesktopPacket::empty())?;
        Ok((reply.arg, Text::from(reply.text_str())))
    }

    /// Opens the picture behind all windows. Only one program may do this.
    pub fn background() -> Result<Self> {
        Self::connect("Desktop", 0, 0, DESKTOP_BACKGROUND)
    }

    /// Opens the window of Guardian (`DESKTOP_GUARDIAN`), which asks the account with this user
    /// number. It gets [`Event::Close`] when the account leaves.
    pub fn guardian(width: usize, height: usize, user: u32) -> Result<Self> {
        let mut window = Self::connect_for("", width, height, DESKTOP_GUARDIAN, user.into())?;
        window.reports_close = true;
        Ok(window)
    }

    fn connect(title: &str, width: usize, height: usize, flags: u32) -> Result<Self> {
        Self::connect_for(title, width, height, flags, 0)
    }

    fn connect_for(title: &str, width: usize, height: usize, flags: u32, arg: u64) -> Result<Self> {
        settings::load();
        let port = service_lookup(SVC_DESKTOP)?;
        let mut request = DesktopPacket::with_text(title.as_bytes());
        (request.width, request.height) = (width as u32, height as u32);
        request.arg = arg;
        let (frame, picture, width) = Self::new_frame(port, request, flags)?;
        Ok(Self {
            port,
            frame,
            picture,
            width,
            flags,
            least: (0, 0),
            most: (usize::MAX, usize::MAX),
            pointer: Pointer::Arrow,
            pressed: None,
            place: (-1, -1),
            reports_close: false,
            pointer_locked: false,
            media_keys: false,
            menu_bar: MenuBar {
                port,
                menus: 0,
                keys: [(KeyCode::None, '\0'); 32],
                count: 0,
            },
            menus: None,
        })
    }

    /// Adds menus to the top bar.
    pub fn set_menus(&mut self, menus: fn(&mut MenuBar)) {
        self.menus = Some(menus);
        let bar = &mut self.menu_bar;
        (bar.menus, bar.count) = (0, 0);
        bar.send(false, 0, "");
        menus(bar);
    }

    /// Gives the desktop a picture of about the size in `request`. Returns it, one to draw to, and
    /// their width.
    fn new_frame(port: usize, mut request: DesktopPacket, flags: u32) -> Result<(Shm, Shm, usize)> {
        let granted = call(port, MSG_DESKTOP_CONNECT, flags, &request)?;
        request.width = granted.width;
        request.height = granted.height;
        let width = granted.width as usize;
        let bytes = width * granted.height as usize * 4;
        let (frame, picture) = (Shm::new(bytes)?, Shm::new(bytes)?);
        frame.allow(port)?;
        request.shm_id = frame.id() as u64;
        call(port, MSG_DESKTOP_CONNECT, flags, &request)?;
        Ok((frame, picture, width))
    }

    /// Chooses whether the window stays above the others, and whether it has a title bar and a
    /// border. Call [`Self::resize`] afterwards.
    pub fn set_style(&mut self, on_top: bool, borderless: bool) {
        self.flags &= !(DESKTOP_ON_TOP | DESKTOP_BORDERLESS);
        if on_top {
            self.flags |= DESKTOP_ON_TOP;
        }
        if borderless {
            self.flags |= DESKTOP_BORDERLESS;
        }
    }

    /// Moves the window with the pointer until the button is released. For windows without a title
    /// bar.
    pub fn follow_pointer(&self) {
        let _ = call(self.port, MSG_DESKTOP_MOVE, 0, &DesktopPacket::empty());
    }

    /// Asks for another size. The window changes with the next picture.
    pub fn resize(&mut self, width: usize, height: usize) -> Result<()> {
        let mut request = DesktopPacket::empty();
        (request.width, request.height) = (width as u32, height as u32);
        (self.frame, self.picture, self.width) = Self::new_frame(self.port, request, self.flags)?;
        Ok(())
    }

    pub fn canvas(&mut self) -> Canvas<'_> {
        Canvas::new(pixels(&mut self.picture), self.width)
    }

    /// Shows what was drawn. Returns when the picture may be changed again.
    pub fn present(&mut self) {
        self.present_part(Rect::new(0, 0, 0, 0));
    }

    /// Shows only `area`. An empty one means everything. Returns whether the user can see it, which
    /// is only known for the picture behind all windows.
    pub fn present_part(&mut self, area: Rect) -> bool {
        let width = self.width;
        let from = pixels(&mut self.picture);
        let to = pixels(&mut self.frame);
        let height = from.len() / width.max(1);
        let all = Rect::new(0, 0, width as i32, height as i32);
        let Rect { x, y, w, h } = match area.is_empty() {
            true => all,
            false => area.intersect(all),
        };
        for row in y..y + h {
            let start = row as usize * width + x as usize;
            let points = start..start + w as usize;
            to[points.clone()].copy_from_slice(&from[points]);
        }
        press::shown(area.is_empty() || area == all);
        if let Some(button) = self.pressed {
            if press::still_shown(button) {
                self.shade(button);
            } else {
                self.pressed = None;
            }
        }
        self.show(area)
    }

    /// Darkens a button in what the desktop shows.
    fn shade(&mut self, (area, radius): (Rect, i32)) {
        let width = self.width;
        let mut canvas = Canvas::new(pixels(&mut self.frame), width);
        canvas.rounded(area, radius, 0, PRESS_SHADE);
        let top = Rect::new(area.x, area.y, area.w, 2.min(area.h));
        canvas.rounded_parts(top, [radius.min(2), 0], 0, PRESS_SHADE);
    }

    /// Shows a button pressed, or as it was.
    fn press(&mut self, button: Option<(Rect, i32)>) {
        if let Some((area, _)) = self.pressed.take() {
            let width = self.width;
            let from = pixels(&mut self.picture);
            let to = pixels(&mut self.frame);
            let all = Rect::new(0, 0, width as i32, (from.len() / width.max(1)) as i32);
            let Rect { x, y, w, h } = area.intersect(all);
            for row in y..y + h {
                let start = row as usize * width + x as usize;
                let points = start..start + w as usize;
                to[points.clone()].copy_from_slice(&from[points]);
            }
            self.show(area);
        }
        if let Some(button) = button {
            self.pressed = Some(button);
            self.shade(button);
            self.show(button.0);
        }
    }

    /// Tells the desktop that `area` has changed (everything when it is empty).
    fn show(&mut self, area: Rect) -> bool {
        let mut request = DesktopPacket::empty();
        request.shm_id = self.frame.id() as u64;
        if !area.is_empty() {
            let Rect { x, y, w, h } = area;
            request.set_damage(x as u32, y as u32, w as u32, h as u32);
        }
        let reply = call(self.port, MSG_DESKTOP_PRESENT, 0, &request);
        reply.is_ok_and(|reply| reply.arg != DESKTOP_HIDDEN)
    }

    /// Like [`Self::event`], but movements only change the pointer.
    pub fn event_over(&mut self, ms: u32, pointer: impl Fn(i32, i32) -> Pointer) -> Option<Event> {
        let end = uptime_ms() + u64::from(ms);
        let mut left = ms;
        loop {
            match self.event(left) {
                Some(Event::Hover { x, y }) => self.pointer = pointer(x, y),
                event => return event,
            }
            // A mouse that moves all the time must not stop the program from drawing.
            let now = uptime_ms();
            if now > end {
                return None;
            }
            left = (end - now) as u32;
        }
    }

    /// Next event. Waits for one at most `ms` milliseconds. Ends the program when the window was
    /// closed or the desktop is gone, unless [`Self::reports_close`] is set.
    pub fn event(&mut self, ms: u32) -> Option<Event> {
        let mut request = DesktopPacket::empty();
        request.arg = ms.into();
        let wait = if ms > 0 { DESKTOP_POLL_WAIT } else { 0 };
        let pointer = match self.pointer {
            Pointer::Arrow => 0,
            Pointer::Text => DESKTOP_POLL_TEXT,
            Pointer::Hand => DESKTOP_POLL_HAND,
        };
        let lock = if self.pointer_locked {
            DESKTOP_POLL_LOCK
        } else {
            0
        };
        let media = if self.media_keys {
            DESKTOP_POLL_MEDIA
        } else {
            0
        };
        let flags = wait | pointer | DESKTOP_POLL_HOVER | lock | media;
        let reply = match call(self.port, MSG_DESKTOP_POLL_KEY, flags, &request) {
            Ok(reply) => reply,
            Err(_) if self.reports_close => return Some(Event::Close),
            Err(_) => exit(0),
        };
        let (x, y) = reply.pointer_xy();
        let (x, y, buttons) = (x as i32, y as i32, reply.key_ch);
        let kind = KeyCode::from_u8(reply.key_kind);
        if kind == KeyCode::Esc && self.pointer_locked {
            self.pointer_locked = false;
        }
        if matches!(
            kind,
            KeyCode::PointerClick
                | KeyCode::PointerDrag
                | KeyCode::PointerRelease
                | KeyCode::Scroll
        ) {
            self.place = (x, y);
        }
        match kind {
            KeyCode::PointerClick if buttons & 1 != 0 => self.press(press::at(x, y)),
            KeyCode::PointerDrag if self.pressed.is_some_and(|(area, _)| !area.contains(x, y)) => {
                self.press(None)
            }
            KeyCode::PointerRelease if self.pressed.is_some() => self.press(None),
            _ => {}
        }
        match kind {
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
                if let Some(menus) = self.menus {
                    self.set_menus(menus);
                }
                Some(Event::Settings)
            }
            KeyCode::Resize => {
                let limit = |size, least, most| usize::max(size, least).min(most);
                let width = limit(x as usize, self.least.0, self.most.0);
                let height = limit(y as usize, self.least.1, self.most.1);
                self.resize(width, height).ok()?;
                let canvas = self.canvas();
                let (width, height) = (canvas.width(), canvas.height());
                Some(Event::Resize { width, height })
            }
            KeyCode::MenuAction => {
                let key = self.menu_bar.keys.get(usize::from(reply.key_ch));
                key.map(|(key, character)| Event::Key(*key, *character))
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

/// Restarts (`POWER_CMD_REBOOT`) or switches off (`POWER_CMD_SHUTDOWN`) the computer, with the
/// sound of the end.
pub fn power(command: usize) -> Result<()> {
    let port = service_lookup(SVC_DESKTOP)?;
    let mut request = DesktopPacket::empty();
    request.arg = command as u64;
    call(port, MSG_DESKTOP_POWER, 0, &request).map(drop)
}

/// Shows a system toast notification in the top-right corner of the desktop.
pub fn notify(title: &str, body: &str) {
    notify_kind(title, body, NOTIFY_INFO, 4500);
}

/// Shows a system toast notification with an explicit kind (`NOTIFY_INFO`, `NOTIFY_OK`,
/// `NOTIFY_WARN`) and duration in milliseconds (`0` = default 4500 ms).
pub fn notify_kind(title: &str, body: &str, kind: u32, timeout_ms: u64) {
    let _ = notify_ask(title, body, kind, timeout_ms, &[]);
}

/// Like [`notify_kind`], with up to `NOTIFY_MAX_ACTIONS` buttons. The program hears of a press as
/// [`TrayEvent::Notice`] from its [`TrayIcon`], which need not be visible.
pub fn notify_ask(
    title: &str,
    body: &str,
    kind: u32,
    timeout_ms: u64,
    actions: &[&str],
) -> Result<()> {
    let port = service_lookup(SVC_DESKTOP)?;
    let mut text = Text::<NOTIFY_MAX_TEXT>::from(title);
    for part in [&[body], actions].into_iter().flatten() {
        text.push_str("\n");
        text.push_str(part);
    }
    let mut shm = Shm::new(text.len().max(1))?;
    shm[..text.len()].copy_from_slice(text.as_bytes());
    shm.allow(port)?;
    let mut request = DesktopPacket::empty();
    request.shm_id = shm.id() as u64;
    request.width = text.len() as u32;
    request.height = actions.len() as u32;
    request.arg = timeout_ms;
    call(port, MSG_DESKTOP_NOTIFY, kind, &request).map(drop)
}

/// Tells the desktop and all open programs that the settings have changed.
pub fn settings_changed() -> Result<()> {
    let port = service_lookup(SVC_DESKTOP)?;
    call(port, MSG_DESKTOP_REFRESH_CFG, 0, &DesktopPacket::empty()).map(drop)
}

/// Puts text on the clipboard.
pub fn copy(text: &str) -> Result<()> {
    set_text(0, text)
}

fn set_text(flags: u32, text: &str) -> Result<()> {
    let port = service_lookup(SVC_DESKTOP)?;
    for (i, part) in text.as_bytes().chunks(64).enumerate() {
        let mut request = DesktopPacket::with_text(part);
        request.arg = i as u64 * 64;
        request.width = text.len() as u32;
        call(port, MSG_DESKTOP_CLIP_SET, flags, &request)?;
    }
    Ok(())
}

/// Copies the text of the clipboard to `buffer`.
pub fn paste(buffer: &mut [u8; CLIPBOARD_SIZE]) -> Result<&str> {
    get_text(0, buffer)
}

fn get_text(flags: u32, buffer: &mut [u8; CLIPBOARD_SIZE]) -> Result<&str> {
    let port = service_lookup(SVC_DESKTOP)?;
    let mut len = 0;
    loop {
        let mut request = DesktopPacket::empty();
        request.arg = len as u64;
        let reply = call(port, MSG_DESKTOP_CLIP_GET, flags, &request)?;
        let part = &reply.text[..usize::from(reply.text_len).min(64)];
        let place = buffer.get_mut(len..len + part.len()).ok_or(errno::EIO)?;
        place.copy_from_slice(part);
        len += part.len();
        if part.is_empty() || len >= reply.width as usize {
            return core::str::from_utf8(&buffer[..len]).map_err(|_| errno::EIO);
        }
    }
}

/// Starts the program for `path`. `kind` is one of the `LAUNCH_*` values, or 0 for a program of
/// the desktop by its name.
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

/// Says in a window what went wrong with a file.
pub fn show_error(path: &str, code: isize) -> Result<()> {
    open_path(LAUNCH_ERROR | (code.unsigned_abs() as u64) << 32, path)
}

/// Shows a window with a short text. `kind` is [`LAUNCH_ERROR`], `LAUNCH_WARNING` or
/// `LAUNCH_NOTICE`.
pub fn show_message(kind: u64, text: &str) -> Result<()> {
    open_path(kind, &Text::<64>::from(text))
}

/// Lets the user drag a file to any window. `kind` is the `LAUNCH_*` value for its icon, or 0.
pub fn drag_path(kind: u64, path: &str) -> Result<()> {
    drag_paths(kind, path)
}

/// Lets the user drag several files, one path per line. Windows that do not use [`dropped`] get the
/// first one.
pub fn drag_paths(kind: u64, paths: &str) -> Result<()> {
    // Also for one file, so that nothing of an earlier drag is left.
    set_text(CLIP_DRAGGED, paths)?;
    let first = paths.lines().next().unwrap_or("");
    let mut request = DesktopPacket::with_text(first.as_bytes());
    request.arg = kind;
    // The desktop shows how many there are.
    request.width = paths.lines().count() as u32;
    call(service_lookup(SVC_DESKTOP)?, MSG_DESKTOP_DRAG, 0, &request).map(drop)
}

/// All files that came with [`Event::Drop`], one path per line.
pub fn dropped<'a>(first: &'a str, buffer: &'a mut [u8; CLIPBOARD_SIZE]) -> &'a str {
    match get_text(CLIP_DRAGGED, buffer) {
        Ok(paths) if paths.lines().next() == Some(first) => paths,
        _ => first,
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

/// Largest custom icon width and height for a tray applet, in pixels.
pub const TRAY_MAX_ICON_W: usize = 64;
pub const TRAY_MAX_ICON_H: usize = 22;
/// Maximum byte length of `\n`-separated menu items for a tray applet.
pub const TRAY_MAX_MENU: usize = 1024;
const TRAY_SHM_BYTES: usize = 8192;

/// Event delivered by `svc.desktop` to a tray applet daemon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    /// Applet clicked directly (when it has no menu items).
    Click,
    /// Menu item at this 0-based index was chosen.
    Menu(usize),
    /// Button of the notification from [`notify_ask`] at this 0-based index was pressed.
    Notice(usize),
    /// Desktop settings changed (language, theme, time zone, volume, ...).
    Settings,
    /// Hardware volume key pressed (`VOLUME_MUTE`, `VOLUME_DOWN`, `VOLUME_UP`).
    Volume(u8),
    /// The brightness of the screen has changed (percent).
    Brightness(u8),
    /// Desktop shortcut forwarded to tray applets (e.g. `'e'` for `Super+E`).
    SuperLetter(char),
    /// The user logged out; session applets should exit cleanly.
    SessionEnd,
}

/// Connection of a tray applet daemon (or any app) to the top bar of `svc.desktop`.
pub struct TrayIcon {
    port: usize,
    shm: Shm,
    order: u64,
    visible: bool,
}

impl TrayIcon {
    /// Connects to `svc.desktop` and allocates the shared buffer for icon pixels and menu text.
    /// `order` sorts applets from the right edge (smaller = further right; 100+ for third-party apps).
    pub fn new(order: u64) -> Result<Self> {
        let port = service_lookup(SVC_DESKTOP)?;
        let shm = Shm::new(TRAY_SHM_BYTES)?;
        shm.allow(port)?;
        Ok(Self {
            port,
            shm,
            order,
            visible: false,
        })
    }

    /// Shows or updates the applet in the top bar. `icon` is optional `(argb32_pixels, width, height)`.
    pub fn update(
        &mut self,
        icon: Option<(&[u32], u32, u32)>,
        label: &str,
        menu: &[&str],
    ) -> Result<()> {
        let mut menu_len = 0usize;
        {
            let buf: &mut [u8] = &mut self.shm;
            for (i, item) in menu.iter().enumerate() {
                if i > 0 && menu_len < TRAY_MAX_MENU {
                    buf[menu_len] = b'\n';
                    menu_len += 1;
                }
                let bytes = item.as_bytes();
                let take = bytes.len().min(TRAY_MAX_MENU - menu_len);
                buf[menu_len..menu_len + take].copy_from_slice(&bytes[..take]);
                menu_len += take;
            }
            let (w, h) = match icon {
                Some((pixels, w, h)) => {
                    let w = (w as usize).min(TRAY_MAX_ICON_W);
                    let h = (h as usize).min(TRAY_MAX_ICON_H);
                    let offset = (menu_len + 3) & !3;
                    let count = (w * h).min(pixels.len()).min((buf.len() - offset) / 4);
                    for (i, &px) in pixels[..count].iter().enumerate() {
                        buf[offset + i * 4..offset + i * 4 + 4].copy_from_slice(&px.to_le_bytes());
                    }
                    (w as u32, h as u32)
                }
                None => (0, 0),
            };
            let mut request = DesktopPacket::with_text(label.as_bytes());
            request.shm_id = self.shm.id() as u64;
            request.width = w;
            request.height = h;
            request.arg = self.order;
            call(self.port, MSG_DESKTOP_TRAY_SET, menu_len as u32, &request)?;
        }
        self.visible = true;
        Ok(())
    }

    /// Hides the applet from the top bar without exiting the daemon.
    pub fn hide(&mut self) -> Result<()> {
        if !self.visible {
            return Ok(());
        }
        let _ = call(
            self.port,
            MSG_DESKTOP_TRAY_REMOVE,
            0,
            &DesktopPacket::empty(),
        );
        self.visible = false;
        Ok(())
    }

    /// Waits up to `timeout_ms` for an event from `svc.desktop`.
    pub fn event(&mut self, timeout_ms: u64) -> Option<TrayEvent> {
        let mut request = DesktopPacket::empty();
        request.arg = timeout_ms;
        let flags = if timeout_ms > 0 { DESKTOP_POLL_WAIT } else { 0 };
        let reply = call(self.port, MSG_DESKTOP_TRAY_POLL, flags, &request).ok()?;
        let code = KeyCode::from_u8(reply.width as u8);
        match code {
            KeyCode::PointerClick => Some(TrayEvent::Click),
            KeyCode::MenuAction if reply.height == NOTIFY_ACTION => {
                Some(TrayEvent::Notice(reply.arg as usize))
            }
            KeyCode::MenuAction => Some(TrayEvent::Menu(reply.arg as usize)),
            KeyCode::Settings => Some(TrayEvent::Settings),
            KeyCode::Volume => Some(TrayEvent::Volume(reply.height as u8)),
            KeyCode::Brightness => Some(TrayEvent::Brightness(reply.height as u8)),
            KeyCode::SuperLetter => Some(TrayEvent::SuperLetter(reply.height as u8 as char)),
            KeyCode::SessionEnd => Some(TrayEvent::SessionEnd),
            _ => None,
        }
    }
}

/// Converts a vector [`Icon`] at `size` into `0xAARRGGBB` pixels for [`TrayIcon::update`].
pub fn icon_to_argb(icon: &Icon, size: usize, out: &mut [u32]) {
    let pixels = icon.pixels(size as i32);
    for (dst, &[r, g, b, a]) in out.iter_mut().zip(pixels.iter()) {
        *dst = u32::from_be_bytes([a, r, g, b]);
    }
}
