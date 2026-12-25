//! Menus and hints: windows without a frame that belong to another window (`xdg_popup`, and
//! `override_redirect` of X11).

use alloc::vec::Vec;

use crate::client::Object;
use crate::screen;
use crate::surface::{Area, Link, Role};
use crate::{Place, Server};

/// `xdg_positioner`: where a menu goes, from the upper left corner of the window it belongs to.
#[derive(Clone, Copy, Default)]
pub struct Rule {
    pub size: (i32, i32),
    /// Something in the window, such as a button.
    pub near: Option<Area>,
    pub anchor: u32,
    pub gravity: u32,
    /// What may be done when there is no room.
    pub adjust: u32,
    pub offset: (i32, i32),
}

/// Bits of `adjust` for the x axis. Those for y are twice as large.
const SLIDE: u32 = 1;
const FLIP: u32 = 4;
const RESIZE: u32 = 16;

/// Which side of both axes an `anchor` or a `gravity` means: -1 is left or top, 0 is the middle.
fn sides(value: u32) -> (i32, i32) {
    match value {
        1 => (0, -1),
        2 => (0, 1),
        3 => (-1, 0),
        4 => (1, 0),
        5 => (-1, -1),
        6 => (-1, 1),
        7 => (1, -1),
        8 => (1, 1),
        _ => (0, 0),
    }
}

/// One axis of a menu.
struct Axis {
    /// Where the rectangle begins, and its length.
    near: (i32, i32),
    offset: i32,
    size: i32,
    anchor: i32,
    gravity: i32,
    adjust: u32,
    /// Where the room for menus begins and ends.
    room: (i32, i32),
}

impl Axis {
    fn start(&self, side: i32) -> i32 {
        let (from, length) = self.near;
        let at = from + length * (1 + side * self.anchor) / 2 + self.offset;
        at - self.size * (1 - side * self.gravity) / 2
    }

    /// Start and length.
    fn place(&self) -> (i32, i32) {
        let fits = |start: i32| start >= self.room.0 && start + self.size <= self.room.1;
        let (start, other) = (self.start(1), self.start(-1));
        if fits(start) {
            return (start, self.size);
        }
        if self.adjust & FLIP != 0 && fits(other) {
            return (other, self.size);
        }
        if self.adjust & SLIDE != 0 {
            let last = (self.room.1 - self.size).max(self.room.0);
            return (start.clamp(self.room.0, last), self.size);
        }
        if self.adjust & RESIZE != 0 {
            let from = start.max(self.room.0);
            let end = (start + self.size).min(self.room.1);
            if end > from {
                return (from, end - from);
            }
        }
        (start, self.size)
    }
}

impl Rule {
    /// `room` for menus, with the window at 0, 0.
    fn place(&self, room: Area) -> Area {
        let near = self.near.unwrap_or(Area::new(0, 0, 1, 1));
        let (anchor, gravity) = (sides(self.anchor), sides(self.gravity));
        let x = Axis {
            near: (near.x, near.w),
            offset: self.offset.0,
            size: self.size.0,
            anchor: anchor.0,
            gravity: gravity.0,
            adjust: self.adjust,
            room: (room.x, room.x + room.w),
        };
        let y = Axis {
            near: (near.y, near.h),
            offset: self.offset.1,
            size: self.size.1,
            anchor: anchor.1,
            gravity: gravity.1,
            adjust: self.adjust >> 1,
            room: (room.y, room.y + room.h),
        };
        let ((x, w), (y, h)) = (x.place(), y.place());
        Area::new(x, y, w, h)
    }
}

/// Values from programs stay far from the limits of numbers.
pub fn sane(value: i32) -> i32 {
    value.clamp(-30_000, 30_000)
}

impl Server {
    /// The window that a menu belongs to in the end, or the surface itself.
    pub fn root_of(&mut self, place: Place) -> Place {
        let mut root = place;
        // Programs could make a circle.
        for _ in 0..16 {
            let link = self.surface(root).and_then(|surface| surface.link);
            let Some(link) = link else { break };
            root.surface = link.parent;
        }
        root
    }

    /// Which surface gets the keys of this window: the last menu that has asked for them.
    pub fn keys_for(&mut self, window: Place) -> Place {
        let Some(client) = &mut self.clients[window.client] else {
            return window;
        };
        let menus = client
            .surfaces()
            .filter(|(_, s)| s.grabs && s.window.is_some());
        // The one that was opened last comes first.
        let mut menus: Vec<(u32, u32)> = menus.map(|(id, s)| (s.opened, id)).collect();
        menus.sort_unstable_by(|a, b| b.cmp(a));
        let mut menus = menus
            .into_iter()
            .map(|(_, surface)| Place { surface, ..window });
        menus
            .find(|menu| self.root_of(*menu) == window)
            .unwrap_or(window)
    }

    /// Tells a program where its menu goes. It draws the menu then.
    pub fn place_popup(&mut self, place: Place) {
        let serial = self.next_serial();
        let Some(surface) = self.surface(place) else {
            return;
        };
        let (Role::Popup(popup), Some(xdg)) = (surface.role, surface.xdg) else {
            return;
        };
        let rule = surface.rule;
        let link = surface.link;
        surface.configured = true;
        let parent = link.map(|link| Place {
            surface: link.parent,
            ..place
        });
        let number = parent
            .and_then(|parent| self.surface(parent))
            .and_then(|surface| Some(surface.window.as_ref()?.number));
        let room = number.and_then(screen::popup_room);
        let area = room.map(|room| rule.place(room));
        if let (Some(link), Some(area)) = (link, area)
            && let Some(surface) = self.surface(place)
        {
            surface.link = Some(Link {
                x: area.x,
                y: area.y,
                ..link
            });
        }
        let Some(client) = &mut self.clients[place.client] else {
            return;
        };
        match area {
            Some(area) => {
                let event = client.event(popup, 0).int(area.x).int(area.y);
                event.int(area.w).int(area.h);
                client.event(xdg, 0).uint(serial);
            }
            // There is no window that it could belong to.
            None => drop(client.event(popup, 1)),
        }
    }

    /// The user has clicked somewhere else on the desktop.
    pub fn dismiss(&mut self, place: Place) {
        match self.surface(place).map(|surface| surface.role) {
            Some(Role::Popup(popup)) => {
                if let Some(client) = &mut self.clients[place.client] {
                    client.event(popup, 1);
                }
            }
            Some(Role::Menu(_)) => {
                // X does not know about such clicks. Menus close after one that is far away.
                let root = self.root_of(place);
                self.leave_pointer();
                self.pointer = Some(root);
                self.at = screen::room(true).map_or((0, 0), |(w, h)| (w - 1, h - 1));
                self.enter_pointers();
                self.press(libdelta::delta_abi::pointer_btn::LEFT, true);
                self.press(libdelta::delta_abi::pointer_btn::LEFT, false);
                self.leave_pointer();
            }
            _ => {}
        }
    }
}

impl crate::client::Client {
    /// Requests of `xdg_positioner`.
    pub fn position(&mut self, id: u32, code: u16, args: &mut crate::wire::Reader) -> Option<()> {
        let Some(Object::Positioner(rule)) = self.get_mut(id) else {
            return None;
        };
        let mut int = || args.int().map(sane);
        match code {
            1 => rule.size = (int()?.max(1), int()?.max(1)),
            2 => rule.near = Some(Area::new(int()?, int()?, int()?.max(0), int()?.max(0))),
            3 => rule.anchor = int()? as u32,
            4 => rule.gravity = int()? as u32,
            5 => rule.adjust = int()? as u32,
            6 => rule.offset = (int()?, int()?),
            // Moving with the window is up to the desktop.
            _ => {}
        }
        Some(())
    }
}
