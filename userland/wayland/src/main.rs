//! Wayland server. Programs from Linux connect to the socket `wayland-0`, and each of their
//! windows is a window of `svc.desktop`, with our title bar, dock and Alt+Tab. The pictures are
//! drawn by the programs in shared memory (`wl_shm`).
//!
//! The desktop starts this program when one of the account wants to connect, and it ends when
//! nobody has used it for a while. Files:
//! - `wire.rs`: messages; `sys.rs`: sockets and memory of `libdelta-posix`
//! - `client.rs`: a connected program and its objects; `requests.rs`: what it asks for
//! - `surface.rs`: pictures; `layers.rs`: pictures in others; `screen.rs`: windows on the desktop
//! - `input.rs`: keyboard and pointer; `keys.rs`, `keymap.xkb`: keys
//! - `popup.rs`: menus; `cursor.rs`: pointers of programs; `clipboard.rs`: the clipboard
//! - `x11.rs`: programs of X11 through Xwayland, and their window manager

#![no_std]
#![no_main]

extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::{c_char, c_int};

use libdelta::{println, uptime_ms};

use client::Client;
use clipboard::{Drag, Kind, Transfer};
use keys::Keys;
use screen::Input;
use sys::{Owned, POLLIN, POLLOUT, Pollfd};
use x11::X11;

mod client;
mod clipboard;
mod cursor;
mod input;
mod keys;
mod layers;
mod popup;
mod requests;
mod screen;
mod surface;
mod sys;
mod wire;
mod x11;

/// Where programs look: `$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY`, as `libdelta-posix` sets them. Names
/// below `/run` have no files and belong to the account.
const SOCKET: &str = "/run/user/wayland-0";
const CLIENTS: usize = 16;
/// The server ends after this time without a program.
const IDLE_MS: u64 = 30_000;
/// Programs draw at most about 60 pictures a second, also when nobody sees them.
const FRAME_MS: u64 = 15;

/// A surface of a client. Clients keep their numbers.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub client: usize,
    pub surface: u32,
}

pub struct Server {
    pub clients: Vec<Option<Client>>,
    /// The keyboard map, and its length with the zero at the end.
    pub keymap: Owned,
    pub keymap_len: u32,
    pub keys: Keys,
    /// Mouse buttons that are down.
    pub buttons: u8,
    /// The window that is active on the desktop, and the surface that gets its keys: a menu may
    /// have them instead.
    pub active: Option<Place>,
    pub focus: Option<Place>,
    pub pointer: Option<Place>,
    /// Where the pointer is in the picture.
    pub at: (i32, i32),
    serial: u32,
    /// Text or images on their way, who has copied something, and the text that is selected.
    pub transfers: Vec<Transfer>,
    pub sources: Vec<(Kind, Place)>,
    pub selected: String,
    /// Binary image on the clipboard (`(mime, bytes)`), shared between Wayland and X11.
    pub clip_image: Option<(String, Vec<u8>)>,
    /// Active drag-and-drop session, if any.
    pub drag: Option<Drag>,
    /// Where programs of X11 connect.
    pub x_socket: Owned,
    /// Xwayland while it runs.
    pub x11: Option<X11>,
    ended: bool,
}

impl Server {
    pub fn next_serial(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }

    /// The surface that has this window of the desktop.
    fn find_window(&mut self, number: u8) -> Option<Place> {
        let clients = self.clients.iter_mut().enumerate();
        clients
            .filter_map(|(i, client)| Some((i, client.as_mut()?)))
            .find_map(|(client, c)| {
                let mut surfaces = c.surfaces();
                let has =
                    |s: &surface::Surface| s.window.as_ref().is_some_and(|w| w.number == number);
                let surface = surfaces.find(|(_, s)| has(s))?.0;
                Some(Place { client, surface })
            })
    }

    /// A number for a new window.
    pub fn free_number(&mut self) -> Option<u8> {
        (1..=u8::MAX).find(|number| self.find_window(*number).is_none())
    }

    /// Answers `wl_surface.frame` for pictures that are on the screen. Returns in how many
    /// milliseconds the next answer is due.
    fn answer_frames(&mut self) -> Option<u64> {
        let now = uptime_ms();
        let mut next: Option<u64> = None;
        for client in self.clients.iter_mut().flatten() {
            let mut done = Vec::new();
            for (_, surface) in client.surfaces() {
                if !surface.shown || surface.frames.is_empty() {
                    continue;
                }
                let due = surface.answered + FRAME_MS;
                if now < due {
                    let left = due - now;
                    next = Some(next.map_or(left, |next| next.min(left)));
                    continue;
                }
                surface.answered = now;
                done.append(&mut surface.frames);
            }
            for callback in done {
                client.event(callback, 0).uint(now as u32);
                client.remove(callback);
            }
        }
        next
    }

    fn drop_clients(&mut self) {
        for i in 0..self.clients.len() {
            if self.clients[i].as_ref().is_some_and(|c| c.over) {
                let lost = |place: &Option<Place>| place.is_some_and(|p| p.client == i);
                if lost(&self.focus) {
                    self.focus = None;
                }
                if lost(&self.active) {
                    self.active = None;
                }
                self.sources.retain(|(_, source)| source.client != i);
                if self.drag.as_ref().is_some_and(|d| {
                    d.origin_client == i || d.target.is_some_and(|t| t.client == i)
                }) {
                    self.drag_cancel();
                }
                if lost(&self.pointer) {
                    self.pointer = None;
                }
                // Closes its windows.
                self.clients[i] = None;
                if self.is_x11(i) {
                    self.end_x11();
                }
            }
        }
    }

    fn add_client(&mut self, fd: Owned) {
        // One more than there is room for is closed at once.
        if let Some(free) = self.clients.iter_mut().find(|c| c.is_none()) {
            *free = Some(Client::new(fd));
        }
    }
}

#[unsafe(no_mangle)]
extern "C" fn main(_: c_int, _: *mut *mut c_char, _: *mut *mut c_char) -> c_int {
    match run() {
        Some(()) => 0,
        None => {
            println!("[wayland] The server could not start");
            1
        }
    }
}

fn run() -> Option<()> {
    sys::survive_clients();
    let keymap = concat!(include_str!("keymap.xkb"), "\0");
    let mut server = Server {
        clients: (0..CLIENTS).map(|_| None).collect(),
        keymap: sys::memory_with(c"keymap", keymap.as_bytes())?,
        keymap_len: keymap.len() as u32,
        keys: Keys::default(),
        buttons: 0,
        active: None,
        focus: None,
        pointer: None,
        at: (0, 0),
        serial: 0,
        transfers: Vec::new(),
        sources: Vec::new(),
        selected: String::new(),
        clip_image: None,
        drag: None,
        x_socket: sys::listen_at(x11::SOCKET)?,
        x11: None,
        ended: false,
    };
    let (events, writer) = sys::new_pipe()?;
    let socket = sys::listen_at(SOCKET)?;
    if !sys::start_thread(screen::listen, writer.number() as usize) {
        return None;
    }
    println!("[wayland] Ready at {SOCKET}");
    let mut used = uptime_ms();
    while !server.ended {
        let due = server.answer_frames();
        for client in server.clients.iter_mut().flatten() {
            client.flush();
        }
        if let Some(x) = &mut server.x11 {
            x.flush();
            if x.over
                && let Some(client) = &mut server.clients[x.client]
            {
                client.over = true;
            }
        }
        server.drop_clients();
        let now = uptime_ms();
        if server.clients.iter().any(Option::is_some) {
            used = now;
        } else if now >= used + IDLE_MS {
            break;
        }

        let ready = |fd: &Owned, events| Pollfd {
            fd: fd.number(),
            events,
            revents: 0,
        };
        let x = match &server.x11 {
            Some(x) if x.waits() => ready(&x.fd, POLLIN | POLLOUT),
            Some(x) => ready(&x.fd, POLLIN),
            None => ready(&server.x_socket, POLLIN),
        };
        let mut fds = [ready(&events, POLLIN), ready(&socket, POLLIN), x].to_vec();
        let mut whose = Vec::new();
        for (i, client) in server.clients.iter().enumerate() {
            if let Some(client) = client {
                let output = if client.waits() { POLLOUT } else { 0 };
                fds.push(ready(&client.fd, POLLIN | output));
                whose.push(i);
            }
        }
        let clients = fds.len();
        for transfer in &server.transfers {
            let events = if transfer.writes() { POLLOUT } else { POLLIN };
            fds.push(ready(&transfer.fd, events));
        }
        sys::wait(&mut fds, due.map_or(1000, |ms| ms as i32));

        // From the last one, as those that are over leave the list.
        for i in (0..fds.len() - clients).rev() {
            if fds[clients + i].revents != 0 && server.transfer(i) {
                server.transfers.swap_remove(i);
            }
        }
        if fds[0].revents != 0 {
            let mut bytes = [0; Input::SIZE * 8];
            let count = sys::read_some(&events, &mut bytes);
            for event in bytes[..count].as_chunks().0 {
                server.input(&Input::read(event));
            }
        }
        if fds[1].revents != 0
            && let Some(fd) = sys::accept_one(&socket)
        {
            server.add_client(fd);
        }
        if fds[2].revents & !POLLOUT != 0 {
            match server.x11 {
                Some(_) => server.manage_x11(),
                None => server.start_x11(),
            }
        }
        for (i, fd) in whose.into_iter().zip(&fds[3..clients]) {
            // Writing is tried at the start of the loop. A program that ended has POLLHUP.
            if fd.revents & !POLLOUT != 0 {
                if let Some(client) = &mut server.clients[i] {
                    client.receive();
                }
                server.serve(i);
            }
        }
    }
    println!("[wayland] The server ends");
    // The windows first, while the desktop still knows them.
    server.clients.clear();
    Some(())
}
