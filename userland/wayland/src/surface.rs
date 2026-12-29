//! A surface: the picture of a program, and its window once it has one.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

use crate::layers::{Layer, Picture, Reach, join};
use crate::popup::Rule;
use crate::screen::{Icon, Style, Window};
use crate::sys::Map;

/// A rectangle, whose right and lower edge may lie anywhere.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Area {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    /// The part of both, which may be empty.
    pub fn within(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self.x.saturating_add(self.w);
        let bottom = self.y.saturating_add(self.h);
        let right = right.min(other.x.saturating_add(other.w));
        let bottom = bottom.min(other.y.saturating_add(other.h));
        Self::new(
            x,
            y,
            right.saturating_sub(x).max(0),
            bottom.saturating_sub(y).max(0),
        )
    }

    /// The smallest rectangle around both.
    pub fn with(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let right = self.x.saturating_add(self.w);
        let bottom = self.y.saturating_add(self.h);
        let right = right.max(other.x.saturating_add(other.w));
        let bottom = bottom.max(other.y.saturating_add(other.h));
        Self::new(x, y, right.saturating_sub(x), bottom.saturating_sub(y))
    }

    pub fn moved(self, (x, y): (i32, i32)) -> Self {
        Self::new(
            self.x.saturating_add(x),
            self.y.saturating_add(y),
            self.w,
            self.h,
        )
    }

    pub fn is_empty(self) -> bool {
        self.w <= 0 || self.h <= 0
    }
}

/// A picture in the memory of a program, with 4 bytes for a pixel.
pub struct Buffer {
    pub map: Rc<Map>,
    pub offset: usize,
    pub width: i32,
    pub height: i32,
    pub stride: usize,
    /// `xrgb8888`: what lies behind does not matter.
    pub opaque: bool,
}

impl Buffer {
    /// `None` if the picture does not lie in the memory.
    pub fn new(
        map: &Rc<Map>,
        [offset, width, height, stride]: [i32; 4],
        opaque: bool,
    ) -> Option<Self> {
        const MOST: i32 = 16_384;
        if offset < 0 || !(1..=MOST).contains(&width) || !(1..=MOST).contains(&height) {
            return None;
        }
        if stride < width * 4 {
            return None;
        }
        let end = i64::from(stride) * i64::from(height) + i64::from(offset);
        (end <= map.len() as i64).then(|| Self {
            map: map.clone(),
            offset: offset as usize,
            width,
            height,
            stride: stride as usize,
            opaque,
        })
    }

    pub fn area(&self) -> Area {
        Area::new(0, 0, self.width, self.height)
    }

    /// Logical size in surface coordinates when `wl_surface.set_buffer_scale` is used.
    pub fn logical_area(&self, scale: i32) -> Area {
        let s = scale.max(1);
        Area::new(0, 0, (self.width / s).max(1), (self.height / s).max(1))
    }

    /// Copies one logical row `y` (from `x`, `width` logical pixels) into `out` (`width * 4` bytes),
    /// downsampling by `scale` when `scale > 1`.
    pub fn copy_scaled_row(&self, x: i32, y: i32, width: i32, scale: i32, out: &mut [u8]) {
        let s = scale.max(1);
        if s == 1 {
            let from = y as usize * self.stride + x as usize * 4;
            self.map.copy(self.offset + from, out);
            return;
        }
        let s_usize = s as usize;
        let count = width as usize;
        let mut src_pixel = [0u8; 4];
        for i in 0..count {
            let bx = (x + i as i32) * s;
            let by = y * s;
            if s == 2 && bx + 1 < self.width && by + 1 < self.height {
                let mut sum = [0u32; 4];
                for dy in 0..2 {
                    let row_off = self.offset + (by + dy) as usize * self.stride + bx as usize * 4;
                    let mut pair = [0u8; 8];
                    self.map.copy(row_off, &mut pair);
                    for c in 0..4 {
                        sum[c] += u32::from(pair[c]) + u32::from(pair[c + 4]);
                    }
                }
                for c in 0..4 {
                    out[i * 4 + c] = ((sum[c] + 2) >> 2) as u8;
                }
            } else {
                let sx = bx.min(self.width - 1) as usize;
                let sy = by.min(self.height - 1) as usize;
                let from = self.offset + sy * self.stride + sx * 4;
                self.map.copy(from, &mut src_pixel);
                let _ = s_usize;
                out[i * 4..i * 4 + 4].copy_from_slice(&src_pixel);
            }
        }
    }
}

/// What an `attach` asked for: the number of the buffer for its release, and the picture.
pub type Attached = Option<(u32, Rc<Buffer>)>;

/// Requests that count from the next `commit` on.
#[derive(Default)]
pub struct Pending {
    pub buffer: Option<Attached>,
    /// Damage in logical surface coordinates (`wl_surface.damage`).
    pub damage: Option<Area>,
    /// Damage in buffer pixel coordinates (`wl_surface.damage_buffer`).
    pub damage_buffer: Option<Area>,
    /// Buffer scale from `wl_surface.set_buffer_scale`.
    pub scale: Option<i32>,
    pub frames: Vec<u32>,
    pub geometry: Option<Area>,
    /// How far the picture has moved, which only matters for the pointer.
    pub offset: (i32, i32),
    /// Only for surfaces in others.
    pub reach: Option<Reach>,
    /// Opaque region from `wl_surface.set_opaque_region`.
    pub opaque_region: Option<Reach>,
}

/// What a surface is for.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Role {
    #[default]
    None,
    /// `xdg_toplevel` with this number: a window.
    Window(u32),
    /// `xdg_popup` with this number: a menu of another window.
    Popup(u32),
    /// A window of X11 with this number (`x11.rs`).
    X11(u32),
    /// A menu of X11.
    Menu(u32),
    /// A picture of the pointer, which clicks at this place.
    Cursor(i32, i32),
    /// An icon carried with a drag-and-drop session.
    DragIcon,
    /// It lies in another surface (`layers.rs`).
    Layer,
}

/// Where a menu belongs: the surface of a window and the place in it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Link {
    pub parent: u32,
    pub x: i32,
    pub y: i32,
}

#[derive(Default)]
pub struct Surface {
    pub pending: Pending,
    pub role: Role,
    /// Its `xdg_surface`, and the program has heard about its size.
    pub xdg: Option<u32>,
    pub configured: bool,
    pub acknowledged: bool,
    pub geometry: Option<Area>,
    /// For menus: where they are, how to find the place, and whether they want the keyboard.
    pub link: Option<Link>,
    pub rule: Rule,
    pub grabs: bool,
    /// Later ones have a higher number.
    pub opened: u32,
    /// For the pointer.
    pub image: Vec<u32>,
    pub title: String,
    /// What the desktop finds the icon by: the name of the program, and another one in a second
    /// line.
    pub program: String,
    pub icon: Option<Icon>,
    pub least: (i32, i32),
    pub most: (i32, i32),
    /// Programs with rows and columns of text: size of one, and what is around them.
    pub step: (i32, i32),
    pub base: (i32, i32),
    /// The program was made for Linux.
    pub linux: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    /// Size before the window has filled the screen.
    pub before: Option<(i32, i32)>,
    pub window: Option<Window>,
    /// Where it lies in another one, and where it gets the pointer there.
    pub layer: Option<Layer>,
    pub reach: Reach,
    /// Opaque region reported by `wl_surface.set_opaque_region`.
    pub opaque_region: Reach,
    /// Surfaces that lie in it, with the lowest one first. Its own number stands for itself. Empty
    /// if there were none yet; only with some it has a `picture`, whose `changed` part is new.
    pub layers: Vec<u32>,
    /// Their order from the next `commit` on.
    pub new_layers: Option<Vec<u32>>,
    pub picture: Option<Picture>,
    pub changed: Option<Area>,
    /// The last picture of Xwayland while nobody knows yet what the surface is for.
    pub held: Attached,
    /// `wl_callback`s that wait until the picture is on the screen.
    pub frames: Vec<u32>,
    /// The picture is on the screen, or there is none.
    pub shown: bool,
    /// When the last ones were answered.
    pub answered: u64,
    /// Buffer scale (`wl_surface.set_buffer_scale`, 0 means default 1).
    pub scale: i32,
}

impl Surface {
    /// The nearest size that the program can have.
    pub fn fitting(&self, (width, height): (i32, i32)) -> (i32, i32) {
        if self.fullscreen {
            return (width, height);
        }
        let fit = |size: i32, least: i32, most: i32, step: i32, base: i32| {
            let size = if most > 0 { size.min(most) } else { size }.max(least);
            let more = size - base;
            if step > 1 && more > 0 {
                size - more % step
            } else {
                size
            }
            .max(least)
        };
        (
            fit(width, self.least.0, self.most.0, self.step.0, self.base.0),
            fit(height, self.least.1, self.most.1, self.step.1, self.base.1),
        )
    }

    pub fn buffer_scale(&self) -> i32 {
        self.scale.max(1)
    }

    /// Combines surface-coordinate damage and buffer-coordinate damage into logical surface area.
    pub fn logical_damage(
        scale: i32,
        surface_dmg: Option<Area>,
        buffer_dmg: Option<Area>,
    ) -> Option<Area> {
        let s = scale.max(1);
        let scaled = buffer_dmg.map(|b| {
            let x = b.x.div_euclid(s);
            let y = b.y.div_euclid(s);
            let right = b.x.saturating_add(b.w).saturating_add(s - 1).div_euclid(s);
            let bottom = b.y.saturating_add(b.h).saturating_add(s - 1).div_euclid(s);
            Area::new(x, y, right.saturating_sub(x), bottom.saturating_sub(y))
        });
        join(surface_dmg, scaled)
    }

    /// Whether the desktop window needs premultiplied alpha blending.
    /// Respects `wl_surface.set_opaque_region` and keeps normal titled windows on the fast opaque
    /// `memcpy` path while preserving smooth transparent shadows on popups and borderless surfaces.
    pub fn is_transparent(&self, buffer: &Buffer, frame: Area, is_popup: bool) -> bool {
        if buffer.opaque {
            return false;
        }
        if !is_popup && !self.fullscreen {
            return false;
        }
        if let Some(region) = &self.opaque_region {
            let mut covered = false;
            for &(added, rect) in region.iter() {
                if added && frame.within(rect) == frame {
                    covered = true;
                } else if !added && !frame.within(rect).is_empty() {
                    covered = false;
                }
            }
            if covered {
                return false;
            }
        }
        true
    }

    pub fn style(&self, alpha: bool) -> Style {
        let fixed = self.least == self.most && self.least.0 > 0;
        Style {
            resizable: !fixed,
            fullscreen: self.fullscreen,
            linux: self.linux,
            alpha,
        }
    }

    /// Where the window lies in the picture: programs may draw a shadow around it.
    pub fn frame_of(&self, all: Area) -> Area {
        let part = self.geometry.map_or(all, |area| area.within(all));
        if part.is_empty() { all } else { part }
    }

    /// Copies the changed part of the picture to the window and shows it.
    pub fn paint(&mut self, buffer: &Buffer, damage: Area) {
        let scale = self.buffer_scale();
        if self.is_layered() {
            // `Server::commit` puts them together.
            let new = Picture::update(&mut self.picture, buffer, scale, Some(damage));
            self.changed = join(self.changed, new);
            return;
        }
        let frame = self.frame_of(buffer.logical_area(scale));
        let Some(window) = &mut self.window else {
            return;
        };
        let room = Area::new(frame.x, frame.y, window.width, window.height);
        let part = damage.within(frame).within(room);
        if part.is_empty() {
            // Nothing new, but the program may wait for its turn.
            self.shown = true;
            return;
        }
        let (x, y) = (part.x - frame.x, part.y - frame.y);
        for row in 0..part.h {
            let to = window.row(x, y + row, part.w);
            buffer.copy_scaled_row(part.x, part.y + row, part.w, scale, to);
        }
        window.present(x, y, part.w, part.h);
    }

    pub fn close_window(&mut self) {
        if let Some(window) = self.window.take() {
            window.close();
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        self.close_window();
    }
}
