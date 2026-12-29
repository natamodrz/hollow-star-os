//! Keyboard and pointer (`wl_keyboard`, `wl_pointer`), and what the desktop says about windows.

use libdelta::delta_abi::{KeyCode, pointer_btn};
use libdelta::uptime_ms;

use crate::client::Object;
use crate::clipboard::Kind;
use crate::screen::{self, Input};
use crate::{Place, Server, keys};

/// Numbers of Linux for the buttons.
const BUTTONS: [(u8, u32); 3] = [
    (pointer_btn::LEFT, 0x110),
    (pointer_btn::RIGHT, 0x111),
    (pointer_btn::MIDDLE, 0x112),
];
/// How far one step of the wheel moves, in pixels.
const STEP: i32 = 15;
/// Repeated keys: how many a second, and after how many milliseconds.
const REPEAT: (i32, i32) = (25, 400);

/// `xkb_v1`.
const KEYMAP_FORMAT: u32 = 1;
/// Version of `wl_pointer` with `frame`, `axis_source` and `axis_discrete`.
const WITH_FRAMES: u32 = 5;

fn time() -> u32 {
    uptime_ms() as u32
}

impl Server {
    pub fn input(&mut self, input: &Input) {
        if input.kind == KeyCode::SessionEnd {
            self.ended = true;
            return;
        }
        let Some(place) = self.find_window(input.window) else {
            return;
        };
        match input.kind {
            KeyCode::Presented => {
                if let Some(client) = &mut self.clients[place.client] {
                    client.set_shown(place.surface, true);
                }
            }
            KeyCode::Focus if input.ch != 0 => self.activate(place),
            KeyCode::Focus if self.active == Some(place) => {
                self.active = None;
                self.set_focus(None);
            }
            KeyCode::KeyDown => {
                self.activate(place);
                self.key(input.ch, true);
            }
            // The window has lost the keyboard.
            KeyCode::KeyUp if input.ch == 0 => self.keys.down.clear(),
            KeyCode::KeyUp => self.key(input.ch, false),
            KeyCode::PointerDrag => self.move_to(place, input.x, input.y),
            KeyCode::PointerClick | KeyCode::PointerRelease => {
                self.move_to(place, input.x, input.y);
                self.tell_place(place);
                self.press(input.ch, input.kind == KeyCode::PointerClick);
            }
            KeyCode::Scroll => {
                self.move_to(place, input.x, input.y);
                self.scroll(i32::from(input.ch as i8));
            }
            KeyCode::PointerLeave => {
                if let Some(pointer) = self.pointer
                    && self.window_of(pointer) == place
                {
                    self.leave_pointer();
                }
            }
            KeyCode::Resize => {
                if let Some(surface) = self.surface(place) {
                    // The user has chosen another size.
                    surface.maximized = false;
                }
                self.configure(place, Some((input.x, input.y)));
            }
            KeyCode::CloseWindow if self.root_of(place) != place => self.dismiss(place),
            KeyCode::CloseWindow => {
                if let (Some(window), Some(x)) = (self.x_window(place), &mut self.x11) {
                    x.close(window);
                } else if let Some(client) = &mut self.clients[place.client]
                    && let Some(surface) = client.surface(place.surface)
                    && let crate::surface::Role::Window(toplevel) = surface.role
                {
                    client.event(toplevel, 1);
                }
            }
            _ => {}
        }
    }

    // Keyboard.

    /// This window has the keyboard on the desktop. A menu of it may take the keys.
    pub fn activate(&mut self, window: Place) {
        self.active = Some(window);
        let new = self.keys_for(window);
        self.set_focus(Some(new));
    }

    fn set_focus(&mut self, new: Option<Place>) {
        let old = self.focus;
        if old == new {
            return;
        }
        self.focus = new;
        self.keys.down.clear();
        let was = old.and_then(|place| self.x_window(place));
        let is = new.and_then(|place| self.x_window(place));
        if was.or(is).is_some()
            && let Some(x) = &mut self.x11
        {
            x.focus(is);
        }
        if let Some(place) = old {
            let serial = self.next_serial();
            if let Some(client) = &mut self.clients[place.client] {
                for id in client.all(|o| matches!(o, Object::Keyboard)) {
                    client.event(id, 2).uint(serial).uint(place.surface);
                }
                let locked = client.all(|o| {
                    matches!(
                        o,
                        Object::LockedPointer(s) | Object::ConfinedPointer(s)
                            if *s == place.surface
                    )
                });
                for id in locked {
                    client.event(id, 1);
                }
            }
            self.configure(place, None);
        }
        if let Some(place) = new {
            self.enter_keyboard(place);
            self.configure(place, None);
            if old.is_none_or(|old| old.client != place.client) {
                // Before the program can paste.
                self.offer(Kind::Clipboard);
                self.offer(Kind::Selected);
            }
            if let Some(x) = self.x11.as_mut().filter(|_| is.is_some()) {
                x.offer_text();
            }
        }
    }

    fn enter_keyboard(&mut self, place: Place) {
        let serial = self.next_serial();
        if let Some(client) = &mut self.clients[place.client] {
            for id in client.all(|o| matches!(o, Object::Keyboard)) {
                client
                    .event(id, 1)
                    .uint(serial)
                    .uint(place.surface)
                    .words(&self.keys.down);
            }
        }
        self.send_modifiers(serial);
    }

    fn send_modifiers(&mut self, serial: u32) {
        let (held, locked) = self.keys.modifiers();
        if let Some(place) = self.focus
            && let Some(client) = &mut self.clients[place.client]
        {
            for id in client.all(|o| matches!(o, Object::Keyboard)) {
                client
                    .event(id, 4)
                    .uint(serial)
                    .uint(held)
                    .uint(0)
                    .uint(locked)
                    .uint(0);
            }
        }
    }

    fn key(&mut self, usage: u8, down: bool) {
        let before = self.keys.modifiers();
        let Some(key) = keys::linux(usage) else {
            return;
        };
        let Some(place) = self.focus.filter(|_| self.keys.change(key, down)) else {
            return;
        };
        let serial = self.next_serial();
        if let Some(client) = &mut self.clients[place.client] {
            for id in client.all(|o| matches!(o, Object::Keyboard)) {
                client
                    .event(id, 3)
                    .uint(serial)
                    .uint(time())
                    .uint(key)
                    .uint(down.into());
            }
        }
        if self.keys.modifiers() != before {
            self.send_modifiers(serial);
        }
    }

    /// The first events of a new `wl_keyboard`.
    pub fn new_keyboard(&mut self, client: usize, id: u32, version: u32) {
        let (fd, len) = (self.keymap.number(), self.keymap_len);
        if let Some(client) = &mut self.clients[client] {
            client.pass(fd);
            client.event(id, 0).uint(KEYMAP_FORMAT).uint(len);
            if version >= 4 {
                client.event(id, 5).int(REPEAT.0).int(REPEAT.1);
            }
        }
        if let Some(place) = self.focus.filter(|place| place.client == client) {
            self.enter_keyboard(place);
        }
    }

    // Pointer.

    /// Sends one event to every `wl_pointer` of the client under the pointer, and then `frame`.
    fn send_to_pointers(&mut self, mut send: impl FnMut(&mut crate::client::Client, u32, u32)) {
        let Some(place) = self.pointer else {
            return;
        };
        let Some(client) = &mut self.clients[place.client] else {
            return;
        };
        for id in client.all(|o| matches!(o, Object::Pointer(_))) {
            if let Some(Object::Pointer(version)) = client.get(id) {
                let version = *version;
                send(client, id, version);
                if version >= WITH_FRAMES {
                    client.event(id, 5);
                }
            }
        }
    }

    /// The pointer is at this place of the window.
    fn move_to(&mut self, place: Place, x: i32, y: i32) {
        // The window may begin somewhere inside the picture.
        let start = self.surface(place).and_then(|surface| surface.geometry);
        let (x, y) = start.map_or((x, y), |area| (x + area.x, y + area.y));
        let (under, (x, y)) = self.surface_under(place, (x, y));
        let old = core::mem::replace(&mut self.at, (x, y));
        if self.drag.as_ref().is_some_and(|d| !d.dropped) {
            self.pointer = Some(under);
            self.drag_motion(under, x, y);
            return;
        }
        if self.pointer != Some(under) {
            self.leave_pointer();
            self.pointer = Some(under);
            self.tell_place(place);
            if let (Some(window), Some(x)) = (self.x_any(place), &mut self.x11) {
                x.raise(window);
            }
            self.enter_pointers();
        } else if old != (x, y) {
            let dx = x - old.0;
            let dy = y - old.1;
            let now_ms = uptime_ms();
            let utime = now_ms.saturating_mul(1000);
            let (utime_hi, utime_lo) = ((utime >> 32) as u32, utime as u32);
            self.send_to_pointers(|client, id, _| {
                client.event(id, 2).uint(now_ms as u32).fixed(x).fixed(y);
            });
            if let Some(client) = &mut self.clients[under.client] {
                for id in client.all(|o| matches!(o, Object::RelativePointer)) {
                    client
                        .event(id, 0)
                        .uint(utime_hi)
                        .uint(utime_lo)
                        .fixed(dx)
                        .fixed(dy)
                        .fixed(dx)
                        .fixed(dy);
                }
            }
        }
    }

    /// Tells X where a window is on the screen.
    fn tell_place(&mut self, place: Place) {
        if let Some(window) = self.x_window(place)
            && let Some(number) = self
                .surface(place)
                .and_then(|s| Some(s.window.as_ref()?.number))
            && let Some(room) = screen::popup_room(number)
            && let Some(x) = &mut self.x11
        {
            x.place(window, (-room.x, -room.y));
        }
    }

    pub fn enter_pointers(&mut self) {
        let serial = self.next_serial();
        let (x, y) = self.at;
        if let Some(place) = self.pointer {
            self.send_to_pointers(|client, id, _| {
                let event = client.event(id, 0).uint(serial).uint(place.surface);
                event.fixed(x).fixed(y);
            });
        }
    }

    pub fn leave_pointer(&mut self) {
        if self.drag.as_ref().is_some_and(|d| !d.dropped) {
            self.drag_leave();
            self.pointer = None;
            return;
        }
        let serial = self.next_serial();
        if let Some(place) = self.pointer {
            self.send_to_pointers(|client, id, _| {
                client.event(id, 1).uint(serial).uint(place.surface);
            });
        }
        (self.pointer, self.buttons) = (None, 0);
    }

    pub fn press(&mut self, changed: u8, down: bool) {
        if !down && self.drag.as_ref().is_some_and(|d| !d.dropped) {
            self.buttons &= !changed;
            self.drag_drop();
            return;
        }
        for (bit, button) in BUTTONS {
            if changed & bit == 0 || (self.buttons & bit != 0) == down {
                continue;
            }
            self.buttons ^= bit;
            let serial = self.next_serial();
            self.send_to_pointers(|client, id, _| {
                let event = client.event(id, 3).uint(serial).uint(time());
                event.uint(button).uint(down.into());
            });
        }
    }

    /// `steps` of the wheel, positive = up.
    fn scroll(&mut self, steps: i32) {
        const WHEEL: u32 = 0;
        const VERTICAL: u32 = 0;
        self.send_to_pointers(|client, id, version| {
            if version >= WITH_FRAMES {
                client.event(id, 6).uint(WHEEL);
                client.event(id, 8).uint(VERTICAL).int(-steps);
            }
            let event = client.event(id, 4).uint(time()).uint(VERTICAL);
            event.fixed(-steps * STEP);
        });
    }
}
