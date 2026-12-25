//! What programs ask for.

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

use libdelta::println;

use crate::client::{Client, DISPLAY, INVALID_METHOD, INVALID_OBJECT, NO_MEMORY, Object, Refusal};
use crate::screen::{self, Window};
use crate::surface::{Area, Buffer, Role, Surface};
use crate::sys::Map;
use crate::wire::{HEAD, Reader};
use crate::{Place, Server};

/// What programs can bind: name and version. The number is the place in this list and one.
const GLOBALS: [(&str, u32); 6] = [
    ("wl_compositor", 4),
    ("wl_shm", 1),
    ("wl_seat", 5),
    ("wl_output", 3),
    ("xdg_wm_base", 2),
    ("zxdg_decoration_manager_v1", 1),
];

/// `wl_seat` has a pointer and a keyboard.
const CAPABILITIES: u32 = 1 | 2;
/// States of `xdg_toplevel`.
const MAXIMIZED: u32 = 1;
const FULLSCREEN: u32 = 2;
const ACTIVATED: u32 = 4;
/// `zxdg_toplevel_decoration_v1`: the desktop draws the title bar.
const SERVER_SIDE: u32 = 2;
/// Most callbacks of one surface that wait.
const FRAMES: usize = 256;

type Done = Result<(), Refusal>;

const WRONG_ARGUMENTS: Refusal = (DISPLAY, INVALID_METHOD, "wrong arguments");

/// What is left to do after a request that concerns more than its client.
enum Next {
    Nothing,
    Commit(u32),
    Configure(u32, Option<(i32, i32)>),
    NewKeyboard(u32, u32),
    NewPointer,
    /// The surface has no window any more.
    Unmap(u32),
}

impl Server {
    pub fn surface(&mut self, place: Place) -> Option<&mut Surface> {
        self.clients[place.client].as_mut()?.surface(place.surface)
    }

    /// Does everything that a client has asked for so far.
    pub fn serve(&mut self, index: usize) {
        loop {
            let Some(client) = &mut self.clients[index] else {
                return;
            };
            if client.over {
                return;
            }
            let Some(len) = client.next_request() else {
                return;
            };
            let request: Vec<u8> = client.input.drain(..len).collect();
            let mut head = Reader::new(&request[..HEAD]);
            let id = head.uint().unwrap_or(0);
            let code = (head.uint().unwrap_or(0) & 0xFFFF) as u16;
            let result = client.request(id, code, &mut Reader::new(&request[HEAD..]));
            let result = result.and_then(|next| self.go_on(index, next));
            if let Err(refusal) = result
                && let Some(client) = &mut self.clients[index]
            {
                client.refuse(refusal);
            }
        }
    }

    fn go_on(&mut self, client: usize, next: Next) -> Done {
        let place = |surface| Place { client, surface };
        match next {
            Next::Nothing => {}
            Next::Commit(surface) => self.commit(place(surface))?,
            Next::Configure(surface, size) => self.configure(place(surface), size),
            Next::NewKeyboard(id, version) => self.new_keyboard(client, id, version),
            Next::NewPointer => {
                if self.pointer.is_some_and(|p| p.client == client) {
                    self.enter_pointers();
                }
            }
            Next::Unmap(surface) => self.forget(place(surface)),
        }
        Ok(())
    }

    /// A window is gone, and with it the keyboard and the pointer. The program knows that.
    fn forget(&mut self, place: Place) {
        if let Some(x) = self.x11.as_mut().filter(|x| x.client == place.client) {
            x.unlink(place.surface);
        }
        if self.focus == Some(place) {
            self.focus = None;
        }
        if self.pointer == Some(place) {
            (self.pointer, self.buttons) = (None, 0);
        }
    }

    /// Tells a program the size and the state of its window. Without a size it keeps its own.
    pub fn configure(&mut self, place: Place, size: Option<(i32, i32)>) {
        let serial = self.next_serial();
        let active = self.focus == Some(place);
        if let Some(window) = self.x_window(place) {
            if let (Some(size), Some(x)) = (size, &mut self.x11) {
                x.resize(window, size);
            }
            return;
        }
        let Some(client) = &mut self.clients[place.client] else {
            return;
        };
        let Some(surface) = client.surface(place.surface) else {
            return;
        };
        let (Role::Window(toplevel), Some(xdg)) = (surface.role, surface.xdg) else {
            return;
        };
        let now = surface.window.as_ref().map(|w| (w.width, w.height));
        let (width, height) = size.or(now).unwrap_or((0, 0));
        let mut states = Vec::new();
        for (on, state) in [
            (surface.maximized, MAXIMIZED),
            (surface.fullscreen, FULLSCREEN),
            (active, ACTIVATED),
        ] {
            if on {
                states.push(state);
            }
        }
        surface.configured = true;
        client
            .event(toplevel, 0)
            .int(width)
            .int(height)
            .words(&states);
        client.event(xdg, 0).uint(serial);
    }

    /// Everything that was asked for a surface counts from now on.
    fn commit(&mut self, place: Place) -> Done {
        let from_x11 = self.is_x11(place.client);
        let Some(surface) = self.surface(place) else {
            return Ok(());
        };
        let mut pending = core::mem::take(&mut surface.pending);
        surface.frames.append(&mut pending.frames);
        if surface.frames.len() > FRAMES {
            return Err((place.surface, NO_MEMORY, "too many callbacks"));
        }
        if pending.geometry.is_some() {
            surface.geometry = pending.geometry;
        }
        let xdg = surface.xdg.unwrap_or(0);
        match surface.role {
            Role::Window(_) => {}
            Role::Popup(popup) => {
                // Not shown yet, which the program hears.
                surface.shown = true;
                if !core::mem::replace(&mut surface.configured, true)
                    && let Some(client) = &mut self.clients[place.client]
                {
                    client.event(popup, 1);
                }
                self.release(place, pending.buffer.flatten().map(|b| b.0));
                return Ok(());
            }
            Role::X11(_) => {
                match pending.buffer {
                    None => surface.shown = true,
                    Some(None) => {
                        surface.close_window();
                        surface.shown = true;
                    }
                    Some(Some((id, buffer))) => {
                        self.show(place, &buffer, pending.damage);
                        self.release(place, Some(id));
                    }
                }
                return Ok(());
            }
            Role::None if from_x11 => {
                // The window manager hears soon whether this is a window.
                surface.shown = true;
                if let Some(new) = pending.buffer {
                    let old = core::mem::replace(&mut surface.held, new);
                    self.release(place, old.map(|b| b.0));
                }
                return Ok(());
            }
            Role::None | Role::Hidden => {
                surface.shown = true;
                self.release(place, pending.buffer.flatten().map(|b| b.0));
                return Ok(());
            }
        }
        if !surface.configured {
            if matches!(pending.buffer, Some(Some(_))) {
                return Err((xdg, 3, "a picture before the first configure"));
            }
            surface.shown = true;
            self.configure(place, None);
            return Ok(());
        }
        match pending.buffer {
            // Nothing new to see.
            None => surface.shown = true,
            Some(None) => {
                surface.close_window();
                (surface.configured, surface.acknowledged, surface.shown) = (false, false, true);
                self.forget(place);
            }
            Some(Some((id, buffer))) => {
                if !surface.acknowledged {
                    return Err((xdg, 3, "a picture before ack_configure"));
                }
                self.show(place, &buffer, pending.damage);
                self.release(place, Some(id));
            }
        }
        Ok(())
    }

    /// The program may draw in its buffer again: the picture was copied.
    pub fn release(&mut self, place: Place, buffer: Option<u32>) {
        if let Some(id) = buffer
            && let Some(client) = &mut self.clients[place.client]
            && matches!(client.get(id), Some(Object::Buffer(_)))
        {
            client.event(id, 0);
        }
    }

    pub fn show(&mut self, place: Place, buffer: &Buffer, damage: Option<Area>) {
        let number = self.free_number();
        let Some(surface) = self.surface(place) else {
            return;
        };
        let frame = surface.frame_of(buffer);
        let (size, style) = ((frame.w, frame.h), surface.style());
        let old = surface.window.as_ref();
        let same = old.is_some_and(|w| w.wanted == size && w.style == style);
        let mut smaller = None;
        if !same {
            let number = surface.window.as_ref().map(|w| w.number).or(number);
            let Some(number) = number else {
                return;
            };
            match Window::open(number, &surface.title, size, style) {
                Ok(window) => {
                    let granted = (window.width, window.height);
                    smaller = (granted != size).then_some(granted);
                    surface.window = Some(window);
                }
                Err(code) => {
                    println!("[wayland] No window: error {code}");
                    surface.shown = true;
                    return;
                }
            }
        }
        let all = Area::new(0, 0, buffer.width, buffer.height);
        let damage = if same { damage } else { Some(all) };
        surface.shown = false;
        surface.paint(buffer, damage.unwrap_or(Area::new(0, 0, 0, 0)));
        if smaller.is_some() {
            // The screen has no room for more.
            self.configure(place, smaller);
        }
    }
}

impl Client {
    fn request(&mut self, id: u32, code: u16, args: &mut Reader) -> Result<Next, Refusal> {
        let unknown = Err((id, INVALID_METHOD, "unknown request"));
        let missing = (DISPLAY, INVALID_METHOD, "wrong arguments");
        let uint = |args: &mut Reader| args.uint().ok_or(missing);
        let int = |args: &mut Reader| args.int().ok_or(missing);
        let area = |args: &mut Reader| {
            let mut next = || args.int().ok_or(missing);
            Ok(Area::new(next()?, next()?, next()?, next()?))
        };
        let Some(object) = self.get_mut(id) else {
            return Err((DISPLAY, INVALID_OBJECT, "unknown object"));
        };
        match object {
            Object::Display => match code {
                0 => {
                    let callback = uint(args)?;
                    // Answered and gone at once.
                    self.add(callback, Object::Callback)?;
                    self.event(callback, 0).uint(0);
                    self.remove(callback);
                }
                1 => {
                    let registry = uint(args)?;
                    self.add(registry, Object::Registry)?;
                    for (number, (name, version)) in (1..).zip(GLOBALS) {
                        self.event(registry, 0)
                            .uint(number)
                            .text(name)
                            .uint(version);
                    }
                }
                _ => return unknown,
            },
            Object::Registry if code == 0 => {
                let number = uint(args)?;
                let _name = args.text().ok_or(WRONG_ARGUMENTS)?;
                let (version, new) = (uint(args)?, uint(args)?);
                self.bind(id, number, version, new)?;
            }
            Object::Compositor => {
                let new = uint(args)?;
                let object = match code {
                    0 => Object::Surface(Box::default()),
                    1 => Object::Region,
                    _ => return unknown,
                };
                self.add(new, object)?;
            }
            Object::Region => match code {
                0 => self.remove(id),
                // Windows are rectangles here.
                1 | 2 => {}
                _ => return unknown,
            },
            Object::Shm if code == 0 => {
                let (new, size) = (uint(args)?, int(args)?);
                let fd = self.fds.pop_front();
                let fd = fd.ok_or((id, 2, "no descriptor"))?;
                let map = Map::new(&fd, size.max(0) as usize);
                let map = map.ok_or((id, 2, "memory that cannot be mapped"))?;
                self.add(new, Object::Pool(fd, Rc::new(map)))?;
            }
            Object::Pool(fd, map) => match code {
                0 => {
                    let new = uint(args)?;
                    let shape = [int(args)?, int(args)?, int(args)?, int(args)?];
                    // `argb8888` or `xrgb8888`: windows cannot be seen through.
                    if uint(args)? > 1 {
                        return Err((id, 0, "unknown format"));
                    }
                    let buffer = Buffer::new(map, shape);
                    let buffer = buffer.ok_or((id, 1, "a buffer outside the memory"))?;
                    self.add(new, Object::Buffer(Rc::new(buffer)))?;
                }
                1 => self.remove(id),
                2 => {
                    let size = int(args)?.max(0) as usize;
                    if size < map.len() {
                        return Err((id, 2, "memory cannot get smaller"));
                    }
                    let new = Map::new(fd, size);
                    *map = Rc::new(new.ok_or((id, 2, "memory that cannot be mapped"))?);
                }
                _ => return unknown,
            },
            Object::Buffer(_) if code == 0 => {
                for (_, surface) in self.surfaces() {
                    if surface.held.as_ref().is_some_and(|held| held.0 == id) {
                        surface.held = None;
                    }
                }
                self.remove(id);
            }
            Object::Surface(surface) => match code {
                0 => {
                    // Its callbacks have nothing to wait for.
                    let mut frames = core::mem::take(&mut surface.frames);
                    frames.append(&mut surface.pending.frames);
                    self.remove(id);
                    frames
                        .into_iter()
                        .for_each(|callback| self.remove(callback));
                    return Ok(Next::Unmap(id));
                }
                1 => {
                    let buffer = uint(args)?;
                    let attached = match self.get(buffer) {
                        _ if buffer == 0 => None,
                        Some(Object::Buffer(picture)) => Some((buffer, picture.clone())),
                        _ => return Err((DISPLAY, INVALID_OBJECT, "no buffer")),
                    };
                    if let Some(surface) = self.surface(id) {
                        surface.pending.buffer = Some(attached);
                    }
                }
                // The scale is always 1, so both kinds of damage are the same.
                2 | 9 => {
                    let new = area(args)?;
                    let old = &mut surface.pending.damage;
                    *old = Some(old.map_or(new, |old| old.with(new)));
                }
                3 => {
                    let callback = uint(args)?;
                    if surface.pending.frames.len() >= FRAMES {
                        return Err((id, NO_MEMORY, "too many callbacks"));
                    }
                    surface.pending.frames.push(callback);
                    self.add(callback, Object::Callback)?;
                }
                4 | 5 => {}
                6 => return Ok(Next::Commit(id)),
                7 | 8 => {}
                _ => return unknown,
            },
            Object::Seat(version) => {
                let version = *version;
                match code {
                    0 => {
                        self.add(uint(args)?, Object::Pointer(version))?;
                        return Ok(Next::NewPointer);
                    }
                    1 => {
                        let new = uint(args)?;
                        self.add(new, Object::Keyboard)?;
                        return Ok(Next::NewKeyboard(new, version));
                    }
                    2 => self.add(uint(args)?, Object::Touch)?,
                    3 => self.remove(id),
                    _ => return unknown,
                }
            }
            Object::Pointer(_) => match code {
                // The desktop draws its own pointer.
                0 => {}
                1 => self.remove(id),
                _ => return unknown,
            },
            Object::Keyboard | Object::Touch | Object::Output if code == 0 => self.remove(id),
            Object::WindowManager => match code {
                0 => self.remove(id),
                1 => self.add(uint(args)?, Object::Positioner)?,
                2 => {
                    let (new, surface) = (uint(args)?, uint(args)?);
                    let Some(found) = self.surface(surface) else {
                        return Err((DISPLAY, INVALID_OBJECT, "no surface"));
                    };
                    if found.xdg.is_some() || found.role != Role::None {
                        return Err((id, 0, "the surface has a role"));
                    }
                    found.xdg = Some(new);
                    self.add(new, Object::XdgSurface(surface))?;
                }
                3 => {}
                _ => return unknown,
            },
            Object::Positioner => match code {
                0 => self.remove(id),
                1..=9 => {}
                _ => return unknown,
            },
            Object::XdgSurface(surface) => {
                let surface = *surface;
                return self.xdg_surface(id, surface, code, args);
            }
            Object::Toplevel(surface) => {
                let surface = *surface;
                return self.toplevel(id, surface, code, args);
            }
            Object::Popup(surface) => {
                let surface = *surface;
                match code {
                    0 => {
                        self.end_role(surface);
                        self.remove(id);
                    }
                    1 | 2 => {}
                    _ => return unknown,
                }
            }
            Object::Decorations => match code {
                0 => self.remove(id),
                1 => {
                    let (new, toplevel) = (uint(args)?, uint(args)?);
                    let Some(Object::Toplevel(surface)) = self.get(toplevel) else {
                        return Err((DISPLAY, INVALID_OBJECT, "no toplevel"));
                    };
                    let surface = *surface;
                    self.add(new, Object::Decoration(surface))?;
                    self.event(new, 0).uint(SERVER_SIDE);
                }
                _ => return unknown,
            },
            Object::Decoration(surface) => {
                let surface = *surface;
                match code {
                    0 => self.remove(id),
                    1 | 2 => {
                        self.event(id, 0).uint(SERVER_SIDE);
                        let ready = self.surface(surface).is_some_and(|s| s.configured);
                        if ready {
                            return Ok(Next::Configure(surface, None));
                        }
                    }
                    _ => return unknown,
                }
            }
            _ => return unknown,
        }
        Ok(Next::Nothing)
    }

    fn bind(&mut self, registry: u32, number: u32, version: u32, new: u32) -> Done {
        let place = (number as usize).checked_sub(1);
        let known = place.and_then(|place| GLOBALS.get(place));
        let known = known.filter(|known| (1..=known.1).contains(&version));
        let (name, _) = known.ok_or((registry, INVALID_OBJECT, "unknown global"))?;
        match *name {
            "wl_compositor" => self.add(new, Object::Compositor)?,
            "wl_shm" => {
                self.add(new, Object::Shm)?;
                self.event(new, 0).uint(0);
                self.event(new, 0).uint(1);
            }
            "wl_seat" => {
                self.add(new, Object::Seat(version))?;
                self.event(new, 0).uint(CAPABILITIES);
                if version >= 2 {
                    self.event(new, 1).text("seat0");
                }
            }
            "wl_output" => {
                self.add(new, Object::Output)?;
                self.describe_screen(new, version);
            }
            "xdg_wm_base" => self.add(new, Object::WindowManager)?,
            _ => self.add(new, Object::Decorations)?,
        }
        Ok(())
    }

    fn describe_screen(&mut self, output: u32, version: u32) {
        const UNKNOWN: i32 = 0;
        /// This mode is used, and the best one.
        const CURRENT: u32 = 1 | 2;
        let (width, height) = screen::room(true).unwrap_or((1024, 768));
        self.event(output, 0)
            .int(0)
            .int(0)
            // Millimetres at 96 dots an inch.
            .int(width * 254 / 960)
            .int(height * 254 / 960)
            .int(UNKNOWN)
            .text("Hollow Star")
            .text("Desktop")
            .int(0);
        let mode = self.event(output, 1).uint(CURRENT);
        mode.int(width).int(height).int(60_000);
        if version >= 2 {
            self.event(output, 3).int(1);
            self.event(output, 2);
        }
    }

    /// The surface is no window or menu any more.
    fn end_role(&mut self, surface: u32) {
        if let Some(surface) = self.surface(surface) {
            surface.close_window();
            surface.role = Role::None;
            (surface.configured, surface.acknowledged, surface.shown) = (false, false, true);
        }
    }

    fn xdg_surface(
        &mut self,
        id: u32,
        number: u32,
        code: u16,
        args: &mut Reader,
    ) -> Result<Next, Refusal> {
        let mut uint = || args.uint().ok_or(WRONG_ARGUMENTS);
        let Some(surface) = self.surface(number) else {
            // The program has destroyed them in the wrong order.
            return match code {
                0 => {
                    self.remove(id);
                    Ok(Next::Nothing)
                }
                _ => Err((id, INVALID_OBJECT, "the surface is gone")),
            };
        };
        match code {
            0 => {
                surface.xdg = None;
                self.end_role(number);
                self.remove(id);
                return Ok(Next::Unmap(number));
            }
            1 | 2 => {
                let new = uint()?;
                if surface.role != Role::None {
                    return Err((id, 2, "the surface has a role"));
                }
                let (role, object) = match code {
                    1 => (Role::Window(new), Object::Toplevel(number)),
                    _ => (Role::Popup(new), Object::Popup(number)),
                };
                surface.role = role;
                self.add(new, object)?;
            }
            3 => {
                let mut int = || uint().map(|value| value as i32);
                let area = Area::new(int()?, int()?, int()?, int()?);
                if area.is_empty() {
                    return Err((id, INVALID_METHOD, "an empty window"));
                }
                surface.pending.geometry = Some(area);
            }
            4 => surface.acknowledged = surface.configured,
            _ => return Err((id, INVALID_METHOD, "unknown request")),
        }
        Ok(Next::Nothing)
    }

    fn toplevel(
        &mut self,
        id: u32,
        number: u32,
        code: u16,
        args: &mut Reader,
    ) -> Result<Next, Refusal> {
        if code == 0 {
            self.end_role(number);
            self.remove(id);
            return Ok(Next::Unmap(number));
        }
        let Some(surface) = self.surface(number) else {
            return Err((id, INVALID_OBJECT, "the surface is gone"));
        };
        let int = |args: &mut Reader| args.int().ok_or(WRONG_ARGUMENTS);
        let size = surface.window.as_ref().map(|w| (w.width, w.height));
        match code {
            2 => {
                surface.title = String::from(args.text().ok_or(WRONG_ARGUMENTS)?);
                if let Some(window) = &surface.window {
                    window.set_title(&surface.title);
                }
            }
            5 => {
                if let Some(window) = &surface.window {
                    window.follow_pointer();
                }
            }
            7 => surface.most = (int(args)?, int(args)?),
            8 => surface.least = (int(args)?, int(args)?),
            // Fills the screen, or goes back.
            9..=12 => {
                let on = code == 9 || code == 11;
                let state = match code {
                    9 | 10 => &mut surface.maximized,
                    _ => &mut surface.fullscreen,
                };
                if *state == on {
                    return Ok(Next::Nothing);
                }
                *state = on;
                let new = match on {
                    true => {
                        if surface.before.is_none() {
                            surface.before = size;
                        }
                        screen::room(surface.fullscreen)
                    }
                    // Still maximized, or the size before both.
                    false if surface.maximized => screen::room(false),
                    false => surface.before.take().or(Some((0, 0))),
                };
                return Ok(Next::Configure(number, new));
            }
            // The parent, the name of the program, its menu, resizing from inside, minimizing.
            1 | 3 | 4 | 6 | 13 => {}
            _ => return Err((id, INVALID_METHOD, "unknown request")),
        }
        Ok(Next::Nothing)
    }
}
