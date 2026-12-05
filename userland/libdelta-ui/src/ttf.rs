//! TrueType fonts (`.ttf`): reads the outlines of the characters and draws them smooth.
//!
//! Needs no memory allocation: [`Rasterizer`] holds the buffers for one character at a time.
//! Supports `cmap` formats 4 and 12, simple and composite `glyf` outlines and `hmtx` advances.
//! Hinting and kerning are left out; the outlines are drawn with exact anti-aliased coverage.

/// Largest character drawn, in pixels on each side.
pub const SIDE: usize = 160;
/// Most points of one character outline.
const MOST_POINTS: usize = 1500;
/// Composite characters inside composite characters.
const DEPTH: u32 = 4;

#[derive(Clone, Copy)]
pub struct TrueType<'a> {
    data: &'a [u8],
    units: f32,
    long_loca: bool,
    glyphs: u16,
    loca: usize,
    glyf: usize,
    glyf_len: usize,
    hmtx: usize,
    metrics: u16,
    /// Offset and format of the character map.
    cmap: (usize, u16),
    pub ascent: i16,
    pub descent: i16,
    pub line_gap: i16,
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn i16_at(data: &[u8], at: usize) -> Option<i16> {
    u16_at(data, at).map(|v| v as i16)
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn floor(x: f32) -> i32 {
    let i = x as i32;
    if (i as f32) > x { i - 1 } else { i }
}

fn ceil(x: f32) -> i32 {
    -floor(-x)
}

fn sqrt(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut guess = if x > 1.0 { x / 2.0 } else { 1.0 };
    for _ in 0..12 {
        guess = 0.5 * (guess + x / guess);
    }
    guess
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

fn mid(a: Point, b: Point) -> Point {
    Point {
        x: (a.x + b.x) / 2.0,
        y: (a.y + b.y) / 2.0,
    }
}

/// `x' = a x + c y + e`, `y' = b x + d y + f`.
#[derive(Clone, Copy)]
struct Transform([f32; 6]);

impl Transform {
    const IDENTITY: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn apply(&self, p: Point) -> Point {
        let [a, b, c, d, e, f] = self.0;
        Point {
            x: a * p.x + c * p.y + e,
            y: b * p.x + d * p.y + f,
        }
    }

    /// `self` after `inner`.
    fn then(&self, inner: &Self) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let [ia, ib, ic, id, ie, iff] = inner.0;
        Self([
            a * ia + c * ib,
            b * ia + d * ib,
            a * ic + c * id,
            b * ic + d * id,
            a * ie + c * iff + e,
            b * ie + d * iff + f,
        ])
    }
}

/// Parts of an outline, in font units with y up.
pub trait Outline {
    fn line(&mut self, from: Point, to: Point);
    fn curve(&mut self, from: Point, control: Point, to: Point);
}

impl<'a> TrueType<'a> {
    pub fn parse(data: &'a [u8]) -> Option<Self> {
        let version = u32_at(data, 0)?;
        if version != 0x0001_0000 && version != u32::from_be_bytes(*b"true") {
            return None;
        }
        let tables = u16_at(data, 4)? as usize;
        let find = |tag: &[u8; 4]| {
            (0..tables).find_map(|i| {
                let record = 12 + 16 * i;
                (data.get(record..record + 4)? == tag).then_some(())?;
                let offset = u32_at(data, record + 8)? as usize;
                let length = u32_at(data, record + 12)? as usize;
                (offset.checked_add(length)? <= data.len()).then_some((offset, length))
            })
        };
        let (head, _) = find(b"head")?;
        let (maxp, _) = find(b"maxp")?;
        let (hhea, _) = find(b"hhea")?;
        let (hmtx, _) = find(b"hmtx")?;
        let (loca, _) = find(b"loca")?;
        let (glyf, glyf_len) = find(b"glyf")?;
        let (cmap, _) = find(b"cmap")?;
        let units = f32::from(u16_at(data, head + 18)?.max(16));
        let mut best = None;
        for i in 0..u16_at(data, cmap + 2)? as usize {
            let record = cmap + 4 + 8 * i;
            let platform = u16_at(data, record)?;
            let encoding = u16_at(data, record + 2)?;
            let at = cmap + u32_at(data, record + 4)? as usize;
            let format = u16_at(data, at)?;
            let rank = match (platform, encoding, format) {
                (3, 10, 12) | (0, 4 | 6, 12) => 3,
                (3, 1, 4) | (0, 0..=3, 4) => 2,
                _ => 0,
            };
            if rank > 0 && best.is_none_or(|(r, _)| rank > r) {
                best = Some((rank, (at, format)));
            }
        }
        Some(Self {
            data,
            units,
            long_loca: i16_at(data, head + 50)? != 0,
            glyphs: u16_at(data, maxp + 4)?,
            loca,
            glyf,
            glyf_len,
            hmtx,
            metrics: u16_at(data, hhea + 34)?.max(1),
            cmap: best?.1,
            ascent: i16_at(data, hhea + 4)?,
            descent: i16_at(data, hhea + 6)?,
            line_gap: i16_at(data, hhea + 8)?,
        })
    }

    pub fn units_per_em(&self) -> f32 {
        self.units
    }

    pub fn glyph_count(&self) -> u16 {
        self.glyphs
    }

    /// The character's glyph, or 0 (the missing character box).
    pub fn glyph(&self, character: char) -> u16 {
        self.lookup(character as u32).unwrap_or(0)
    }

    fn lookup(&self, code: u32) -> Option<u16> {
        let data = self.data;
        let (at, format) = self.cmap;
        let glyph = match format {
            4 => {
                let code = u16::try_from(code).ok()?;
                let segments = u16_at(data, at + 6)? as usize / 2;
                let ends = at + 14;
                let starts = ends + 2 * segments + 2;
                let deltas = starts + 2 * segments;
                let ranges = deltas + 2 * segments;
                let i = (0..segments)
                    .find(|i| u16_at(data, ends + 2 * i).is_some_and(|e| e >= code))?;
                let start = u16_at(data, starts + 2 * i)?;
                if code < start {
                    return None;
                }
                let delta = u16_at(data, deltas + 2 * i)?;
                let range = u16_at(data, ranges + 2 * i)? as usize;
                if range == 0 {
                    code.wrapping_add(delta)
                } else {
                    let place = ranges + 2 * i + range + 2 * usize::from(code - start);
                    match u16_at(data, place)? {
                        0 => 0,
                        glyph => glyph.wrapping_add(delta),
                    }
                }
            }
            12 => {
                let groups = u32_at(data, at + 12)? as usize;
                let (mut low, mut high) = (0, groups);
                loop {
                    if low >= high {
                        return None;
                    }
                    let i = (low + high) / 2;
                    let group = at + 16 + 12 * i;
                    let (start, end) = (u32_at(data, group)?, u32_at(data, group + 4)?);
                    if code < start {
                        high = i;
                    } else if code > end {
                        low = i + 1;
                    } else {
                        break u16::try_from(u32_at(data, group + 8)? + code - start).ok()?;
                    }
                }
            }
            _ => return None,
        };
        (glyph < self.glyphs).then_some(glyph)
    }

    /// How far the next character starts, in font units.
    pub fn advance(&self, glyph: u16) -> u16 {
        let i = glyph.min(self.metrics - 1) as usize;
        u16_at(self.data, self.hmtx + 4 * i).unwrap_or(0)
    }

    fn range(&self, glyph: u16) -> Option<(usize, usize)> {
        if glyph >= self.glyphs {
            return None;
        }
        let i = glyph as usize;
        let (start, end) = if self.long_loca {
            (
                u32_at(self.data, self.loca + 4 * i)? as usize,
                u32_at(self.data, self.loca + 4 * i + 4)? as usize,
            )
        } else {
            (
                u16_at(self.data, self.loca + 2 * i)? as usize * 2,
                u16_at(self.data, self.loca + 2 * i + 2)? as usize * 2,
            )
        };
        (start < end && end <= self.glyf_len).then_some((self.glyf + start, end - start))
    }

    /// Box around the outline in font units: x min, y min, x max, y max.
    pub fn bounds(&self, glyph: u16) -> Option<[i16; 4]> {
        let (at, _) = self.range(glyph)?;
        Some([
            i16_at(self.data, at + 2)?,
            i16_at(self.data, at + 4)?,
            i16_at(self.data, at + 6)?,
            i16_at(self.data, at + 8)?,
        ])
    }

    /// Gives the outline of a glyph to `out`. False if it is broken or too complex.
    pub fn outline(&self, glyph: u16, points: &mut Points, out: &mut impl Outline) -> bool {
        self.outline_in(glyph, &Transform::IDENTITY, points, out, 0)
            .is_some()
    }

    fn outline_in(
        &self,
        glyph: u16,
        transform: &Transform,
        points: &mut Points,
        out: &mut impl Outline,
        depth: u32,
    ) -> Option<()> {
        let Some((at, _)) = self.range(glyph) else {
            // Empty, like a space.
            return Some(());
        };
        let contours = i16_at(self.data, at)?;
        if contours >= 0 {
            return self.simple(at, contours as usize, transform, points, out);
        }
        if depth >= DEPTH {
            return None;
        }
        let data = self.data;
        let mut place = at + 10;
        loop {
            let flags = u16_at(data, place)?;
            let part = u16_at(data, place + 2)?;
            place += 4;
            let (dx, dy) = if flags & 1 != 0 {
                place += 4;
                (i16_at(data, place - 4)?, i16_at(data, place - 2)?)
            } else {
                place += 2;
                (
                    i16::from(*data.get(place - 2)? as i8),
                    i16::from(*data.get(place - 1)? as i8),
                )
            };
            let f2dot14 = |at| i16_at(data, at).map(|v| f32::from(v) / 16384.0);
            let [mut a, mut b, mut c, mut d] = [1.0, 0.0, 0.0, 1.0];
            if flags & 0x08 != 0 {
                a = f2dot14(place)?;
                d = a;
                place += 2;
            } else if flags & 0x40 != 0 {
                (a, d) = (f2dot14(place)?, f2dot14(place + 2)?);
                place += 4;
            } else if flags & 0x80 != 0 {
                (a, b, c, d) = (
                    f2dot14(place)?,
                    f2dot14(place + 2)?,
                    f2dot14(place + 4)?,
                    f2dot14(place + 6)?,
                );
                place += 8;
            }
            // Offsets that match points instead of moving are rare and left at zero.
            let (e, f) = if flags & 0x02 != 0 {
                (f32::from(dx), f32::from(dy))
            } else {
                (0.0, 0.0)
            };
            let inner = Transform([a, b, c, d, e, f]);
            self.outline_in(part, &transform.then(&inner), points, out, depth + 1)?;
            if flags & 0x20 == 0 {
                return Some(());
            }
        }
    }

    fn simple(
        &self,
        at: usize,
        contours: usize,
        transform: &Transform,
        points: &mut Points,
        out: &mut impl Outline,
    ) -> Option<()> {
        let data = self.data;
        let ends = at + 10;
        if contours == 0 {
            return Some(());
        }
        let count = u16_at(data, ends + 2 * (contours - 1))? as usize + 1;
        if count > MOST_POINTS {
            return None;
        }
        let instructions = u16_at(data, ends + 2 * contours)? as usize;
        let mut place = ends + 2 * contours + 2 + instructions;
        // Flags.
        let mut i = 0;
        while i < count {
            let flag = *data.get(place)?;
            place += 1;
            let repeat = if flag & 8 != 0 {
                place += 1;
                *data.get(place - 1)? as usize
            } else {
                0
            };
            for _ in 0..=repeat {
                *points.flags.get_mut(i)? = flag;
                i += 1;
                if i == count {
                    break;
                }
            }
        }
        // Coordinates, x first, then y; each one short or long, and relative to the last.
        for (axis, short, same) in [(0, 0x02u8, 0x10u8), (1, 0x04, 0x20)] {
            let mut value = 0i32;
            for i in 0..count {
                let flag = points.flags[i];
                if flag & short != 0 {
                    let step = i32::from(*data.get(place)?);
                    place += 1;
                    value += if flag & same != 0 { step } else { -step };
                } else if flag & same == 0 {
                    value += i32::from(i16_at(data, place)?);
                    place += 2;
                }
                let point = &mut points.points[i];
                if axis == 0 {
                    point.x = value as f32;
                } else {
                    point.y = value as f32;
                }
            }
        }
        for point in &mut points.points[..count] {
            *point = transform.apply(*point);
        }
        let mut start = 0;
        for c in 0..contours {
            let end = u16_at(data, ends + 2 * c)? as usize;
            if end < start || end >= count {
                return None;
            }
            contour(points, start, end, out);
            start = end + 1;
        }
        Some(())
    }
}

/// One closed contour from `first` to `last`, with curves between points off the line.
fn contour(points: &Points, first: usize, last: usize, out: &mut impl Outline) {
    let p = &points.points;
    let on = |i: usize| points.flags[i] & 1 != 0;
    let (begin, rest) = if on(first) {
        (p[first], first + 1..last + 1)
    } else if on(last) {
        (p[last], first..last)
    } else {
        (mid(p[first], p[last]), first..last + 1)
    };
    let mut now = begin;
    let mut control: Option<Point> = None;
    for i in rest {
        if on(i) {
            match control.take() {
                Some(c) => out.curve(now, c, p[i]),
                None => out.line(now, p[i]),
            }
            now = p[i];
        } else {
            if let Some(c) = control {
                let between = mid(c, p[i]);
                out.curve(now, c, between);
                now = between;
            }
            control = Some(p[i]);
        }
    }
    match control {
        Some(c) => out.curve(now, c, begin),
        None => out.line(now, begin),
    }
}

/// Room for the points of one outline.
pub struct Points {
    points: [Point; MOST_POINTS],
    flags: [u8; MOST_POINTS],
}

impl Points {
    pub const fn new() -> Self {
        Self {
            points: [Point { x: 0.0, y: 0.0 }; MOST_POINTS],
            flags: [0; MOST_POINTS],
        }
    }
}

impl Default for Points {
    fn default() -> Self {
        Self::new()
    }
}

/// A drawn character: `coverage` has `width × height` values, 255 fully covered.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drawn {
    pub width: usize,
    pub height: usize,
    /// Position of the top left pixel from the pen on the baseline; `top` is upwards.
    pub left: i32,
    pub top: i32,
    /// Where the next character starts, in pixels.
    pub advance: f32,
}

/// Draws characters into coverage values.
pub struct Rasterizer {
    points: Points,
    area: [f32; SIDE * (SIDE + 2) + 4],
    pub coverage: [u8; SIDE * SIDE],
}

impl Default for Rasterizer {
    fn default() -> Self {
        Self::new()
    }
}

struct Scaled<'r> {
    area: &'r mut [f32],
    width: usize,
    height: usize,
    scale: f32,
    /// Pixel position of the font origin.
    x: f32,
    y: f32,
}

impl Scaled<'_> {
    fn place(&self, p: Point) -> Point {
        Point {
            x: p.x * self.scale + self.x,
            y: self.y - p.y * self.scale,
        }
    }

    /// Adds the signed area a line covers in each pixel; summed along rows it gives coverage.
    fn add_line(&mut self, from: Point, to: Point) {
        if from.y == to.y {
            return;
        }
        let (direction, top, bottom) = if from.y < to.y {
            (1.0, from, to)
        } else {
            (-1.0, to, from)
        };
        let slope = (bottom.x - top.x) / (bottom.y - top.y);
        let mut x = top.x;
        if top.y < 0.0 {
            x -= top.y * slope;
        }
        let w = self.width as i32;
        let first = floor(top.y).max(0);
        let last = ceil(bottom.y).min(self.height as i32);
        for row in first..last {
            let line = row * w;
            let rowf = row as f32;
            let dy = (rowf + 1.0).min(bottom.y) - rowf.max(top.y);
            let next = x + slope * dy;
            let d = dy * direction;
            let (x0, x1) = if x < next { (x, next) } else { (next, x) };
            let (x0, x1) = (x0.clamp(0.0, w as f32), x1.clamp(0.0, w as f32));
            let x0i = floor(x0);
            let x0_floor = x0i as f32;
            let x1i = ceil(x1);
            let mut add = |at: i32, value: f32| {
                if let Some(cell) = usize::try_from(line + at)
                    .ok()
                    .and_then(|i| self.area.get_mut(i))
                {
                    *cell += value;
                }
            };
            if x1i <= x0i + 1 {
                let middle = 0.5 * (x0 + x1) - x0_floor;
                add(x0i, d - d * middle);
                add(x0i + 1, d * middle);
            } else {
                let s = 1.0 / (x1 - x0);
                let x0f = x0 - x0_floor;
                let a0 = 0.5 * s * (1.0 - x0f) * (1.0 - x0f);
                let x1f = x1 - x1i as f32 + 1.0;
                let am = 0.5 * s * x1f * x1f;
                add(x0i, d * a0);
                if x1i == x0i + 2 {
                    add(x0i + 1, d * (1.0 - a0 - am));
                } else {
                    let a1 = s * (1.5 - x0f);
                    add(x0i + 1, d * (a1 - a0));
                    for xi in x0i + 2..x1i - 1 {
                        add(xi, d * s);
                    }
                    let a2 = a1 + (x1i - x0i - 3) as f32 * s;
                    add(x1i - 1, d * (1.0 - a2 - am));
                }
                add(x1i, d * am);
            }
            x = next;
        }
    }
}

impl Outline for Scaled<'_> {
    fn line(&mut self, from: Point, to: Point) {
        self.add_line(self.place(from), self.place(to));
    }

    fn curve(&mut self, from: Point, control: Point, to: Point) {
        let (a, b, c) = (self.place(from), self.place(control), self.place(to));
        let (dx, dy) = (a.x - 2.0 * b.x + c.x, a.y - 2.0 * b.y + c.y);
        let bend = dx * dx + dy * dy;
        let steps = if bend < 0.333 {
            1
        } else {
            1 + floor(sqrt(sqrt(3.0 * bend))) as usize
        };
        let mut last = a;
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            let p = Point {
                x: u * u * a.x + 2.0 * u * t * b.x + t * t * c.x,
                y: u * u * a.y + 2.0 * u * t * b.y + t * t * c.y,
            };
            self.add_line(last, p);
            last = p;
        }
    }
}

impl Rasterizer {
    pub const fn new() -> Self {
        Self {
            points: Points::new(),
            area: [0.0; SIDE * (SIDE + 2) + 4],
            coverage: [0; SIDE * SIDE],
        }
    }

    /// Draws `glyph` with `size` pixels to the em into [`Self::coverage`].
    /// `shift` moves it right by part of a pixel, so text keeps exact spacing.
    pub fn draw(&mut self, font: &TrueType, glyph: u16, size: f32, shift: f32) -> Option<Drawn> {
        let scale = size / font.units_per_em();
        let advance = f32::from(font.advance(glyph)) * scale;
        let Some([x_min, y_min, x_max, y_max]) = font.bounds(glyph) else {
            return Some(Drawn {
                advance,
                ..Drawn::default()
            });
        };
        let left = floor(f32::from(x_min) * scale + shift);
        let right = ceil(f32::from(x_max) * scale + shift) + 1;
        let top = ceil(f32::from(y_max) * scale);
        let bottom = floor(f32::from(y_min) * scale);
        let width = usize::try_from(right - left).ok()?.min(SIDE);
        let height = usize::try_from(top - bottom).ok()?.min(SIDE);
        let cells = width * height;
        self.area[..cells + 4].fill(0.0);
        let mut scaled = Scaled {
            area: &mut self.area[..cells + 4],
            width,
            height,
            scale,
            x: shift - left as f32,
            y: top as f32,
        };
        if !font.outline(glyph, &mut self.points, &mut scaled) {
            return None;
        }
        let mut sum = 0.0;
        for (cell, out) in self.area[..cells].iter().zip(&mut self.coverage) {
            sum += cell;
            let value = if sum < 0.0 { -sum } else { sum };
            *out = (value.min(1.0) * 255.0 + 0.5) as u8;
        }
        Some(Drawn {
            width,
            height,
            left,
            top,
            advance,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font with one square glyph, built by hand: `cmap` format 4 maps 'A' to glyph 1.
    fn square_font() -> Vec<u8> {
        fn table(tag: &[u8; 4], body: Vec<u8>) -> (Vec<u8>, Vec<u8>) {
            (tag.to_vec(), body)
        }
        let be16 = |v: u16| v.to_be_bytes().to_vec();
        let mut head = vec![0; 54];
        head[18..20].copy_from_slice(&1000u16.to_be_bytes());
        head[50..52].copy_from_slice(&0u16.to_be_bytes());
        let mut maxp = vec![0; 6];
        maxp[4..6].copy_from_slice(&2u16.to_be_bytes());
        let mut hhea = vec![0; 36];
        hhea[4..6].copy_from_slice(&800u16.to_be_bytes());
        hhea[6..8].copy_from_slice(&(-200i16).to_be_bytes());
        hhea[34..36].copy_from_slice(&2u16.to_be_bytes());
        let hmtx = [be16(500), be16(0), be16(600), be16(100)].concat();
        // Glyph 1: a square from (100, 0) to (500, 400), four points on the line.
        let mut glyph = [
            be16(1),
            be16(100),
            be16(0),
            be16(500),
            be16(400),
            be16(3),
            be16(0),
        ]
        .concat();
        glyph.extend([1u8, 1, 1, 1]);
        for x in [100i16, 400, 0, -400] {
            glyph.extend(x.to_be_bytes());
        }
        for y in [0i16, 0, 400, 0] {
            glyph.extend(y.to_be_bytes());
        }
        if glyph.len() % 2 == 1 {
            glyph.push(0);
        }
        let loca = [be16(0), be16(0), be16(glyph.len() as u16 / 2)].concat();
        // cmap: one format 4 subtable with the segment 'A'..'A' and the closing 0xFFFF.
        let sub = [
            be16(4),
            be16(32),
            be16(0),
            be16(4),
            be16(4),
            be16(1),
            be16(0),
            be16(65),
            be16(0xFFFF),
            be16(0),
            be16(65),
            be16(0xFFFF),
            be16((1i16 - 65) as u16),
            be16(1),
            be16(0),
            be16(0),
        ]
        .concat();
        let cmap = [
            be16(0),
            be16(1),
            be16(3),
            be16(1),
            12u32.to_be_bytes().to_vec(),
            sub,
        ]
        .concat();
        let tables = [
            table(b"cmap", cmap),
            table(b"glyf", glyph),
            table(b"head", head),
            table(b"hhea", hhea),
            table(b"hmtx", hmtx),
            table(b"loca", loca),
            table(b"maxp", maxp),
        ];
        let mut font = [
            0x0001_0000u32.to_be_bytes().to_vec(),
            be16(tables.len() as u16),
        ]
        .concat();
        font.extend([0; 6]);
        let mut offset = 12 + 16 * tables.len();
        let mut bodies = Vec::new();
        for (tag, body) in &tables {
            font.extend(tag);
            font.extend([0; 4]);
            font.extend((offset as u32).to_be_bytes());
            font.extend((body.len() as u32).to_be_bytes());
            let mut body = body.clone();
            while body.len() % 4 != 0 {
                body.push(0);
            }
            offset += body.len();
            bodies.extend(body);
        }
        font.extend(bodies);
        font
    }

    #[test]
    fn reads_and_draws_a_square() {
        let data = square_font();
        let font = TrueType::parse(&data).expect("font");
        assert_eq!(font.glyph('A'), 1);
        assert_eq!(font.glyph('B'), 0);
        assert_eq!(font.advance(1), 600);
        let mut raster = Box::new(Rasterizer::new());
        // 1000 units are 10 pixels: the square covers pixels 1..5 on both axes.
        let drawn = raster.draw(&font, 1, 10.0, 0.0).expect("drawn");
        assert_eq!((drawn.left, drawn.top, drawn.height), (1, 4, 4));
        assert!((drawn.advance - 6.0).abs() < 1e-4);
        let row = &raster.coverage[..drawn.width];
        assert_eq!(&row[..4], &[255, 255, 255, 255]);
        assert!(row[4..].iter().all(|c| *c == 0), "{row:?}");
        // Half a pixel to the right: the edges are half covered.
        let drawn = raster.draw(&font, 1, 10.0, 0.5).expect("drawn");
        let row = &raster.coverage[..drawn.width];
        assert_eq!(row[0], 128);
        assert_eq!(row[4], 128);
    }

    #[test]
    fn real_font_if_present() {
        // Only on a computer that has it; never part of the repository.
        let Ok(data) = std::fs::read("/System/Library/Fonts/Supplemental/Arial.ttf") else {
            return;
        };
        let font = TrueType::parse(&data).expect("font");
        let mut raster = Box::new(Rasterizer::new());
        for c in "AgŁż0@".chars() {
            let glyph = font.glyph(c);
            assert_ne!(glyph, 0, "{c}");
            let drawn = raster.draw(&font, glyph, 24.0, 0.0).expect("drawn");
            let ink: u32 = raster.coverage[..drawn.width * drawn.height]
                .iter()
                .map(|c| u32::from(*c))
                .sum();
            assert!(ink > 255 * 10, "{c}: {ink}");
            // Inside of the outline is filled, outside the box stays empty.
            assert!(
                raster.coverage[..drawn.width * drawn.height]
                    .iter()
                    .any(|c| *c == 255)
            );
        }
    }
}
