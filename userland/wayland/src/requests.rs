//! What programs ask for.

use alloc::boxed::Box;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

use libdelta::delta_abi::{
    DESKTOP_HOLD_BOTTOM, DESKTOP_HOLD_LEFT, DESKTOP_HOLD_RIGHT, POINTER_LOOK_HIDDEN,
};
use libdelta::println;

use crate::client::{Client, DISPLAY, INVALID_METHOD, INVALID_OBJECT, NO_MEMORY, Object, Refusal};
use crate::clipboard::{Kind, Then};
use crate::cursor::{self, Cursor};
use crate::layers::{RECTANGLES, Region};
use crate::popup::{Rule, sane};
use crate::screen::{self, Window};
use crate::surface::{Area, Buffer, Link, Role, Surface};
use crate::sys::Map;
use crate::wire::{HEAD, Reader};
use crate::{Place, Server};

/// What programs can bind: name and version. The number is the place in this list and one.
const GLOBALS: [(&str, u32); 13] = [
    ("wl_compositor", 4),
    ("wl_shm", 1),
    ("wl_seat", 5),
    ("wl_output", 3),
    ("xdg_wm_base", 2),
    ("zxdg_decoration_manager_v1", 1),
    ("wl_data_device_manager", 3),
    ("zwp_primary_selection_device_manager_v1", 1),
    ("wp_cursor_shape_manager_v1", 1),
    ("wl_subcompositor", 1),
    // How GTK 3 asks who draws the title bar.
    ("org_kde_kwin_server_decoration_manager", 1),
    ("zwp_relative_pointer_manager_v1", 1),
    ("zwp_pointer_constraints_v1", 1),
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
pub const FRAMES: usize = 256;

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
    /// The pointer of the program is different.
    Cursor,
    Clipboard(Then),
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
            Next::Cursor => self.show_cursor(client),
            Next::Clipboard(then) => match then {
                Then::Nothing => {}
                Then::Select(kind, source) => self.set_selection(client, kind, source),
                Then::Send(kind, mime, to) => self.send_data(kind, &mime, to),
                Then::Tell(kind) => {
                    if self.focus.is_some_and(|focus| focus.client == client) {
                        self.offer(kind);
                    }
                }
                Then::StartDrag(source, origin, icon) => {
                    self.start_drag(client, source, origin, icon);
                }
                Then::DragAccept(mime) => self.drag_accept(client, mime),
                Then::DragActions(dnd, pref) => self.drag_actions(client, dnd, pref),
                Then::DragReceive(mime, fd) => self.drag_receive(client, &mime, fd),
                Then::DragFinish => self.drag_finish(client),
                Then::DragOfferDestroyed(offer) => self.drag_offer_destroyed(client, offer),
            },
        }
        Ok(())
    }

    /// A window is gone, and with it the keyboard and the pointer. The program knows that.
    pub fn forget(&mut self, place: Place) {
        if let Some(x) = self.x11.as_mut().filter(|x| x.client == place.client) {
            x.unlink(place.surface);
        }
        if self.active == Some(place) {
            self.active = None;
        }
        if self.focus == Some(place) {
            self.focus = None;
            // After a menu the window gets the keys again.
            if let Some(window) = self.active {
                self.activate(window);
            }
        }
        if self.pointer == Some(place) {
            (self.pointer, self.buttons) = (None, 0);
        }
    }

    /// Tells a program the size and the state of its window. Without a size it keeps its own.
    pub fn configure(&mut self, place: Place, size: Option<(i32, i32)>) {
        let serial = self.next_serial();
        let active = self.active == Some(place);
        let size = match self.surface(place) {
            Some(surface) => size.map(|size| surface.fitting(size)),
            None => return,
        };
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

    /// [`Self::commit`] of a surface that lies in no other one.
    pub fn commit_window(&mut self, place: Place) -> Done {
        let from_x11 = self.is_x11(place.client);
        let opened = self.next_serial();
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
        if let Some(scale) = pending.scale {
            surface.scale = scale;
        }
        if let Some(opaque) = pending.opaque_region {
            surface.opaque_region = opaque;
        }
        let scale = surface.buffer_scale();
        let damage = Surface::logical_damage(scale, pending.damage, pending.damage_buffer);
        let xdg = surface.xdg.unwrap_or(0);
        match surface.role {
            Role::Window(_) => {}
            Role::Popup(popup) => {
                if !surface.configured {
                    if matches!(pending.buffer, Some(Some(_))) {
                        return Err((xdg, 3, "a picture before the first configure"));
                    }
                    surface.shown = true;
                    self.place_popup(place);
                    return Ok(());
                }
                match pending.buffer {
                    None => surface.shown = true,
                    Some(None) => {
                        surface.close_window();
                        (surface.configured, surface.shown) = (false, true);
                        self.forget(place);
                    }
                    Some(Some((id, buffer))) => {
                        let new = surface.window.is_none();
                        if new {
                            surface.opened = opened;
                        }
                        self.show(place, &buffer, damage);
                        self.release(place, Some(id));
                        let shown = self.surface(place).is_some_and(|s| s.window.is_some());
                        if new && !shown {
                            if let Some(client) = &mut self.clients[place.client] {
                                client.event(popup, 1);
                            }
                        } else if new && let Some(window) = self.active {
                            self.activate(window);
                        }
                    }
                }
                return Ok(());
            }
            Role::Cursor(x, y) => {
                surface.shown = true;
                surface.role = Role::Cursor(x - pending.offset.0, y - pending.offset.1);
                if let Some(new) = pending.buffer {
                    surface.image = match &new {
                        Some((_, buffer)) => crate::cursor::copy(buffer, scale),
                        None => Vec::new(),
                    };
                    self.release(place, new.map(|b| b.0));
                    self.show_cursor(place.client);
                }
                return Ok(());
            }
            Role::X11(_) | Role::Menu(_) => {
                match pending.buffer {
                    None => surface.shown = true,
                    Some(None) => {
                        surface.close_window();
                        surface.shown = true;
                    }
                    Some(Some((id, buffer))) => {
                        self.show(place, &buffer, damage);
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
            Role::None | Role::Layer | Role::DragIcon => {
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
                self.show(place, &buffer, damage);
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

    /// Where a menu belongs, or `Some(None)` for a window. `None` if the window of a menu is gone.
    pub fn parent(&mut self, place: Place) -> Option<screen::Parent> {
        let link = self.surface(place)?.link;
        let Some(link) = link else {
            return Some(None);
        };
        let window = Place {
            surface: link.parent,
            ..place
        };
        let window = self.surface(window)?.window.as_ref()?;
        Some(Some((window.number, link.x, link.y)))
    }

    pub fn show(&mut self, place: Place, buffer: &Buffer, damage: Option<Area>) {
        let number = self.free_number();
        let Some(parent) = self.parent(place) else {
            if let Some(surface) = self.surface(place) {
                surface.shown = true;
            }
            return;
        };
        let Some(surface) = self.surface(place) else {
            return;
        };
        let scale = surface.buffer_scale();
        let all = buffer.logical_area(scale);
        let frame = surface.frame_of(all);
        let alpha = surface.is_transparent(buffer, frame, parent.is_some());
        let (size, style) = ((frame.w, frame.h), surface.style(alpha));
        let old = surface.window.as_ref();
        let same = old.is_some_and(|w| w.wanted == size && w.style == style && w.parent == parent);
        let mut smaller = None;
        if !same {
            let old_number = surface.window.as_ref().map(|w| w.number);
            let number = old_number.or(number);
            let Some(number) = number else {
                return;
            };
            match Window::open(number, &surface.title, size, style, parent) {
                Ok(window) => {
                    let granted = (window.width, window.height);
                    smaller = (granted != size).then_some(granted);
                    if old_number.is_none() {
                        window.set_icon(&surface.program, surface.icon.as_ref());
                    }
                    surface.window = Some(window);
                }
                Err(code) => {
                    println!("[wayland] No window: error {code}");
                    surface.shown = true;
                    return;
                }
            }
        }
        let damage = if same { damage } else { Some(all) };
        surface.shown = false;
        surface.paint(buffer, damage.unwrap_or(Area::new(0, 0, 0, 0)));
        if smaller.is_some() && parent.is_none() {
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
                let linux = self.linux;
                let object = match code {
                    0 => {
                        let mut surface = Box::<Surface>::default();
                        surface.linux = linux;
                        Object::Surface(surface)
                    }
                    1 => Object::Region(Region::new()),
                    _ => return unknown,
                };
                self.add(new, object)?;
            }
            Object::Region(region) => match code {
                0 => self.remove(id),
                1 | 2 => {
                    let new = (code == 1, area(args)?);
                    if region.len() < RECTANGLES {
                        region.push(new);
                    }
                }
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
                    let format = uint(args)?;
                    if format > 1 {
                        return Err((id, 0, "unknown format"));
                    }
                    let buffer = Buffer::new(map, shape, format == 1);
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
                    self.end_layer(id);
                    self.end_layers_in(id);
                    let Some(surface) = self.surface(id) else {
                        return unknown;
                    };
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
                    let offset = (sane(int(args)?), sane(int(args)?));
                    let attached = match self.get(buffer) {
                        _ if buffer == 0 => None,
                        Some(Object::Buffer(picture)) => Some((buffer, picture.clone())),
                        _ => return Err((DISPLAY, INVALID_OBJECT, "no buffer")),
                    };
                    if let Some(surface) = self.surface(id) {
                        surface.pending.buffer = Some(attached);
                        surface.pending.offset = offset;
                    }
                }
                2 => {
                    let new = area(args)?;
                    let old = &mut surface.pending.damage;
                    *old = Some(old.map_or(new, |old| old.with(new)));
                }
                9 => {
                    let new = area(args)?;
                    let old = &mut surface.pending.damage_buffer;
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
                4 => {
                    let region = uint(args)?;
                    let opaque = match self.get(region) {
                        Some(Object::Region(region)) => Some(Rc::new(region.clone())),
                        _ => None,
                    };
                    if let Some(surface) = self.surface(id) {
                        surface.pending.opaque_region = Some(opaque);
                    }
                }
                5 => {
                    let region = uint(args)?;
                    let reach = match self.get(region) {
                        Some(Object::Region(region)) => Some(Rc::new(region.clone())),
                        _ => None,
                    };
                    if let Some(surface) = self.surface(id) {
                        surface.pending.reach = Some(reach);
                    }
                }
                6 => return Ok(Next::Commit(id)),
                7 => {}
                8 => {
                    let scale = int(args)?;
                    if scale <= 0 {
                        return Err((id, 0, "invalid buffer scale"));
                    }
                    surface.pending.scale = Some(scale);
                }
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
                0 => {
                    let (_, number) = (uint(args)?, uint(args)?);
                    let (x, y) = (sane(int(args)?), sane(int(args)?));
                    self.cursor = Some(Cursor::Look(POINTER_LOOK_HIDDEN));
                    if let Some(surface) = self.surface(number) {
                        if !matches!(surface.role, Role::None | Role::Cursor(..)) {
                            return Err((id, 0, "the surface has a role"));
                        }
                        surface.role = Role::Cursor(x, y);
                        if let Some((buffer, picture)) = surface.held.take() {
                            // Of Xwayland, which was drawn first.
                            let scale = surface.buffer_scale();
                            surface.image = crate::cursor::copy(&picture, scale);
                            self.event(buffer, 0);
                        }
                        self.cursor = Some(Cursor::Surface(number));
                    }
                    return Ok(Next::Cursor);
                }
                1 => self.remove(id),
                _ => return unknown,
            },
            Object::Keyboard | Object::Touch | Object::Output if code == 0 => self.remove(id),
            Object::WindowManager => match code {
                0 => self.remove(id),
                1 => self.add(uint(args)?, Object::Positioner(Rule::default()))?,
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
            Object::Positioner(_) => match code {
                0 => self.remove(id),
                1..=9 => self.position(id, code, args).ok_or(missing)?,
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
                        return Ok(Next::Unmap(surface));
                    }
                    1 => {
                        if let Some(surface) = self.surface(surface) {
                            surface.grabs = true;
                        }
                    }
                    _ => return unknown,
                }
            }
            Object::DataManager(_)
            | Object::DataDevice(_)
            | Object::Source(..)
            | Object::Offer(_) => return Ok(Next::Clipboard(self.clipboard(id, code, args)?)),
            Object::Subcompositor => match code {
                0 => self.remove(id),
                1 => self.add_layer(id, args)?,
                _ => return unknown,
            },
            Object::Layer(surface) => {
                let surface = *surface;
                self.change_layer(id, surface, code, args)?;
            }
            Object::Shapes => match code {
                0 => self.remove(id),
                // Also for the pen of a tablet, which there is none.
                1 | 2 => self.add(uint(args)?, Object::ShapeDevice)?,
                _ => return unknown,
            },
            Object::ShapeDevice => match code {
                0 => self.remove(id),
                1 => {
                    let (_, shape) = (uint(args)?, uint(args)?);
                    self.cursor = Some(Cursor::Look(cursor::shape(shape)));
                    return Ok(Next::Cursor);
                }
                _ => return unknown,
            },
            Object::RelativePointerManager => match code {
                0 => self.remove(id),
                1 => {
                    let (new, _pointer) = (uint(args)?, uint(args)?);
                    self.add(new, Object::RelativePointer)?;
                }
                _ => return unknown,
            },
            Object::RelativePointer if code == 0 => self.remove(id),
            Object::PointerConstraints => match code {
                0 => self.remove(id),
                1 | 2 => {
                    let (new, surface, _pointer, _region, _lifetime) = (
                        uint(args)?,
                        uint(args)?,
                        uint(args)?,
                        uint(args)?,
                        uint(args)?,
                    );
                    let obj = if code == 1 {
                        Object::LockedPointer(surface)
                    } else {
                        Object::ConfinedPointer(surface)
                    };
                    self.add(new, obj)?;
                    // Acknowledge lock/confinement immediately on the active surface.
                    self.event(new, 0);
                }
                _ => return unknown,
            },
            Object::LockedPointer(_) | Object::ConfinedPointer(_) => match code {
                0 => self.remove(id),
                // `set_cursor_position_hint` / `set_region`
                1 | 2 => {}
                _ => return unknown,
            },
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
            Object::OldDecorations if code == 0 => {
                let new = uint(args)?;
                self.add(new, Object::OldDecoration)?;
                self.event(new, 0).uint(SERVER_SIDE);
            }
            Object::OldDecoration => match code {
                0 => self.remove(id),
                1 => drop(self.event(id, 0).uint(SERVER_SIDE)),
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
            "wl_data_device_manager" => self.add(new, Object::DataManager(Kind::Clipboard))?,
            "zwp_primary_selection_device_manager_v1" => {
                self.add(new, Object::DataManager(Kind::Selected))?;
            }
            "org_kde_kwin_server_decoration_manager" => {
                self.add(new, Object::OldDecorations)?;
                self.event(new, 0).uint(SERVER_SIDE);
            }
            "wl_subcompositor" => self.add(new, Object::Subcompositor)?,
            "wp_cursor_shape_manager_v1" => self.add(new, Object::Shapes)?,
            "zwp_relative_pointer_manager_v1" => self.add(new, Object::RelativePointerManager)?,
            "zwp_pointer_constraints_v1" => self.add(new, Object::PointerConstraints)?,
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
            (surface.link, surface.grabs) = (None, false);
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
                if code == 2 {
                    let (parent, rule) = (uint()?, uint()?);
                    let Some(Object::Positioner(rule)) = self.get(rule) else {
                        return Err((id, INVALID_OBJECT, "no positioner"));
                    };
                    let rule = *rule;
                    let parent = match self.get(parent) {
                        Some(Object::XdgSurface(parent)) if *parent != number => *parent,
                        _ => return Err((id, INVALID_OBJECT, "no parent")),
                    };
                    if let Some(surface) = self.surface(number) {
                        surface.rule = rule;
                        surface.link = Some(Link { parent, x: 0, y: 0 });
                    }
                }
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
            3 => {
                surface.program = String::from(args.text().ok_or(WRONG_ARGUMENTS)?);
                if let Some(window) = &surface.window {
                    window.set_icon(&surface.program, surface.icon.as_ref());
                }
            }
            5 => {
                if let Some(window) = &surface.window {
                    window.follow_pointer(0);
                }
            }
            6 => {
                let (_seat, _serial, edges) = (int(args)?, int(args)?, int(args)?);
                // The upper edge stays where it is, as on the desktop.
                let pairs = [
                    (2, DESKTOP_HOLD_BOTTOM),
                    (4, DESKTOP_HOLD_LEFT),
                    (8, DESKTOP_HOLD_RIGHT),
                ];
                let held = pairs.iter().filter(|(bit, _)| edges & bit != 0);
                let held = held.fold(0, |all, (_, edge)| all | edge);
                if let Some(window) = surface.window.as_ref().filter(|_| held != 0) {
                    window.follow_pointer(held);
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
            // The parent, its menu.
            1 | 4 => {}
            // Minimizing (`xdg_toplevel.set_minimized`).
            13 => {
                if let Some(window) = &surface.window {
                    window.minimize();
                }
            }
            _ => return Err((id, INVALID_METHOD, "unknown request")),
        }
        Ok(Next::Nothing)
    }
}
