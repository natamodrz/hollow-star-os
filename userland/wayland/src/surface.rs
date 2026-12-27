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
}

/// What an `attach` asked for: the number of the buffer for its release, and the picture.
pub type Attached = Option<(u32, Rc<Buffer>)>;

/// Requests that count from the next `commit` on.
#[derive(Default)]
pub struct Pending {
    pub buffer: Option<Attached>,
    pub damage: Option<Area>,
    pub frames: Vec<u32>,
    pub geometry: Option<Area>,
    /// How far the picture has moved, which only matters for the pointer.
    pub offset: (i32, i32),
    /// Only for surfaces in others.
    pub reach: Option<Reach>,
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

    pub fn style(&self) -> Style {
        let fixed = self.least == self.most && self.least.0 > 0;
        Style {
            resizable: !fixed,
            fullscreen: self.fullscreen,
            linux: self.linux,
        }
    }

    /// Where the window lies in the picture: programs may draw a shadow around it.
    pub fn frame_of(&self, all: Area) -> Area {
        let part = self.geometry.map_or(all, |area| area.within(all));
        if part.is_empty() { all } else { part }
    }

    /// Copies the changed part of the picture to the window and shows it.
    pub fn paint(&mut self, buffer: &Buffer, damage: Area) {
        if self.is_layered() {
            // `Server::commit` puts them together.
            let new = Picture::update(&mut self.picture, buffer, Some(damage));
            self.changed = join(self.changed, new);
            return;
        }
        let frame = self.frame_of(buffer.area());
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
            let from = (part.y + row) as usize * buffer.stride + part.x as usize * 4;
            let to = window.row(x, y + row, part.w);
            buffer.map.copy(buffer.offset + from, to);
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
