//! X11: programs that connect to the display `:0`. The first one starts Xwayland
//! (`/system/bin/Xwayland`), which draws the windows of X in surfaces of Wayland. The rest is the
//! window manager that X needs, and this file is one: it speaks the protocol of X on a connection
//! of its own, says which windows appear, and tells which surface belongs to which window.
//!
//! Only the desktop knows where a window is. X hears it when the pointer comes. Menus
//! (`override_redirect`) have their place in the window they belong to, so for X they are right above
//! it. The clipboard of X and the one of the desktop follow each other.

use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;

use libdelta::delta_abi::CLIPBOARD_SIZE;
use libdelta::println;

use crate::client::Client;
use crate::screen::{self, Icon};
use crate::surface::{Link, Role};
use crate::sys::{self, Io, Owned};
use crate::{Place, Server};

/// Where programs look for the display `:0`.
pub const SOCKET: &str = "/tmp/.X11-unix/X0";
const PROGRAM: &core::ffi::CStr = c"/system/bin/Xwayland";
/// Seconds after the last program until Xwayland ends.
const LINGER: &core::ffi::CStr = c"10";

/// Atoms, which are texts with a number of the server. The constants are places in the list.
const ATOMS: [&str; 19] = [
    "WL_SURFACE_ID",
    "WM_PROTOCOLS",
    "WM_DELETE_WINDOW",
    "WM_TAKE_FOCUS",
    "WM_STATE",
    "WM_S0",
    "_NET_WM_NAME",
    "_NET_SUPPORTED",
    "_NET_SUPPORTING_WM_CHECK",
    "_NET_ACTIVE_WINDOW",
    "UTF8_STRING",
    "WM_CHANGE_STATE",
    "_NET_CLOSE_WINDOW",
    "CLIPBOARD",
    "TARGETS",
    "TEXT",
    "_HOLLOW_STAR_TEXT",
    "_NET_WM_ICON",
    "image/png",
];
const SURFACE_ID: usize = 0;
const PROTOCOLS: usize = 1;
const DELETE_WINDOW: usize = 2;
const TAKE_FOCUS: usize = 3;
const STATE: usize = 4;
const MANAGER: usize = 5;
const NET_NAME: usize = 6;
const SUPPORTED: usize = 7;
const CHECK: usize = 8;
const ACTIVE: usize = 9;
const UTF8: usize = 10;
const CHANGE_STATE: usize = 11;
const NET_CLOSE: usize = 12;
const CLIPBOARD: usize = 13;
const TARGETS: usize = 14;
const ANY_TEXT: usize = 15;
const COPIED: usize = 16;
const NET_ICON: usize = 17;
const IMAGE_PNG: usize = 18;
/// Atoms with the same number everywhere.
const ATOM: u32 = 4;
const STRING: u32 = 31;
const WINDOW: u32 = 33;
const NAME: u32 = 39;
const NORMAL_HINTS: u32 = 40;
const CLASS: u32 = 67;

// Requests.
const CREATE_WINDOW: u8 = 1;
const CHANGE_ATTRIBUTES: u8 = 2;
const MAP_WINDOW: u8 = 8;
const CONFIGURE_WINDOW: u8 = 12;
const INTERN_ATOM: u8 = 16;
const CHANGE_PROPERTY: u8 = 18;
const GET_PROPERTY: u8 = 20;
const SET_SELECTION_OWNER: u8 = 22;
const CONVERT_SELECTION: u8 = 24;
const SEND_EVENT: u8 = 25;
const SET_INPUT_FOCUS: u8 = 42;
const QUERY_EXTENSION: u8 = 98;
const KILL_CLIENT: u8 = 113;
/// Of the extension Composite.
const QUERY_VERSION: u8 = 0;
const REDIRECT_SUBWINDOWS: u8 = 2;
/// Of the extension XFixes.
const WATCH_SELECTION: u8 = 2;
/// Of the extension X-Resource.
const QUERY_CLIENTS: u8 = 4;

// Events.
const CREATED: u8 = 16;
const DESTROYED: u8 = 17;
const UNMAPPED: u8 = 18;
const MAP_REQUEST: u8 = 20;
const CONFIGURED: u8 = 22;
const CONFIGURE_REQUEST: u8 = 23;
const PROPERTY: u8 = 28;
const SELECTION_REQUEST: u8 = 30;
const SELECTION: u8 = 31;
const MESSAGE: u8 = 33;
const GENERIC: u8 = 35;

/// Bits of events that a window reports.
const STRUCTURE: u32 = 1 << 17;
const SUBSTRUCTURE: u32 = 1 << 19;
const REDIRECT: u32 = 1 << 20;
const PROPERTIES: u32 = 1 << 22;

/// Bits of `ConfigureWindow`.
const X: u32 = 1;
const Y: u32 = 2;
const WIDTH: u32 = 4;
const HEIGHT: u32 = 8;
const BORDER: u32 = 16;
const STACK: u32 = 64;

/// Replies, errors and events have this length, and some have more behind it.
const PACKET: usize = 32;
/// Longest text or list of a window that is read, in words.
const LONGEST: u32 = 256;
/// The same for icons. Programs have several sizes there, the small ones mostly first.
const LONGEST_ICON: u32 = 128 * 1024;
/// Most windows, and most bytes that wait for Xwayland.
const WINDOWS: usize = 4096;
const WAITING: usize = 1024 * 1024;

fn half(data: &[u8], at: usize) -> u16 {
    data.get(at..at + 2)
        .map_or(0, |b| u16::from_le_bytes([b[0], b[1]]))
}

fn word(data: &[u8], at: usize) -> u32 {
    u32::from(half(data, at)) | u32::from(half(data, at + 2)) << 16
}

/// A window of a program, a child of the root.
#[derive(Default)]
struct Window {
    id: u32,
    /// Menus and the like, which no window manager may touch.
    menu: bool,
    position: (i32, i32),
    size: (u32, u32),
    surface: Option<u32>,
    title: String,
    /// The names of its program, one per line.
    program: String,
    icon: Option<Icon>,
    /// The icon or the names are new.
    new_icon: bool,
    /// The program was made for Linux.
    linux: bool,
    /// The title comes from `_NET_WM_NAME`, which is better than `WM_NAME`.
    modern: bool,
    /// It wants a message before it closes, and when it gets the keyboard.
    closes: bool,
    takes_focus: bool,
    least: (i32, i32),
    most: (i32, i32),
    /// Size of a row and a column, and what is around them.
    step: (i32, i32),
    base: (i32, i32),
}

/// What an answer is about.
#[derive(Clone, Copy)]
enum Wait {
    Atom(usize),
    Composite,
    Fixes,
    Version,
    /// The text that a program has copied.
    Text,
    Property(u32, u32),
    Resources,
    /// The process that this window belongs to.
    Process(u32),
}

/// What happened, for the Wayland side.
enum News {
    /// This window is drawn in this surface.
    Linked(u32, u32),
    /// Its title or its limits are different.
    Changed(u32),
    /// The window in this surface is closed or hidden.
    Gone(u32),
    /// The program asked to minimize its window (`WM_CHANGE_STATE` = IconicState).
    Minimize(u32),
    /// A PNG image copied from an X11 program.
    Image(Vec<u8>),
}

pub struct X11 {
    pub fd: Owned,
    /// Xwayland as a client of Wayland.
    pub client: usize,
    process: i32,
    input: Vec<u8>,
    output: Vec<u8>,
    greeted: bool,
    /// Programs can connect.
    pub ready: bool,
    /// Number of the last request.
    sequence: u16,
    waits: VecDeque<(u16, Wait)>,
    atoms: [u32; ATOMS.len()],
    composite: u8,
    /// Of the extension X-Resource, which knows the processes of programs.
    resources: Option<u8>,
    /// The event that tells who has copied something.
    copies: Option<u8>,
    /// The last text that came from X.
    text: String,
    /// PNG image shared on the clipboard with X11 clients.
    image: Option<Vec<u8>>,
    root: u32,
    /// A window of the manager itself, which nobody sees.
    own: u32,
    windows: Vec<Window>,
    pub over: bool,
}

impl X11 {
    fn new(fd: Owned, client: usize, process: i32) -> Self {
        // Little endian, version 11.0, no password.
        let hello = [b'l', 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        Self {
            fd,
            client,
            process,
            input: Vec::new(),
            output: hello.into(),
            greeted: false,
            ready: false,
            sequence: 0,
            waits: VecDeque::new(),
            atoms: [0; ATOMS.len()],
            composite: 0,
            resources: None,
            copies: None,
            text: String::new(),
            image: None,
            root: 0,
            own: 0,
            windows: Vec::new(),
            over: false,
        }
    }

    pub fn waits(&self) -> bool {
        !self.output.is_empty()
    }

    pub fn flush(&mut self) {
        while !self.output.is_empty() {
            match sys::send(&self.fd, &self.output, None) {
                Io::Done(count) => drop(self.output.drain(..count)),
                Io::Later => break,
                Io::End => {
                    self.over = true;
                    return;
                }
            }
        }
        self.over |= self.output.len() > WAITING;
    }

    // Requests.

    fn request_with(&mut self, code: u8, detail: u8, words: &[u32], text: &[u8]) {
        let len = 1 + words.len() + text.len().div_ceil(4);
        self.output.extend_from_slice(&[code, detail]);
        self.output.extend_from_slice(&(len as u16).to_le_bytes());
        for word in words {
            self.output.extend_from_slice(&word.to_le_bytes());
        }
        self.output.extend_from_slice(text);
        let padded = self.output.len() + (text.len().next_multiple_of(4) - text.len());
        self.output.resize(padded, 0);
        self.sequence = self.sequence.wrapping_add(1);
    }

    fn request(&mut self, code: u8, detail: u8, words: &[u32]) {
        self.request_with(code, detail, words, &[]);
    }

    /// The last request has an answer.
    fn expect(&mut self, wait: Wait) {
        self.waits.push_back((self.sequence, wait));
    }

    fn set_property(&mut self, window: u32, name: u32, kind: u32, words: &[u32]) {
        let mut all = [window, name, kind, 32, words.len() as u32].to_vec();
        all.extend_from_slice(words);
        self.request(CHANGE_PROPERTY, 0, &all);
    }

    fn ask_property(&mut self, window: u32, name: u32) {
        let longest = match name == self.atoms[NET_ICON] {
            true => LONGEST_ICON,
            false => LONGEST,
        };
        self.request(GET_PROPERTY, 0, &[window, name, 0, 0, longest]);
        self.expect(Wait::Property(window, name));
    }

    /// A message of `WM_PROTOCOLS`.
    fn tell(&mut self, window: u32, what: usize) {
        let kind = u32::from(MESSAGE) | 32 << 8;
        let (protocols, what) = (self.atoms[PROTOCOLS], self.atoms[what]);
        self.request(
            SEND_EVENT,
            0,
            &[window, 0, kind, window, protocols, what, 0, 0, 0, 0],
        );
    }

    fn find(&mut self, id: u32) -> Option<&mut Window> {
        self.windows.iter_mut().find(|window| window.id == id)
    }

    /// The user or the desktop has chosen a size.
    pub fn resize(&mut self, id: u32, (width, height): (i32, i32)) {
        if width > 0 && height > 0 {
            let values = [id, WIDTH | HEIGHT, width as u32, height as u32];
            self.request(CONFIGURE_WINDOW, 0, &values);
        }
    }

    /// Where the desktop shows the window. Programs find the place for their menus from that.
    pub fn place(&mut self, id: u32, (x, y): (i32, i32)) {
        let Some(window) = self.find(id) else {
            return;
        };
        if window.position != (x, y) {
            window.position = (x, y);
            self.request(CONFIGURE_WINDOW, 0, &[id, X | Y, x as u32, y as u32]);
        }
        self.flush();
    }

    /// Above all others, as X only sends the pointer to the topmost window at a place.
    pub fn raise(&mut self, id: u32) {
        const ABOVE: u32 = 0;
        self.request(CONFIGURE_WINDOW, 0, &[id, STACK, ABOVE]);
    }

    /// This window has the keyboard, or none.
    pub fn focus(&mut self, id: Option<u32>) {
        const PARENT: u8 = 2;
        let takes = id.and_then(|id| self.find(id)).map(|w| w.takes_focus);
        self.request(SET_INPUT_FOCUS, PARENT, &[id.unwrap_or(0), 0]);
        if let Some(id) = id {
            self.raise(id);
            if takes == Some(true) {
                self.tell(id, TAKE_FOCUS);
            }
        }
        let (root, active) = (self.root, self.atoms[ACTIVE]);
        self.set_property(root, active, WINDOW, &[id.unwrap_or(0)]);
    }

    pub fn close(&mut self, id: u32) {
        match self.find(id).map(|window| window.closes) {
            Some(true) => self.tell(id, DELETE_WINDOW),
            Some(false) => self.request(KILL_CLIENT, 0, &[id]),
            None => {}
        }
    }

    /// The surface is gone, and its number may get another meaning.
    pub fn unlink(&mut self, surface: u32) {
        for window in &mut self.windows {
            if window.surface == Some(surface) {
                window.surface = None;
            }
        }
    }

    // What Xwayland sends.

    /// Reads what has arrived, and does what it asks for.
    fn receive(&mut self) -> Vec<News> {
        let mut news = Vec::new();
        loop {
            match sys::receive(&self.fd, &mut self.input, &mut Vec::new()) {
                Io::Done(_) => {}
                Io::Later => break,
                Io::End => {
                    self.over = true;
                    break;
                }
            }
        }
        let input = core::mem::take(&mut self.input);
        let mut rest = &input[..];
        while !self.over
            && let Some(len) = self.length(rest)
            && let Some((packet, more)) = rest.split_at_checked(len)
        {
            rest = more;
            if !self.greeted {
                self.greet(packet);
                continue;
            }
            match packet[0] {
                0 | 1 => {
                    let sequence = half(packet, 2);
                    let place = self.waits.iter().position(|(s, _)| *s == sequence);
                    if let Some((_, wait)) = place.and_then(|place| self.waits.remove(place)) {
                        // After an error the answer is empty.
                        let empty = [0; PACKET];
                        let answer = if packet[0] == 1 { packet } else { &empty };
                        news.extend(self.answer(wait, answer));
                    }
                }
                _ => news.extend(self.event(packet)),
            }
        }
        self.input = rest.to_vec();
        news
    }

    /// Length of the packet that `data` starts with.
    fn length(&self, data: &[u8]) -> Option<usize> {
        if !self.greeted {
            return (data.len() >= 8).then(|| 8 + usize::from(half(data, 6)) * 4);
        }
        let more = match *data.first()? {
            1 | GENERIC => word(data, 4) as usize * 4,
            _ => 0,
        };
        (data.len() >= PACKET).then_some(PACKET + more)
    }

    /// The first answer: numbers for our objects, and the root window.
    fn greet(&mut self, packet: &[u8]) {
        if packet[0] != 1 {
            println!("[wayland] Xwayland refuses the window manager");
            self.over = true;
            return;
        }
        let vendor = usize::from(half(packet, 24)).next_multiple_of(4);
        let formats = usize::from(packet.get(29).copied().unwrap_or(0));
        self.root = word(packet, 40 + vendor + formats * 8);
        self.own = word(packet, 12);
        self.greeted = true;
        for (i, name) in ATOMS.iter().enumerate() {
            self.request_with(INTERN_ATOM, 0, &[name.len() as u32], name.as_bytes());
            self.expect(Wait::Atom(i));
        }
        let name = b"Composite";
        self.request_with(QUERY_EXTENSION, 0, &[name.len() as u32], name);
        self.expect(Wait::Composite);
    }

    // Clipboard.

    /// Updates the PNG image offered to X11 clients on CLIPBOARD.
    pub fn set_image(&mut self, image: Option<Vec<u8>>) {
        let has = image.is_some();
        self.image = image;
        if self.ready && has {
            let (own, clipboard) = (self.own, self.atoms[CLIPBOARD]);
            self.request(SET_SELECTION_OWNER, 0, &[own, clipboard, 0]);
        }
    }

    /// The desktop has a text that X does not know: this program says it has copied it.
    pub fn offer_text(&mut self) {
        let text = screen::paste().unwrap_or_default();
        if self.ready && ((!text.is_empty() && text != self.text) || self.image.is_some()) {
            let (own, clipboard) = (self.own, self.atoms[CLIPBOARD]);
            self.request(SET_SELECTION_OWNER, 0, &[own, clipboard, 0]);
        }
    }

    /// A program of X has copied something, or there is an answer about it.
    fn ask_text(&mut self) {
        let atoms = self.atoms;
        let words = [self.own, atoms[CLIPBOARD], atoms[UTF8], atoms[COPIED], 0];
        self.request(CONVERT_SELECTION, 0, &words);
    }

    /// Falls back to asking for `image/png` when an X11 selection had no UTF-8 text.
    fn ask_image(&mut self) {
        let atoms = self.atoms;
        let words = [
            self.own,
            atoms[CLIPBOARD],
            atoms[IMAGE_PNG],
            atoms[COPIED],
            0,
        ];
        self.request(CONVERT_SELECTION, 0, &words);
    }

    fn take_text(&mut self, packet: &[u8]) -> Option<News> {
        let kind = word(packet, 8);
        let len = word(packet, 16) as usize * usize::from(packet[1] / 8);
        let data = packet.get(PACKET..PACKET + len).unwrap_or(&[]);
        if kind == self.atoms[IMAGE_PNG] && !data.is_empty() && word(packet, 12) == 0 {
            self.image = Some(data.to_vec());
            return Some(News::Image(data.to_vec()));
        }
        // Longer ones come in parts, and the desktop has no room for them.
        let known = kind == self.atoms[UTF8] || kind == STRING;
        if !known || data.is_empty() || word(packet, 12) != 0 {
            return None;
        }
        self.image = None;
        self.text = String::from_utf8_lossy(data).into_owned();
        if screen::copy(&self.text).is_err() {
            println!("[wayland] The clipboard has no room for {len} bytes");
        }
        None
    }

    /// A program of X wants the text or PNG image of the desktop.
    fn give_text(&mut self, packet: &[u8]) {
        const MAX_X_IMAGE: usize = 240 * 1024;
        let [time, _, from, selection, target, property] =
            [4, 8, 12, 16, 20, 24].map(|at| word(packet, at));
        // Old programs give no property.
        let property = if property == 0 { target } else { property };
        let atoms = self.atoms;
        let mut given = property;
        if target == atoms[TARGETS] {
            let mut known = Vec::from([atoms[TARGETS], atoms[UTF8], atoms[ANY_TEXT], STRING]);
            if self.image.is_some() {
                known.push(atoms[IMAGE_PNG]);
            }
            self.set_property(from, property, ATOM, &known);
        } else if target == atoms[IMAGE_PNG]
            && let Some(bytes) = self.image.clone()
            && bytes.len() <= MAX_X_IMAGE
        {
            let words = [from, property, atoms[IMAGE_PNG], 8, bytes.len() as u32];
            self.request_with(CHANGE_PROPERTY, 0, &words, &bytes);
        } else if [atoms[UTF8], atoms[ANY_TEXT], STRING].contains(&target) {
            let text = screen::paste().unwrap_or_default();
            // `STRING` is Latin-1.
            let latin = |c: char| u8::try_from(u32::from(c)).unwrap_or(b'?');
            let (kind, bytes) = match target {
                STRING => (STRING, text.chars().map(latin).collect()),
                _ => (atoms[UTF8], text.into_bytes()),
            };
            let words = [from, property, kind, 8, bytes.len() as u32];
            self.request_with(CHANGE_PROPERTY, 0, &words, &bytes);
        } else {
            given = 0;
        }
        let kind = SELECTION.into();
        let event = [from, 0, kind, time, from, selection, target, given, 0, 0];
        self.request(SEND_EVENT, 0, &event);
    }

    /// All numbers are known: becomes the window manager. Then Xwayland lets programs in.
    fn manage(&mut self) {
        const MANUAL: u32 = 1;
        const INPUT_ONLY: u32 = 2 << 16;
        let (root, own) = (self.root, self.own);
        self.request(
            CREATE_WINDOW,
            0,
            &[own, root, 0, 1 | 1 << 16, INPUT_ONLY, 0, 0],
        );
        self.request(
            CHANGE_ATTRIBUTES,
            0,
            &[root, 1 << 11, SUBSTRUCTURE | REDIRECT | PROPERTIES],
        );
        self.request(self.composite, QUERY_VERSION, &[0, 4]);
        self.expect(Wait::Version);
        self.request(self.composite, REDIRECT_SUBWINDOWS, &[root, MANUAL]);
        let atoms = self.atoms;
        self.set_property(root, atoms[CHECK], WINDOW, &[own]);
        self.set_property(own, atoms[CHECK], WINDOW, &[own]);
        let name = b"Hollow Star";
        let words = [own, atoms[NET_NAME], atoms[UTF8], 8, name.len() as u32];
        self.request_with(CHANGE_PROPERTY, 0, &words, name);
        let known = [ACTIVE, NET_NAME, CHECK, NET_CLOSE].map(|atom| atoms[atom]);
        self.set_property(root, atoms[SUPPORTED], ATOM, &known);
        self.request(SET_SELECTION_OWNER, 0, &[own, atoms[MANAGER], 0]);
        let name = b"XFIXES";
        self.request_with(QUERY_EXTENSION, 0, &[name.len() as u32], name);
        self.expect(Wait::Fixes);
        let name = b"X-Resource";
        self.request_with(QUERY_EXTENSION, 0, &[name.len() as u32], name);
        self.expect(Wait::Resources);
        self.ready = true;
    }

    fn answer(&mut self, wait: Wait, packet: &[u8]) -> Option<News> {
        match wait {
            Wait::Atom(i) => self.atoms[i] = word(packet, 8),
            Wait::Composite if packet[8] != 0 => {
                self.composite = packet[9];
                self.manage();
            }
            Wait::Composite => {
                println!("[wayland] Xwayland has no Composite extension");
                self.over = true;
            }
            Wait::Fixes if packet[8] != 0 => {
                const OWNER_CHANGES: u32 = 1;
                let (code, own) = (packet[9], self.own);
                self.copies = Some(packet[10]);
                self.request(code, QUERY_VERSION, &[2, 0]);
                self.expect(Wait::Version);
                let words = [own, self.atoms[CLIPBOARD], OWNER_CHANGES];
                self.request(code, WATCH_SELECTION, &words);
            }
            Wait::Fixes | Wait::Version => {}
            Wait::Resources => self.resources = (packet[8] != 0).then_some(packet[9]),
            Wait::Process(id) => {
                // One answer: which program, that it is a process, four bytes, and the number.
                let known = word(packet, 8) == 1 && packet.len() >= PACKET + 16;
                self.find(id)?.linux = known && sys::is_linux(word(packet, PACKET + 12));
                return Some(News::Changed(id));
            }
            Wait::Text => return self.take_text(packet),
            Wait::Property(id, name) => {
                let size = usize::from(packet[1] / 8);
                let len = word(packet, 16) as usize * size;
                let data = packet.get(PACKET..PACKET + len).unwrap_or(&[]);
                let atoms = self.atoms;
                self.find(id)?.learn(name, data, &atoms);
                return Some(News::Changed(id));
            }
        }
        None
    }

    fn event(&mut self, packet: &[u8]) -> Option<News> {
        // The highest bit marks events from other programs.
        let kind = packet[0] & 0x7F;
        let id = word(packet, 8);
        let pair = |at| {
            let value = |at| i32::from(half(packet, at) as i16);
            (value(at), value(at + 2))
        };
        match kind {
            kind if Some(kind) == self.copies => {
                let owner = word(packet, 8);
                if owner != 0 && owner != self.own {
                    self.ask_text();
                }
            }
            SELECTION => {
                let target = word(packet, 16);
                let prop = word(packet, 20);
                if prop != 0 {
                    const TAKE: u8 = 1;
                    let words_max: u32 = if target == self.atoms[IMAGE_PNG] {
                        60 * 1024
                    } else {
                        CLIPBOARD_SIZE as u32 / 4
                    };
                    let words = [self.own, self.atoms[COPIED], 0, 0, words_max];
                    self.request(GET_PROPERTY, TAKE, &words);
                    self.expect(Wait::Text);
                } else if target == self.atoms[UTF8] {
                    self.ask_image();
                }
            }
            SELECTION_REQUEST => self.give_text(packet),
            CREATED if self.windows.len() < WINDOWS => {
                self.windows.push(Window {
                    id,
                    menu: packet[22] != 0,
                    position: pair(12),
                    size: (half(packet, 16).into(), half(packet, 18).into()),
                    ..Window::default()
                });
            }
            UNMAPPED | DESTROYED if packet[0] == kind => {
                let surface = self.find(id)?.surface.take();
                if kind == DESTROYED {
                    self.windows.retain(|window| window.id != id);
                }
                return surface.map(News::Gone);
            }
            CONFIGURED => {
                let window = self.find(id)?;
                window.size = (half(packet, 20).into(), half(packet, 22).into());
                window.menu = packet[26] != 0;
                window.position = pair(16);
                return window.menu.then_some(News::Changed(id));
            }
            MAP_REQUEST => self.show(id),
            CONFIGURE_REQUEST => self.allow(packet),
            PROPERTY => {
                let (id, name) = (word(packet, 4), word(packet, 8));
                let known = [NET_NAME, PROTOCOLS, NET_ICON].map(|atom| self.atoms[atom]);
                if self.find(id).is_some()
                    && (known.contains(&name) || [NAME, NORMAL_HINTS, CLASS].contains(&name))
                {
                    self.ask_property(id, name);
                }
            }
            MESSAGE => {
                let (id, kind, value) = (word(packet, 4), word(packet, 8), word(packet, 12));
                if kind == self.atoms[SURFACE_ID] {
                    self.unlink(value);
                    self.find(id)?.surface = Some(value);
                    return Some(News::Linked(id, value));
                }
                if kind == self.atoms[NET_CLOSE] {
                    self.close(id);
                }
                if kind == self.atoms[CHANGE_STATE] && value == 3 {
                    return self.find(id)?.surface.map(News::Minimize);
                }
            }
            _ => {}
        }
        None
    }

    /// A program wants its window to appear.
    fn show(&mut self, id: u32) {
        const NORMAL: u32 = 1;
        self.request(CHANGE_ATTRIBUTES, 0, &[id, 1 << 11, PROPERTIES]);
        // Before the window can appear, so that it looks right from the start.
        if let Some(code) = self.resources {
            const PROCESS: u32 = 2;
            self.request(code, QUERY_CLIENTS, &[1, id, PROCESS]);
            self.expect(Wait::Process(id));
        }
        for name in [
            NAME,
            NORMAL_HINTS,
            CLASS,
            self.atoms[NET_NAME],
            self.atoms[PROTOCOLS],
            self.atoms[NET_ICON],
        ] {
            self.ask_property(id, name);
        }
        self.request(CONFIGURE_WINDOW, 0, &[id, X | Y | BORDER, 0, 0, 0]);
        let state = self.atoms[STATE];
        self.set_property(id, state, state, &[NORMAL, 0]);
        self.request(MAP_WINDOW, 0, &[id]);
    }

    /// A program wants another size or place. It gets the size.
    fn allow(&mut self, packet: &[u8]) {
        let (id, mask) = (word(packet, 8), u32::from(half(packet, 26)));
        let new = (u32::from(half(packet, 20)), u32::from(half(packet, 22)));
        let Some(window) = self.find(id) else {
            return;
        };
        let (menu, old, position) = (window.menu, window.size, window.position);
        let size = (
            if mask & WIDTH != 0 { new.0 } else { old.0 },
            if mask & HEIGHT != 0 { new.1 } else { old.1 },
        );
        let (x, y) = match menu {
            true => (
                half(packet, 16) as i16 as i32,
                half(packet, 18) as i16 as i32,
            ),
            false => position,
        };
        let all = X | Y | WIDTH | HEIGHT | BORDER;
        self.request(
            CONFIGURE_WINDOW,
            0,
            &[id, all, x as u32, y as u32, size.0, size.1, 0],
        );
        if size == old && !menu {
            // Nothing changes, which X would not report, and the program waits for an answer.
            let place = x as u32 & 0xFFFF | (y as u32) << 16;
            let event = [CONFIGURED.into(), id, id, 0, place, size.0 | size.1 << 16];
            let mut words = [id, STRUCTURE].to_vec();
            words.extend_from_slice(&event);
            words.extend_from_slice(&[0, 0]);
            self.request(SEND_EVENT, 0, &words);
        }
    }
}

impl Window {
    /// Reads one property. It is empty if the window does not have it.
    fn learn(&mut self, name: u32, data: &[u8], atoms: &[u32; ATOMS.len()]) {
        if name == NAME && !self.modern {
            // Latin-1, unless the program says more than it may.
            self.title = match core::str::from_utf8(data) {
                Ok(text) => text.into(),
                Err(_) => data.iter().map(|byte| char::from(*byte)).collect(),
            };
        } else if name == atoms[NET_NAME] && !data.is_empty() {
            self.title = String::from_utf8_lossy(data).into_owned();
            self.modern = true;
        } else if name == NORMAL_HINTS {
            const LEAST: u32 = 1 << 4;
            const MOST: u32 = 1 << 5;
            let flags = word(data, 0);
            let pair = |at| (word(data, at) as i32, word(data, at + 4) as i32);
            self.least = if flags & LEAST != 0 { pair(20) } else { (0, 0) };
            self.most = if flags & MOST != 0 { pair(28) } else { (0, 0) };
            const STEP: u32 = 1 << 6;
            const BASE: u32 = 1 << 8;
            self.step = if flags & STEP != 0 { pair(36) } else { (0, 0) };
            // Some say 0, 0, although there is a border around the text.
            let base = if flags & BASE != 0 { pair(60) } else { (0, 0) };
            self.base = if base == (0, 0) { self.least } else { base };
        } else if name == atoms[PROTOCOLS] {
            let has = |atom: usize| data.chunks(4).any(|part| word(part, 0) == atoms[atom]);
            (self.closes, self.takes_focus) = (has(DELETE_WINDOW), has(TAKE_FOCUS));
        } else if name == CLASS {
            // The class says more than the name of this window, which may be `Navigator`.
            let mut names = data.split(|byte| *byte == 0).map(String::from_utf8_lossy);
            let (instance, class) = (names.next(), names.next());
            self.program = class.unwrap_or_default().into_owned();
            let other = instance.filter(|name| !name.eq_ignore_ascii_case(&self.program));
            if let Some(other) = other {
                self.program.push('\n');
                self.program.push_str(&other);
            }
            self.new_icon = true;
        } else if name == atoms[NET_ICON] && !data.is_empty() {
            let pixels = data.as_chunks().0.iter();
            let pixels: Vec<u32> = pixels.map(|pixel| u32::from_le_bytes(*pixel)).collect();
            self.icon = Icon::choose(&pixels);
            self.new_icon = true;
        }
    }
}

impl Drop for X11 {
    fn drop(&mut self) {
        sys::end(self.process);
    }
}

impl Server {
    /// Somebody wants to connect to `:0`: starts Xwayland, which takes the connection over.
    pub fn start_x11(&mut self) {
        if self.x11.is_some() || self.launch().is_some() {
            return;
        }
        println!("[wayland] Xwayland did not start");
        self.turn_away();
    }

    /// Ends the connection that waits, or it would wait for ever.
    fn turn_away(&self) {
        drop(sys::accept_one(&self.x_socket));
    }

    fn launch(&mut self) -> Option<()> {
        let free = self.clients.iter().position(Option::is_none)?;
        let (wayland, theirs) = sys::new_pair()?;
        let (manager, managed) = sys::new_pair()?;
        let process = sys::start(
            PROGRAM,
            &[
                (c":0", None),
                (c"-rootless", None),
                // The name of the socket belongs to the account, so all its programs may come.
                (c"-ac", None),
                (c"-terminate", None),
                (LINGER, None),
                (c"-listenfd", Some(&self.x_socket)),
                (c"-wm", Some(&managed)),
            ],
            (c"WAYLAND_SOCKET", &theirs),
        )?;
        self.clients[free] = Some(Client::new(wayland));
        self.x11 = Some(X11::new(manager, free, process));
        println!("[wayland] Starting Xwayland (pid {process})");
        Some(())
    }

    /// Xwayland is gone, and with it all programs of X.
    pub fn end_x11(&mut self) {
        if self.x11.take().is_some_and(|x| !x.ready) {
            println!("[wayland] Xwayland ended before it was ready");
            self.turn_away();
        }
    }

    /// Whether this client is Xwayland.
    pub fn is_x11(&self, client: usize) -> bool {
        self.x11.as_ref().is_some_and(|x| x.client == client)
    }

    /// The window of X in this surface.
    pub fn x_window(&mut self, place: Place) -> Option<u32> {
        match self.surface(place)?.role {
            Role::X11(window) => Some(window),
            _ => None,
        }
    }

    /// As [`Self::x_window`], but also a menu.
    pub fn x_any(&mut self, place: Place) -> Option<u32> {
        match self.surface(place)?.role {
            Role::X11(window) | Role::Menu(window) => Some(window),
            _ => None,
        }
    }

    /// The window that a new menu belongs to: the one under the pointer, or the active one.
    fn menu_parent(&mut self, client: usize) -> Option<u32> {
        [self.pointer, self.active]
            .into_iter()
            .flatten()
            .find_map(|place| {
                let root = self.root_of(place);
                let ours = root.client == client && self.x_window(root).is_some();
                ours.then_some(root.surface)
            })
    }

    /// Something has arrived for the window manager.
    pub fn manage_x11(&mut self) {
        let Some(client) = self.x11.as_ref().map(|x| x.client) else {
            return;
        };
        // Xwayland makes a surface before it says whose it is.
        while let Some(c) = &mut self.clients[client]
            && c.receive()
        {
            self.serve(client);
        }
        let news = self.x11.as_mut().map(X11::receive).unwrap_or_default();
        for news in news {
            let (window, linked) = match news {
                News::Linked(window, surface) => (window, Some(surface)),
                News::Changed(window) => (window, None),
                News::Gone(surface) => {
                    self.vanish(Place { client, surface });
                    continue;
                }
                News::Minimize(surface) => {
                    if let Some(window) = self
                        .surface(Place { client, surface })
                        .and_then(|s| s.window.as_ref())
                    {
                        window.minimize();
                    }
                    continue;
                }
                News::Image(bytes) => {
                    self.set_clipboard_image("image/png", bytes);
                    continue;
                }
            };
            self.update_window(client, window, linked);
        }
    }

    /// A window of X is closed or hidden. Xwayland keeps its surface for another second, for
    /// desktops that show how it vanishes and still need the picture; this one has a copy.
    fn vanish(&mut self, place: Place) {
        let Some(surface) = self.surface(place) else {
            return;
        };
        surface.close_window();
        // Pictures on their way must not open it again. A window that comes back has a new surface.
        (surface.role, surface.link, surface.shown) = (Role::None, None, true);
        self.forget(place);
    }

    /// Gives a surface what is known about its window.
    fn update_window(&mut self, client: usize, window: u32, linked: Option<u32>) {
        // A menu stays with the window that it was opened in.
        let known = self.x11.as_mut().and_then(|x| x.find(window)?.surface);
        let known = known.and_then(|surface| self.surface(Place { client, surface })?.link);
        let parent = known.map(|link| link.parent);
        let parent = parent.or_else(|| self.menu_parent(client));
        let parent = parent.and_then(|surface| {
            let window = self.x_window(Place { client, surface })?;
            let (x, y) = self.x11.as_mut()?.find(window)?.position;
            Some((surface, x, y))
        });
        let found = self.x11.as_mut().and_then(|x| x.find(window));
        let Some(found) = found else {
            return;
        };
        let Some(number) = found.surface else {
            return;
        };
        let surface = self.clients[client]
            .as_mut()
            .and_then(|c| c.surface(number));
        let Some(surface) = surface else {
            return;
        };
        surface.link = parent.filter(|_| found.menu).map(|(parent, x, y)| Link {
            parent,
            x: found.position.0 - x,
            y: found.position.1 - y,
        });
        surface.role = match surface.link {
            Some(_) => Role::Menu(window),
            None => Role::X11(window),
        };
        (surface.step, surface.base) = (found.step, found.base);
        surface.linux = found.linux;
        (surface.least, surface.most) = (found.least, found.most);
        if core::mem::take(&mut found.new_icon) || linked.is_some() {
            surface.program.clone_from(&found.program);
            surface.icon.clone_from(&found.icon);
            if let Some(window) = &surface.window {
                window.set_icon(&surface.program, surface.icon.as_ref());
            }
        }
        if surface.title != found.title {
            surface.title.clone_from(&found.title);
            if let Some(window) = &surface.window {
                window.set_title(&surface.title);
            }
        }
        if linked.is_some()
            && let Some((id, buffer)) = surface.held.take()
        {
            // The picture was here first.
            let place = Place {
                client,
                surface: number,
            };
            self.show(place, &buffer, None);
            self.release(place, Some(id));
        }
        let place = Place {
            client,
            surface: number,
        };
        if let Some(parent) = self.parent(place)
            && let Some(surface) = self.surface(place)
            && let Some(window) = &mut surface.window
        {
            window.move_to(parent);
        }
    }
}
