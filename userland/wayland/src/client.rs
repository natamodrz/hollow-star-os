//! One connected program: its objects, and what it has sent and not received yet.

use alloc::collections::VecDeque;
use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::c_int;

use crate::clipboard::{Kind, OfferKind};
use crate::cursor::Cursor;
use crate::layers::Region;
use crate::popup::Rule;
use crate::surface::{Buffer, Surface};
use crate::sys::{self, Io, Map, Owned};
use crate::wire::{Event, HEAD};

/// Most objects and most bytes that wait for a program.
const OBJECTS: usize = 16 * 1024;
const WAITING: usize = 1024 * 1024;
/// Most descriptors that no request has used yet.
const FDS: usize = 64;
/// Numbers of objects that the server makes.
const OWN: u32 = 0xFF00_0000;
const OWN_MOST: usize = 256;

pub const DISPLAY: u32 = 1;

pub enum Object {
    Display,
    Registry,
    Compositor,
    Region(Region),
    Subcompositor,
    Shm,
    /// The memory that new buffers use, and its descriptor for more.
    Pool(Owned, Rc<Map>),
    Buffer(Rc<Buffer>),
    Surface(alloc::boxed::Box<Surface>),
    /// Waits for the next picture of a surface.
    Callback,
    Seat(u32),
    Pointer(u32),
    Keyboard,
    Touch,
    Output,
    WindowManager,
    Positioner(Rule),
    /// These belong to the surface with this number.
    XdgSurface(u32),
    Toplevel(u32),
    Popup(u32),
    Layer(u32),
    Decorations,
    Decoration(u32),
    OldDecorations,
    OldDecoration,
    /// Of the clipboard, or of the selected text (`clipboard.rs`).
    DataManager(Kind),
    DataDevice(Kind),
    /// What a program has copied or is dragging, with the names of its formats and DnD actions.
    Source(Kind, Vec<String>, u32),
    Offer(OfferKind),
    /// Shapes of the pointer that the desktop draws.
    Shapes,
    ShapeDevice,
    /// Relative pointer motion (`zwp_relative_pointer_manager_v1`).
    RelativePointerManager,
    RelativePointer,
    /// Pointer lock and confinement (`zwp_pointer_constraints_v1`).
    PointerConstraints,
    LockedPointer(u32),
    ConfinedPointer(u32),
}

pub struct Client {
    pub fd: Owned,
    objects: Vec<Option<Object>>,
    /// Those with numbers from [`OWN`] on.
    own: Vec<Option<Object>>,
    pub cursor: Option<Cursor>,
    /// Made for Linux.
    pub linux: bool,
    pub input: Vec<u8>,
    pub fds: VecDeque<Owned>,
    output: Vec<u8>,
    /// Where descriptors belong in `output`.
    passed: VecDeque<(usize, Passed)>,
    pub over: bool,
}

/// A descriptor on its way to a program.
enum Passed {
    /// It stays open for ever.
    Kept(c_int),
    Shared(Rc<Owned>),
}

impl Passed {
    fn number(&self) -> c_int {
        match self {
            Self::Kept(fd) => *fd,
            Self::Shared(fd) => fd.number(),
        }
    }
}

/// Why a request was refused: the object, the number of the error and its name.
pub type Refusal = (u32, u32, &'static str);

/// Numbers of errors of `wl_display`.
pub const INVALID_OBJECT: u32 = 0;
pub const INVALID_METHOD: u32 = 1;
pub const NO_MEMORY: u32 = 2;

impl Client {
    pub fn new(fd: Owned) -> Self {
        let linux = sys::peer(&fd).is_some_and(sys::is_linux);
        Self {
            fd,
            linux,
            objects: [None, Some(Object::Display)].into(),
            own: Vec::new(),
            cursor: None,
            input: Vec::new(),
            fds: VecDeque::new(),
            output: Vec::new(),
            passed: VecDeque::new(),
            over: false,
        }
    }

    pub fn get(&self, id: u32) -> Option<&Object> {
        match id.checked_sub(OWN) {
            Some(own) => self.own.get(own as usize)?.as_ref(),
            None => self.objects.get(id as usize)?.as_ref(),
        }
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Object> {
        match id.checked_sub(OWN) {
            Some(own) => self.own.get_mut(own as usize)?.as_mut(),
            None => self.objects.get_mut(id as usize)?.as_mut(),
        }
    }

    pub fn surface(&mut self, id: u32) -> Option<&mut Surface> {
        match self.get_mut(id)? {
            Object::Surface(surface) => Some(surface),
            _ => None,
        }
    }

    /// Programs choose the numbers of their objects, one after the other.
    pub fn add(&mut self, id: u32, object: Object) -> Result<(), Refusal> {
        let place = id as usize;
        if place == self.objects.len() && place < OBJECTS {
            self.objects.push(Some(object));
            return Ok(());
        }
        match self.objects.get_mut(place) {
            Some(free) if free.is_none() && id > DISPLAY => {
                *free = Some(object);
                Ok(())
            }
            _ => Err((DISPLAY, INVALID_OBJECT, "bad number for a new object")),
        }
    }

    /// An object of the server, whose number an event tells.
    pub fn add_own(&mut self, object: Object) -> Option<u32> {
        let free = self.own.iter().position(Option::is_none);
        let place = free.unwrap_or(self.own.len());
        if place == self.own.len() {
            if place == OWN_MOST {
                return None;
            }
            self.own.push(None);
        }
        self.own[place] = Some(object);
        Some(OWN + place as u32)
    }

    /// The program may use the number again.
    pub fn remove(&mut self, id: u32) {
        if let Some(own) = id.checked_sub(OWN) {
            if let Some(object) = self.own.get_mut(own as usize) {
                *object = None;
            }
            return;
        }
        if let Some(object) = self.objects.get_mut(id as usize)
            && object.take().is_some()
        {
            self.event(DISPLAY, 1).uint(id);
        }
    }

    /// Numbers of the objects that `wanted` chooses.
    pub fn all(&self, wanted: impl Fn(&Object) -> bool) -> Vec<u32> {
        let objects = (0..).zip(&self.objects);
        let chosen = objects.filter(|(_, object)| object.as_ref().is_some_and(&wanted));
        chosen.map(|(id, _)| id).collect()
    }

    pub fn surfaces(&mut self) -> impl Iterator<Item = (u32, &mut Surface)> {
        let objects = (0..).zip(&mut self.objects);
        objects.filter_map(|(id, object)| match object {
            Some(Object::Surface(surface)) => Some((id, &mut **surface)),
            _ => None,
        })
    }

    pub fn event(&mut self, object: u32, code: u16) -> Event<'_> {
        Event::new(&mut self.output, object, code)
    }

    /// The next event carries this descriptor, which must stay open.
    pub fn pass(&mut self, fd: c_int) {
        let place = self.output.len();
        self.passed.push_back((place, Passed::Kept(fd)));
    }

    /// As [`Self::pass`], and the descriptor is closed when it was sent and nobody has it.
    pub fn pass_shared(&mut self, fd: &Rc<Owned>) {
        let place = self.output.len();
        self.passed.push_back((place, Passed::Shared(fd.clone())));
    }

    /// Tells the program what it did wrong, and ends the connection.
    pub fn refuse(&mut self, (object, code, text): Refusal) {
        libdelta::println!("[wayland] A program made an error at object {object}: {text}");
        let text = format!("{text} (object {object})");
        self.event(DISPLAY, 0).uint(object).uint(code).text(&text);
        self.flush();
        self.over = true;
    }

    /// Returns whether something has arrived.
    pub fn receive(&mut self) -> bool {
        let mut fds = Vec::new();
        let result = sys::receive(&self.fd, &mut self.input, &mut fds);
        self.over |= matches!(result, Io::End);
        self.fds.extend(fds);
        self.over |= self.fds.len() > FDS;
        matches!(result, Io::Done(_)) && !self.over
    }

    /// Length of the first request if all of it is here.
    pub fn next_request(&mut self) -> Option<usize> {
        let head = self.input.first_chunk::<HEAD>()?;
        let len = usize::from(u16::from_ne_bytes([head[6], head[7]]));
        if len < HEAD || !len.is_multiple_of(4) {
            self.over = true;
            return None;
        }
        (self.input.len() >= len).then_some(len)
    }

    pub fn waits(&self) -> bool {
        !self.output.is_empty()
    }

    /// Sends as much as possible.
    pub fn flush(&mut self) {
        let mut sent = 0;
        while sent < self.output.len() {
            // A descriptor goes with the first byte of its event.
            let pass = self.passed.front().filter(|(at, _)| *at == sent);
            let pass = pass.map(|(_, fd)| fd.number());
            let mut later = self.passed.iter().skip(usize::from(pass.is_some()));
            let end = later.next().map_or(self.output.len(), |(at, _)| *at);
            match sys::send(&self.fd, &self.output[sent..end], pass) {
                Io::Done(count) => {
                    sent += count;
                    if pass.is_some() {
                        self.passed.pop_front();
                    }
                }
                Io::Later => break,
                Io::End => {
                    self.over = true;
                    break;
                }
            }
        }
        self.output.drain(..sent);
        for (at, _) in &mut self.passed {
            *at -= sent;
        }
        self.over |= self.output.len() > WAITING;
    }
}
