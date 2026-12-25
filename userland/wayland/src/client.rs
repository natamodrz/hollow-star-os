//! One connected program: its objects, and what it has sent and not received yet.

use alloc::collections::VecDeque;
use alloc::format;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::ffi::c_int;

use crate::surface::{Buffer, Surface};
use crate::sys::{self, Io, Map, Owned};
use crate::wire::{Event, HEAD};

/// Most objects and most bytes that wait for a program.
const OBJECTS: usize = 16 * 1024;
const WAITING: usize = 1024 * 1024;
/// Most descriptors that no request has used yet.
const FDS: usize = 64;

pub const DISPLAY: u32 = 1;

pub enum Object {
    Display,
    Registry,
    Compositor,
    Region,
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
    Positioner,
    /// These belong to the surface with this number.
    XdgSurface(u32),
    Toplevel(u32),
    Popup(u32),
    Decorations,
    Decoration(u32),
}

pub struct Client {
    pub fd: Owned,
    objects: Vec<Option<Object>>,
    pub input: Vec<u8>,
    pub fds: VecDeque<Owned>,
    output: Vec<u8>,
    /// Where descriptors belong in `output`.
    passed: VecDeque<(usize, c_int)>,
    pub over: bool,
}

/// Why a request was refused: the object, the number of the error and its name.
pub type Refusal = (u32, u32, &'static str);

/// Numbers of errors of `wl_display`.
pub const INVALID_OBJECT: u32 = 0;
pub const INVALID_METHOD: u32 = 1;
pub const NO_MEMORY: u32 = 2;

impl Client {
    pub fn new(fd: Owned) -> Self {
        Self {
            fd,
            objects: [None, Some(Object::Display)].into(),
            input: Vec::new(),
            fds: VecDeque::new(),
            output: Vec::new(),
            passed: VecDeque::new(),
            over: false,
        }
    }

    pub fn get(&self, id: u32) -> Option<&Object> {
        self.objects.get(id as usize)?.as_ref()
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Object> {
        self.objects.get_mut(id as usize)?.as_mut()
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

    /// The program may use the number again.
    pub fn remove(&mut self, id: u32) {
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
        self.passed.push_back((self.output.len(), fd));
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
            let pass = pass.map(|(_, fd)| *fd);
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
