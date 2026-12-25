//! Pictures that programs show in the text (sixels).

use core::ops::Range;

use libdelta::Shm;
use libdelta_ui::{Canvas, Rect};
use libmedia::sixel::{HEIGHT, Sixel, WIDTH};

/// Most pictures of one tab, and the memory that they may take.
const MOST: usize = 24;
const MOST_BYTES: usize = 16 * 1024 * 1024;

pub struct Picture {
    /// Its first line, counted like those of the text. It may be above the first one.
    pub line: isize,
    pub column: usize,
    /// How many lines it covers.
    pub rows: usize,
    /// Of a program that fills the screen.
    full: bool,
    width: usize,
    height: usize,
    pixels: Shm,
}

impl Picture {
    /// Draws what is inside `area`, with the upper left corner at `x` and `y`.
    pub fn draw(&self, canvas: &mut Canvas, area: Rect, x: i32, y: i32) {
        let pixels = seen(&self.pixels);
        let above = (area.y - y).clamp(0, self.height as i32);
        let below = (y + self.height as i32 - area.y - area.h).clamp(0, self.height as i32 - above);
        let rows = above as usize * self.width..(self.height - below as usize) * self.width;
        let height = self.height as i32 - above - below;
        canvas.argb(x, y + above, self.width as i32, height, &pixels[rows]);
    }
}

/// The picture that a program is sending.
struct Coming {
    sixel: Sixel,
    pixels: Shm,
}

#[derive(Default)]
pub struct Pictures {
    /// From the oldest to the newest.
    list: [Option<Picture>; MOST],
    coming: Option<Coming>,
}

impl Pictures {
    /// Starts to take a picture. `false` = there is no memory for it.
    pub fn begin(&mut self) -> bool {
        self.coming = Shm::new(WIDTH * HEIGHT * 4).ok().map(|pixels| Coming {
            sixel: Sixel::default(),
            pixels,
        });
        self.coming.is_some()
    }

    pub fn feed(&mut self, character: char) {
        if let (Some(coming), Ok(byte)) = (&mut self.coming, u8::try_from(character)) {
            coming.sixel.feed(byte, changed(&mut coming.pixels));
        }
    }

    /// Width and height of the picture that came, if there is anything.
    pub fn painted(&self) -> Option<[usize; 2]> {
        let size = self.coming.as_ref()?.sixel.size();
        (size[1] > 0).then_some(size)
    }

    /// The picture is complete.
    pub fn end(&mut self, line: isize, column: usize, rows: usize, full: bool) {
        let size = self.painted();
        let (Some(coming), Some([width, height])) = (self.coming.take(), size) else {
            return;
        };
        let bytes = width * height * 4;
        let Ok(mut pixels) = Shm::new(bytes) else {
            return;
        };
        let from = seen(&coming.pixels).as_chunks::<WIDTH>().0;
        for (to, from) in changed(&mut pixels).chunks_exact_mut(width).zip(from) {
            to.copy_from_slice(&from[..width]);
        }
        let new = Picture {
            line,
            column,
            rows,
            full,
            width,
            height,
            pixels,
        };
        // The next one of a film covers the last one.
        self.remove(full, |old| {
            (old.line, old.column) == (line, column) && old.width <= width && old.height <= height
        });
        let used = |list: &[Option<Picture>]| -> usize {
            list.iter().flatten().map(|p| p.width * p.height * 4).sum()
        };
        while self.list[MOST - 1].is_some() || used(&self.list) + bytes > MOST_BYTES {
            if self.list[0].take().is_none() {
                break;
            }
            self.close_up();
        }
        if let Some(free) = self.list.iter_mut().find(|p| p.is_none()) {
            *free = Some(new);
        }
    }

    /// Forgets pictures of one of the two screens.
    pub fn remove(&mut self, full: bool, gone: impl Fn(&Picture) -> bool) {
        for place in &mut self.list {
            place.take_if(|p| p.full == full && gone(p));
        }
        self.close_up();
    }

    /// Moves those inside `lines`. One that would leave them goes away.
    pub fn shift(&mut self, full: bool, lines: Range<isize>, by: isize) {
        let inside = |p: &Picture| p.line >= lines.start && p.line + p.rows as isize <= lines.end;
        for place in &mut self.list {
            if let Some(picture) = place.as_mut().filter(|p| p.full == full && inside(p)) {
                picture.line += by;
                if !inside(picture) {
                    *place = None;
                }
            }
        }
        self.close_up();
    }

    pub fn of(&self, full: bool) -> impl Iterator<Item = &Picture> {
        self.list.iter().flatten().filter(move |p| p.full == full)
    }

    /// Fills the holes in the list.
    fn close_up(&mut self) {
        let mut next = 0;
        for i in 0..MOST {
            if self.list[i].is_some() {
                self.list.swap(next, i);
                next += 1;
            }
        }
    }
}

fn changed(memory: &mut Shm) -> &mut [u32] {
    libdelta_ui::client::pixels(memory)
}

fn seen(memory: &Shm) -> &[u32] {
    // SAFETY: every bit pattern is a valid `u32`.
    unsafe { memory.align_to().1 }
}
