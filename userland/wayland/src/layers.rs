//! Surfaces inside other surfaces (`wl_subsurface`). A window with some of them is put together here
//! from copies of all their pictures.

use alloc::rc::Rc;
use alloc::vec;
use alloc::vec::Vec;

use crate::client::{Client, DISPLAY, INVALID_METHOD, INVALID_OBJECT, NO_MEMORY, Object, Refusal};
use crate::popup::sane;
use crate::requests::FRAMES;
use crate::surface::{Area, Buffer, Pending, Role, Surface};
use crate::wire::Reader;
use crate::{Place, Server};

/// Most surfaces that lie in each other.
const DEEPEST: usize = 8;
/// More than any window has.
const EVERYTHING: Area = Area {
    x: -1_000_000,
    y: -1_000_000,
    w: 2_000_000,
    h: 2_000_000,
};

/// Rectangles that were added to a `wl_region` (`true`) or taken away. The last one counts.
pub type Region = Vec<(bool, Area)>;
/// Where a surface gets the pointer: `None` is everywhere.
pub type Reach = Option<Rc<Region>>;
/// Most rectangles of one region.
pub const RECTANGLES: usize = 256;

/// A surface that lies in another one.
pub struct Layer {
    /// 0 if that is gone.
    parent: u32,
    at: (i32, i32),
    /// Its next place, from the next `commit` of the parent on.
    moved: Option<(i32, i32)>,
    /// Pictures appear together with the next one of the parent, and wait here.
    together: bool,
    waiting: Option<Pending>,
}

/// A copy of what a program has drawn.
pub struct Picture {
    width: i32,
    height: i32,
    /// Its pixels say nothing about what shines through.
    opaque: bool,
    pixels: Vec<[u8; 4]>,
}

/// The rectangle around both, if there are any.
pub fn join(one: Option<Area>, other: Option<Area>) -> Option<Area> {
    match (one, other) {
        (Some(one), Some(other)) => Some(one.with(other)),
        _ => one.or(other),
    }
}

/// `top` in front of `below`. The colors of both were multiplied by their alpha.
fn over(top: u32, below: u32) -> u32 {
    const HALF: u32 = 0x00FF_00FF;
    let left = 255 - (top >> 24);
    let scale = |two: u32| {
        let two = (two & HALF) * left + 0x0080_0080;
        (two + (two >> 8 & HALF)) >> 8 & HALF
    };
    top.wrapping_add(scale(below) | scale(below >> 8) << 8)
}

impl Picture {
    fn new(width: i32, height: i32, opaque: bool) -> Option<Self> {
        let size = usize::try_from(width).ok()? * usize::try_from(height).ok()?;
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(size).ok()?;
        pixels.resize(size, [0; 4]);
        Some(Self {
            width,
            height,
            opaque,
            pixels,
        })
    }

    pub fn area(&self) -> Area {
        Area::new(0, 0, self.width, self.height)
    }

    /// `width` pixels from `x`, `y` on, which must be in the picture.
    fn row(&mut self, x: i32, y: i32, width: i32) -> &mut [[u8; 4]] {
        let start = y as usize * self.width as usize + x as usize;
        &mut self.pixels[start..start + width as usize]
    }

    /// Copies the changed part of the buffer. Returns what looks different now.
    pub fn update(
        old: &mut Option<Self>,
        buffer: &Buffer,
        scale: i32,
        changed: Option<Area>,
    ) -> Option<Area> {
        let all = buffer.logical_area(scale);
        let same = old
            .as_ref()
            .is_some_and(|old| old.area() == all && old.opaque == buffer.opaque);
        let before = old.as_ref().map(Self::area);
        if !same {
            *old = Self::new(all.w, all.h, buffer.opaque);
        }
        let new = old.as_mut()?;
        let part = if same { changed?.within(all) } else { all };
        if part.is_empty() {
            return None;
        }
        for y in part.y..part.y + part.h {
            let to = new.row(part.x, y, part.w).as_flattened_mut();
            buffer.copy_scaled_row(part.x, y, part.w, scale, to);
        }
        if same {
            Some(part)
        } else {
            join(before, Some(part))
        }
    }

    /// Draws row `y` into `out`, whose first pixel is at `x` of the picture.
    fn draw(&mut self, x: i32, y: i32, out: &mut [u32], lowest: bool, alpha_window: bool) {
        let part = Area::new(x, y, out.len() as i32, 1).within(self.area());
        if part.is_empty() {
            return;
        }
        let opaque = self.opaque || (lowest && !alpha_window);
        let out = &mut out[(part.x - x) as usize..];
        for (out, pixel) in out.iter_mut().zip(self.row(part.x, y, part.w)) {
            let pixel = u32::from_le_bytes(*pixel);
            *out = match pixel >> 24 {
                0 if !opaque => continue,
                1..255 if !opaque => over(pixel, *out),
                _ => pixel,
            };
        }
    }
}

impl Surface {
    /// Whether other surfaces were in it, so that its window is put together.
    pub fn is_layered(&self) -> bool {
        !self.layers.is_empty()
    }

    fn reaches(&self, x: i32, y: i32) -> bool {
        let spot = Area::new(x, y, 1, 1);
        let inside = |area: Area| !area.within(spot).is_empty();
        let Some(picture) = &self.picture else {
            return false;
        };
        let part = |region: &Rc<Region>| {
            let last = region.iter().rev().find(|(_, area)| inside(*area));
            last.is_some_and(|(added, _)| *added)
        };
        inside(picture.area()) && self.reach.as_ref().is_none_or(part)
    }

    /// What its window shows so far, for the time before the next picture.
    fn keep_picture(&mut self) {
        let Some(window) = &mut self.window else {
            return;
        };
        let start = self.geometry.map_or((0, 0), |g| (g.x.max(0), g.y.max(0)));
        let (width, height) = (window.width, window.height);
        let picture = Picture::new(start.0 + width, start.1 + height, true);
        self.picture = picture.map(|mut picture| {
            for y in 0..height {
                let to = picture.row(start.0, start.1 + y, width);
                to.as_flattened_mut()
                    .copy_from_slice(window.row(0, y, width));
            }
            picture
        });
    }
}

impl Client {
    fn layer(&mut self, id: u32) -> Option<&mut Layer> {
        self.surface(id)?.layer.as_mut()
    }

    /// How many surfaces it lies in.
    fn depth(&mut self, mut id: u32) -> usize {
        let mut depth = 0;
        while let Some(layer) = self.layer(id) {
            (id, depth) = (layer.parent, depth + 1);
        }
        depth
    }

    /// How many surfaces lie in each other in it.
    fn height(&mut self, id: u32) -> usize {
        let inside = self.surface(id).map(|s| s.layers.clone());
        let inside = inside.into_iter().flatten().filter(|other| *other != id);
        let heights = inside.map(|other| 1 + self.height(other));
        heights.max().unwrap_or(0)
    }

    /// `wl_subcompositor.get_subsurface`.
    pub fn add_layer(&mut self, object: u32, args: &mut Reader) -> Result<(), Refusal> {
        let wrong = (DISPLAY, INVALID_METHOD, "wrong arguments");
        let mut uint = || args.uint().ok_or(wrong);
        let (new, id, parent) = (uint()?, uint()?, uint()?);
        let Some(surface) = self.surface(id) else {
            return Err((DISPLAY, INVALID_OBJECT, "no surface"));
        };
        if surface.role != Role::None || surface.xdg.is_some() {
            return Err((object, 0, "the surface has a role"));
        }
        let mut above = parent;
        while above != id
            && let Some(layer) = self.layer(above)
        {
            above = layer.parent;
        }
        if above == id || self.surface(parent).is_none() {
            return Err((object, 1, "a surface cannot lie in itself"));
        }
        if self.depth(parent) + 1 + self.height(id) > DEEPEST {
            return Err((DISPLAY, NO_MEMORY, "too many surfaces in each other"));
        }
        self.add(new, Object::Layer(id))?;
        if let Some(outer) = self.surface(parent) {
            if !outer.is_layered() {
                outer.layers.push(parent);
                outer.keep_picture();
            }
            outer.layers.push(id);
            if let Some(order) = &mut outer.new_layers {
                order.push(id);
            }
        }
        if let Some(surface) = self.surface(id) {
            surface.role = Role::Layer;
            surface.layer = Some(Layer {
                parent,
                at: (0, 0),
                moved: None,
                together: true,
                waiting: None,
            });
        }
        Ok(())
    }

    /// Requests of `wl_subsurface`.
    pub fn change_layer(
        &mut self,
        object: u32,
        id: u32,
        code: u16,
        args: &mut Reader,
    ) -> Result<(), Refusal> {
        let wrong = (DISPLAY, INVALID_METHOD, "wrong arguments");
        if code == 0 {
            self.end_layer(id);
            self.remove(object);
            return Ok(());
        }
        // The surface may be gone already.
        let Some(layer) = self.layer(id) else {
            return Ok(());
        };
        let parent = layer.parent;
        match code {
            1 => {
                let mut int = || args.int().map(sane).ok_or(wrong);
                layer.moved = Some((int()?, int()?));
            }
            2 | 3 => {
                let other = args.uint().ok_or(wrong)?;
                let Some(outer) = self.surface(parent) else {
                    return Ok(());
                };
                let mut order = outer.new_layers.take();
                let order = order.get_or_insert_with(|| outer.layers.clone());
                order.retain(|one| *one != id);
                let place = order.iter().position(|one| *one == other);
                let place = place.filter(|_| other != id);
                let place = place.ok_or((object, 0, "no surface beside this one"))?;
                order.insert(place + usize::from(code == 2), id);
                outer.new_layers = Some(core::mem::take(order));
            }
            4 => layer.together = true,
            5 => {
                layer.together = false;
                if !self.waits_for_parent(id)
                    && let Some(waiting) = self.layer(id).and_then(|layer| layer.waiting.take())
                {
                    let changed = self.settle(id, waiting);
                    self.repaint(id, changed);
                }
            }
            _ => return Err((object, INVALID_METHOD, "unknown request")),
        }
        Ok(())
    }

    /// The surface lies in no other one any more.
    pub fn end_layer(&mut self, id: u32) {
        let Some(surface) = self.surface(id) else {
            return;
        };
        let Some(layer) = surface.layer.take() else {
            return;
        };
        (surface.role, surface.picture, surface.shown) = (Role::None, None, true);
        if let Some(mut waiting) = layer.waiting {
            surface.frames.append(&mut waiting.frames);
            self.give_back(waiting.buffer.flatten().map(|b| b.0));
        }
        if let Some(outer) = self.surface(layer.parent) {
            outer.layers.retain(|one| *one != id);
            if let Some(order) = &mut outer.new_layers {
                order.retain(|one| *one != id);
            }
            self.repaint(layer.parent, Some(EVERYTHING));
        }
    }

    /// The surface is destroyed soon, so those in it are not seen any more.
    pub fn end_layers_in(&mut self, id: u32) {
        let inside = self
            .surface(id)
            .map(|s| core::mem::take(&mut s.layers))
            .unwrap_or_default();
        for other in inside {
            if let Some(layer) = self.layer(other) {
                layer.parent = 0;
            }
        }
    }

    fn give_back(&mut self, buffer: Option<u32>) {
        if let Some(id) = buffer
            && matches!(self.get(id), Some(Object::Buffer(_)))
        {
            self.event(id, 0);
        }
    }

    /// Whether pictures of this surface appear together with those of the one that it lies in.
    fn waits_for_parent(&mut self, mut id: u32) -> bool {
        while let Some(layer) = self.layer(id) {
            if layer.together {
                return true;
            }
            id = layer.parent;
        }
        false
    }

    /// `commit` of a surface in another one.
    fn commit_layer(&mut self, id: u32) -> Result<(), Refusal> {
        let waits = self.waits_for_parent(id);
        let Some(surface) = self.surface(id) else {
            return Ok(());
        };
        let new = core::mem::take(&mut surface.pending);
        let mut old = None;
        let waiting = match &mut surface.layer {
            Some(layer) => layer.waiting.take(),
            None => None,
        };
        let mut all = waiting.unwrap_or_default();
        if new.buffer.is_some() {
            old = core::mem::replace(&mut all.buffer, new.buffer).flatten();
        }
        all.damage = join(all.damage, new.damage);
        all.damage_buffer = join(all.damage_buffer, new.damage_buffer);
        all.scale = new.scale.or(all.scale);
        all.frames.extend(new.frames);
        all.reach = new.reach.or(all.reach);
        if surface.frames.len() + all.frames.len() > FRAMES {
            return Err((id, NO_MEMORY, "too many callbacks"));
        }
        if waits {
            if let Some(layer) = &mut surface.layer {
                layer.waiting = Some(all);
            }
        } else {
            let changed = self.settle(id, all);
            self.repaint(id, changed);
        }
        self.give_back(old.map(|b| b.0));
        Ok(())
    }

    /// What was asked for this surface counts now. Returns which part of it looks different.
    fn settle(&mut self, id: u32, mut new: Pending) -> Option<Area> {
        let surface = self.surface(id)?;
        surface.frames.append(&mut new.frames);
        surface.shown = true;
        if let Some(reach) = new.reach {
            surface.reach = reach;
        }
        if let Some(scale) = new.scale {
            surface.scale = scale;
        }
        let scale = surface.buffer_scale();
        let damage = Surface::logical_damage(scale, new.damage, new.damage_buffer);
        let changed = match &new.buffer {
            None => None,
            Some(None) => surface.picture.take().map(|_| EVERYTHING),
            Some(Some((_, buffer))) => {
                let first = surface.picture.is_none();
                let changed = Picture::update(&mut surface.picture, buffer, scale, damage);
                // Those in it appear as well.
                if first { Some(EVERYTHING) } else { changed }
            }
        };
        self.give_back(new.buffer.flatten().map(|b| b.0));
        join(changed, self.settle_layers(id))
    }

    /// As [`Self::settle`], for those in the surface that have waited for it.
    fn settle_layers(&mut self, id: u32) -> Option<Area> {
        let surface = self.surface(id)?;
        let mut changed = None;
        if let Some(order) = surface.new_layers.take() {
            surface.layers = order;
            changed = Some(EVERYTHING);
        }
        for other in surface.layers.clone() {
            if other == id {
                continue;
            }
            let Some(layer) = self.layer(other) else {
                continue;
            };
            if let Some(at) = layer.moved.take().filter(|at| *at != layer.at) {
                layer.at = at;
                changed = Some(EVERYTHING);
            }
            let at = layer.at;
            if let Some(waiting) = layer.waiting.take() {
                let part = self.settle(other, waiting);
                changed = join(changed, part.map(|part| part.moved(at)));
            }
        }
        changed
    }

    /// The surfaces of a window that can be seen, with their places. The lowest one comes first.
    fn layers(&mut self, id: u32, at: (i32, i32), out: &mut Vec<(u32, i32, i32)>) {
        let Some(surface) = self.surface(id).filter(|s| s.picture.is_some()) else {
            return;
        };
        if !surface.is_layered() {
            out.push((id, at.0, at.1));
            return;
        }
        for other in surface.layers.clone() {
            if other == id {
                out.push((id, at.0, at.1));
            } else if let Some(layer) = self.layer(other) {
                let (x, y) = layer.at;
                self.layers(other, (at.0 + x, at.1 + y), out);
            }
        }
    }

    /// Shows the changed part of a surface in its window.
    fn repaint(&mut self, mut id: u32, mut changed: Option<Area>) {
        while let Some(layer) = self.layer(id) {
            changed = changed.map(|area| area.moved(layer.at));
            id = layer.parent;
        }
        let Some(surface) = self.surface(id) else {
            return;
        };
        surface.shown = true;
        let Some(size) = surface.picture.as_ref().map(Picture::area) else {
            return;
        };
        let frame = surface.frame_of(size);
        let Some(mut window) = surface.window.take() else {
            return;
        };
        let room = Area::new(frame.x, frame.y, window.width, window.height);
        let part = changed.map_or(Area::new(0, 0, 0, 0), |area| area.within(room));
        if !part.is_empty() {
            let mut layers = Vec::new();
            self.layers(id, (0, 0), &mut layers);
            // Nobody sees what lies behind this one.
            let hides = |(id, x, y): &(u32, i32, i32)| {
                let surface = self.surface(*id);
                let picture = surface.and_then(|s| s.picture.as_ref());
                picture.is_some_and(|p| p.opaque && part.within(p.area().moved((*x, *y))) == part)
            };
            let first = layers.iter().rposition(hides).unwrap_or(0);
            let alpha_window = window.style.alpha;
            let visible_layers = &layers[first..];
            let fast_single = if let [(only_id, left, top)] = visible_layers
                && !alpha_window
                && let Some(surface) = self.surface(*only_id)
                && let Some(picture) = &mut surface.picture
                && part.within(picture.area().moved((*left, *top))) == part
            {
                for y in part.y..part.y + part.h {
                    let src = picture.row(part.x - left, y - top, part.w).as_flattened();
                    let dst = window.row(part.x - frame.x, y - frame.y, part.w);
                    dst.copy_from_slice(src);
                }
                true
            } else {
                false
            };
            if !fast_single {
                let fill_color = if alpha_window { 0 } else { 0xFF00_0000 };
                let mut row = vec![0; part.w as usize];
                for y in part.y..part.y + part.h {
                    row.fill(fill_color);
                    for (i, (id, left, top)) in visible_layers.iter().enumerate() {
                        if let Some(surface) = self.surface(*id)
                            && let Some(picture) = &mut surface.picture
                        {
                            picture.draw(part.x - left, y - top, &mut row, i == 0, alpha_window);
                        }
                    }
                    let to = window.row(part.x - frame.x, y - frame.y, part.w);
                    for (to, pixel) in to.as_chunks_mut().0.iter_mut().zip(&row) {
                        *to = pixel.to_le_bytes();
                    }
                }
            }
            window.present(part.x - frame.x, part.y - frame.y, part.w, part.h);
            self.set_shown(id, false);
        }
        if let Some(surface) = self.surface(id) {
            surface.window = Some(window);
        }
    }

    /// Whether the last pictures of a window and of everything in it are on the screen.
    pub fn set_shown(&mut self, id: u32, shown: bool) {
        let Some(surface) = self.surface(id) else {
            return;
        };
        surface.shown = shown;
        for other in surface.layers.clone() {
            if other != id {
                self.set_shown(other, shown);
            }
        }
    }

    /// The surface of a window under the pointer, and the place in it. `held` keeps the pointer.
    fn under(&mut self, id: u32, (x, y): (i32, i32), held: Option<u32>) -> (u32, (i32, i32)) {
        let mut layers = Vec::new();
        if self.surface(id).is_some_and(|s| s.is_layered()) {
            self.layers(id, (0, 0), &mut layers);
        }
        let found = layers.iter().rev().find(|(one, left, top)| match held {
            Some(held) => *one == held,
            None => {
                let surface = self.surface(*one);
                *one == id || surface.is_some_and(|s| s.reaches(x - left, y - top))
            }
        });
        found.map_or((id, (x, y)), |(one, left, top)| (*one, (x - left, y - top)))
    }
}

impl Server {
    /// `commit` of any surface. Everything that was asked for it counts from now on, unless it waits
    /// for the surface that it lies in.
    pub fn commit(&mut self, place: Place) -> Result<(), Refusal> {
        let layered = |s: &mut Surface| (s.layer.is_some(), s.is_layered());
        let Some((is_layer, has_layers)) = self.surface(place).map(layered) else {
            return Ok(());
        };
        if !is_layer {
            self.commit_window(place)?;
        }
        if let Some(client) = &mut self.clients[place.client] {
            if is_layer {
                return client.commit_layer(place.surface);
            }
            if has_layers {
                let new = client.surface(place.surface);
                let new = new.and_then(|surface| surface.changed.take());
                let changed = join(new, client.settle_layers(place.surface));
                client.repaint(place.surface, changed);
            }
        }
        Ok(())
    }

    /// The surface with the window that this one lies in, or the same one.
    pub fn window_of(&mut self, mut place: Place) -> Place {
        while let Some(layer) = self.surface(place).and_then(|s| s.layer.as_ref()) {
            place.surface = layer.parent;
        }
        place
    }

    /// The surface under the pointer, which is at `at` in this window, and the place in it.
    pub fn surface_under(&mut self, window: Place, at: (i32, i32)) -> (Place, (i32, i32)) {
        let held = match self.pointer.filter(|_| self.buttons != 0) {
            Some(place) if self.window_of(place) == window => Some(place.surface),
            _ => None,
        };
        let Some(client) = &mut self.clients[window.client] else {
            return (window, at);
        };
        let (surface, at) = client.under(window.surface, at, held);
        (Place { surface, ..window }, at)
    }
}
