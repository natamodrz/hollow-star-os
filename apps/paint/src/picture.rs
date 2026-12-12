//! Picture with its older versions, and everything that draws on it.

use libdelta::delta_abi::errno;
use libdelta::{Result, Shm, fs};
use libdelta_ui::client::pixels;
use libdelta_ui::{Rect, lerp_color, photo};
use libmedia::png;
use libvector::{Mask, ONE, Pen, Point, Transform};

pub const WHITE: u32 = 0x00FF_FFFF;
/// Points of the largest picture.
const LARGEST: usize = 1920 * 1200;
/// Versions that are kept, with the newest one.
const VERSIONS: usize = 8;
/// Of a quarter of a circle, with 65536 as 1.
const SINES: [i32; 33] = [
    0, 3_216, 6_424, 9_616, 12_785, 15_924, 19_024, 22_078, 25_080, 28_020, 30_893, 33_692, 36_410,
    39_040, 41_576, 44_011, 46_341, 48_559, 50_660, 52_639, 54_491, 56_212, 57_798, 59_244, 60_547,
    61_705, 62_714, 63_572, 64_277, 64_827, 65_220, 65_457, 65_536,
];
const CORNERS: usize = 128;

/// Area without a size.
pub const NOTHING: Rect = Rect::new(0, 0, 0, 0);

pub struct Picture {
    pub width: i32,
    pub height: i32,
    versions: [Option<Shm>; VERSIONS],
    /// Numbers of the versions that exist, and of the visible one.
    oldest: usize,
    current: usize,
    newest: usize,
    /// How much of each point the current shape covers.
    cover: Shm,
    /// For outlines and for filling. All are 0 in between.
    cells: Shm,
}

impl Picture {
    pub fn new(width: usize, height: usize) -> Result<Self> {
        let count = width * height;
        if count == 0 || count > LARGEST {
            return Err(errno::ENOMEM);
        }
        let mut picture = Self {
            width: width as i32,
            height: height as i32,
            versions: [const { None }; VERSIONS],
            oldest: 0,
            current: 0,
            newest: 0,
            cover: Shm::new(count)?,
            cells: Shm::new(count * 4)?,
        };
        picture.versions[0] = Some(Shm::new(count * 4)?);
        picture.pixels().fill(WHITE);
        Ok(picture)
    }

    pub fn open(path: &str) -> Result<Self> {
        let file = fs::read(path)?;
        let mut found = photo::open(&file, (1280, 800))?;
        let (mut width, mut height) = (found.width, found.height);
        while width * height > LARGEST {
            (width, height) = (width / 2, height / 2);
        }
        let mut picture = Self::new(width, height)?;
        let size = (found.width, found.height);
        photo::fill(found.pixels(), size, picture.pixels(), width);
        Ok(picture)
    }

    pub fn save(&mut self, path: &str) -> Result<()> {
        let width = self.width as usize;
        let mut file = Shm::new(png::largest(width, self.height as usize))?;
        let length = png::encode(self.pixels(), width, &mut file).ok_or(errno::EIO)?;
        fs::write(path, &file[..length])
    }

    pub fn area(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    pub fn pixels(&mut self) -> &mut [u32] {
        match &mut self.versions[self.current % VERSIONS] {
            Some(version) => pixels(version),
            None => &mut [],
        }
    }

    fn place(&self, x: i32, y: i32) -> usize {
        (y * self.width + x) as usize
    }

    pub fn color(&mut self, x: i32, y: i32) -> Option<u32> {
        let place = self.place(x, y);
        let inside = self.area().contains(x, y);
        inside.then(|| self.pixels()[place])
    }

    /// Keeps the picture as it is now, and goes on with a copy.
    pub fn begin(&mut self) -> Result<()> {
        let next = (self.current + 1) % VERSIONS;
        if self.versions[next].is_none() {
            self.versions[next] = match Shm::new(self.pixels().len() * 4) {
                Ok(new) => Some(new),
                // Without free memory, the oldest version is given up.
                Err(code) if self.oldest == self.current => return Err(code),
                Err(_) => {
                    self.oldest += 1;
                    self.versions[(self.oldest - 1) % VERSIONS].take()
                }
            };
        }
        self.current += 1;
        self.newest = self.current;
        self.oldest = self.oldest.max((self.current + 1).saturating_sub(VERSIONS));
        let (new, old) = both(&mut self.versions, self.current);
        new.copy_from_slice(old);
        self.cover.fill(0);
        Ok(())
    }

    /// Returns whether there is an older version.
    pub fn undo(&mut self) -> bool {
        let possible = self.current > self.oldest;
        self.current -= usize::from(possible);
        possible
    }

    pub fn redo(&mut self) -> bool {
        let possible = self.current < self.newest;
        self.current += usize::from(possible);
        possible
    }

    /// Removes the current shape from an area.
    pub fn clear(&mut self, area: Rect) {
        let area = area.intersect(self.area());
        for y in area.y..area.y + area.h {
            let start = self.place(area.x, y);
            let row = start..start + area.w as usize;
            self.cover[row.clone()].fill(0);
            let (new, old) = both(&mut self.versions, self.current);
            new[row.clone()].copy_from_slice(&old[row]);
        }
    }

    /// Adds a line through points to the current shape. Returns where.
    pub fn line(&mut self, points: &[Point], width: i32, color: u32) -> Rect {
        let edge = width / 2 + 2 * ONE;
        let side = |of: fn(&Point) -> i32| {
            let values = || points.iter().map(of);
            let (min, max) = (values().min(), values().max());
            let first = (min.unwrap_or(0) - edge).div_euclid(ONE);
            (first, (max.unwrap_or(0) + edge).div_euclid(ONE) - first + 1)
        };
        let ((x, w), (y, h)) = (side(|p| p.x), side(|p| p.y));
        let area = Rect::new(x, y, w, h).intersect(self.area());
        if area.is_empty() {
            return NOTHING;
        }
        let corner = Point::new(-area.x * ONE, -area.y * ONE);
        let cells = &mut pixels(&mut self.cells)[..(area.w * area.h) as usize];
        let mut mask = Mask::new(cells, area.w as usize);
        let mut pen = Pen {
            mask: &mut mask,
            transform: Transform::scaled(1 << 16, corner),
        };
        pen.line(points, width);
        let (start, width) = (area.y * self.width + area.x, self.width as usize);
        let cover = &mut self.cover;
        mask.finish(|x, y, part| {
            let place = start as usize + y * width + x;
            cover[place] = cover[place].max(part);
        });
        let (new, old) = both(&mut self.versions, self.current);
        for y in area.y..area.y + area.h {
            let start = (y * self.width + area.x) as usize;
            let row = start..start + area.w as usize;
            let points = new[row.clone()].iter_mut().zip(&old[row.clone()]);
            for ((new, old), part) in points.zip(&self.cover[row]).filter(|p| *p.1 > 0) {
                *new = lerp_color(*old, color, *part);
            }
        }
        area
    }

    pub fn rectangle(&mut self, [a, b]: [Point; 2], width: i32, color: u32) -> Rect {
        let corners = [a, Point::new(b.x, a.y), b, Point::new(a.x, b.y), a];
        // One line around would be too thick where its ends meet.
        let sides = corners.array_windows::<2>();
        sides.fold(NOTHING, |all, side| {
            all.union(self.line(side, width, color))
        })
    }

    pub fn ellipse(&mut self, [a, b]: [Point; 2], width: i32, color: u32) -> Rect {
        let sine = |i: usize| {
            let (quarter, rest) = (i / 32 % 4, i % 32);
            match quarter {
                0 => SINES[rest],
                1 => SINES[32 - rest],
                2 => -SINES[rest],
                _ => -SINES[32 - rest],
            }
        };
        let along = |from: i32, to: i32, sine: i32| {
            let radius = (i64::from(to - from) * i64::from(sine)) >> 17;
            (from + to) / 2 + radius as i32
        };
        let points: [Point; CORNERS + 1] = core::array::from_fn(|i| {
            let (x, y) = (sine(i + 32), sine(i));
            Point::new(along(a.x, b.x, x), along(a.y, b.y, y))
        });
        let (first, second) = (&points[..=CORNERS / 2], &points[CORNERS / 2..]);
        let start = self.line(first, width, color);
        start.union(self.line(second, width, color))
    }

    /// Fills the area with the same color around a point.
    pub fn fill(&mut self, x: i32, y: i32, color: u32) {
        const SIMILAR: u32 = 40;
        let (width, count) = (self.width as usize, self.pixels().len());
        let start = self.place(x, y);
        let cover = &mut *self.cover;
        let (new, old) = both(&mut self.versions, self.current);
        let first = old[start];
        let neighbors = |place: usize| {
            let column = place % width;
            [
                (column > 0).then(|| place - 1),
                (column + 1 < width).then_some(place + 1),
                place.checked_sub(width),
                Some(place + width).filter(|place| *place < count),
            ]
        };
        // Every point gets onto the list once.
        let list = pixels(&mut self.cells);
        (list[0], cover[start]) = (start as u32, 255);
        let mut length = 1;
        while length > 0 {
            length -= 1;
            let place = core::mem::take(&mut list[length]) as usize;
            new[place] = color;
            for next in neighbors(place).into_iter().flatten() {
                if cover[next] == 0 && difference(old[next], first) <= SIMILAR {
                    cover[next] = 255;
                    list[length] = next as u32;
                    length += 1;
                }
            }
        }
        // Smooth edges of shapes are a mix of two colors, of which one is new now.
        for place in (0..count).filter(|place| cover[*place] == 0) {
            let (column, row) = (place % width, place / width);
            // With the diagonal ones.
            let around = || {
                (0..9).filter_map(|i| {
                    let column = (column + i % 3).checked_sub(1).filter(|c| *c < width)?;
                    let place = (row + i / 3).checked_sub(1)? * width + column;
                    (place < count).then_some(place)
                })
            };
            if around().any(|next| cover[next] != 0) {
                let part = difference(old[place], first);
                let other = around().map(|next| old[next]);
                let other = other.max_by_key(|other| difference(*other, first));
                let other = other.filter(|other| difference(*other, first) > part);
                let other = other.unwrap_or(old[place]);
                let whole = difference(other, first).max(1);
                new[place] = lerp_color(color, other, (part * 255 / whole) as u8);
            }
        }
    }
}

/// The visible version, and the one before.
fn both(versions: &mut [Option<Shm>; VERSIONS], current: usize) -> (&mut [u32], &[u32]) {
    let old = (current + VERSIONS - 1) % VERSIONS;
    match versions.get_disjoint_mut([current % VERSIONS, old]) {
        Ok([Some(new), Some(old)]) => (pixels(new), pixels(old)),
        _ => (&mut [], &[]),
    }
}

fn difference(a: u32, b: u32) -> u32 {
    let part = |shift: u32| (a >> shift & 0xFF).abs_diff(b >> shift & 0xFF);
    part(16).max(part(8)).max(part(0))
}
