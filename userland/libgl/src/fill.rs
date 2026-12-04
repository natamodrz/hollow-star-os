//! Cuts triangles off at the edges of the picture and fills them.

use crate::matrix::Fixed;
use crate::{CULL_FACE, DEPTH_TEST, Texture};

/// Parts of a pixel.
const PART: i64 = 16;
/// Pixels between two exact places in a texture.
const STEP: i32 = 16;
/// A triangle gets one more corner at each of the six sides at most.
const MOST: usize = 9;

/// Place (x, y, z, w), color and place in the texture.
#[derive(Debug, Clone, Copy, Default)]
pub struct Corner([Fixed; 9]);

impl Corner {
    pub fn new(place: [Fixed; 4], color: [Fixed; 3], texture: [Fixed; 2]) -> Self {
        let ([x, y, z, w], [r, g, b], [u, v]) = (place, color, texture);
        Self([x, y, z, w, r, g, b, u, v])
    }

    /// How far it is inside of one of the six sides of what can be seen.
    fn inside(&self, side: usize) -> i64 {
        let part = i64::from(self.0[side / 2]);
        i64::from(self.0[3]) + if side.is_multiple_of(2) { part } else { -part }
    }

    fn between(&self, other: &Self, side: usize) -> Self {
        let (a, b) = (self.inside(side), other.inside(side));
        let part = (a << 28) / (a - b);
        Self(core::array::from_fn(|i| {
            let (a, b) = (i64::from(self.0[i]), i64::from(other.0[i]));
            (a + (((b - a) * part) >> 28)) as Fixed
        }))
    }
}

/// Point of the picture, with everything that changes evenly between such points: depth, color,
/// 1 / w, and the place in the texture / w.
#[derive(Clone, Copy)]
struct Pixel {
    x: i64,
    y: i64,
    values: [i64; 7],
}

pub struct Target<'a> {
    pub color: &'a mut [u32],
    pub depth: &'a mut [u32],
    pub width: i32,
    pub height: i32,
}

impl Target<'_> {
    pub fn triangle(&mut self, corners: &[Corner; 3], modes: u32, texture: Option<Texture>) {
        let mut polygon = [Corner::default(); MOST];
        polygon[..3].copy_from_slice(corners);
        let mut count = 3;
        for side in 0..6 {
            let old = polygon;
            let outside = old[..count].iter().filter(|c| c.inside(side) < 0).count();
            if outside == 0 {
                continue;
            }
            let len = core::mem::take(&mut count);
            for (i, corner) in old[..len].iter().enumerate() {
                let next = &old[(i + 1) % len];
                let inside = [corner, next].map(|c| c.inside(side) >= 0);
                let cut = || corner.between(next, side);
                let new = [
                    inside[0].then_some(*corner),
                    (inside[0] != inside[1]).then(cut),
                ];
                for new in new.into_iter().flatten() {
                    if let Some(place) = polygon.get_mut(count) {
                        *place = new;
                        count += 1;
                    }
                }
            }
        }
        if count < 3 {
            return;
        }
        let nearest = polygon[..count].iter().map(|c| c.0[3]).min().unwrap_or(0);
        // Everything is at the eye.
        if nearest <= 0 {
            return;
        }
        let pixels: [Pixel; MOST] = core::array::from_fn(|i| match i < count {
            true => self.pixel(&polygon[i], nearest.into()),
            false => Pixel {
                x: 0,
                y: 0,
                values: [0; 7],
            },
        });
        for i in 2..count {
            self.fill([pixels[0], pixels[i - 1], pixels[i]], modes, texture);
        }
    }

    fn pixel(&self, corner: &Corner, nearest: i64) -> Pixel {
        let [x, y, z, w, r, g, b, u, v] = corner.0.map(i64::from);
        let (width, height) = (i64::from(self.width), i64::from(self.height));
        let near = (nearest << 24) / w;
        // Small mistakes must not carry a color over its limits.
        let color = |part: i64| part - (part >> 10) + 4096;
        Pixel {
            x: (x + w) * width * PART / (2 * w),
            y: (w - y) * height * PART / (2 * w),
            values: [
                (((z + w) << 29) / w).clamp(0, (1 << 30) - 1),
                color(r),
                color(g),
                color(b),
                near,
                (u * near) >> 8,
                (v * near) >> 8,
            ],
        }
    }

    fn fill(&mut self, mut p: [Pixel; 3], modes: u32, texture: Option<Texture>) {
        let [a, b, c] = p;
        let area = (b.x - a.x) * (c.y - a.y) - (c.x - a.x) * (b.y - a.y);
        if area == 0 || (modes & CULL_FACE != 0 && area > 0) {
            return;
        }
        let slope = |i: usize, over: fn(&Pixel) -> i64| {
            let (first, second) = (b.values[i] - a.values[i], c.values[i] - a.values[i]);
            (first * (over(&c) - over(&a)) - second * (over(&b) - over(&a))) * PART / area
        };
        let across: [i64; 7] = core::array::from_fn(|i| slope(i, |p| p.y));
        let down: [i64; 7] = core::array::from_fn(|i| -slope(i, |p| p.x));

        p.sort_unstable_by_key(|p| (p.y, p.x));
        let [top, middle, bottom] = p;
        // Triangles with a common edge see the same numbers there, so nothing is between them.
        let edge = |from: Pixel, to: Pixel| {
            let slope = ((to.x - from.x) << 16) / (to.y - from.y).max(1);
            move |y: i64| (from.x << 16) + slope * (y - from.y)
        };
        let (long, upper, lower) = (edge(top, bottom), edge(top, middle), edge(middle, bottom));
        // First pixel whose middle is not before a position.
        let first = |position: i64| (position + PART / 2 - 1).div_euclid(PART);
        let rows = first(top.y).max(0)..first(bottom.y).min(self.height.into());
        for row in rows {
            let y = row * PART + PART / 2;
            let short = if y < middle.y { upper(y) } else { lower(y) };
            let ends = [long(y).min(short), long(y).max(short)];
            let [start, end] = ends.map(|x| first((x + 0xFFFF) >> 16) as i32);
            let (start, end) = (start.max(0), end.min(self.width));
            if start >= end {
                continue;
            }
            let (dx, dy) = (i64::from(start) * PART + PART / 2 - a.x, y - a.y);
            let values =
                core::array::from_fn(|i| a.values[i] + (across[i] * dx + down[i] * dy) / PART);
            let places = (row as i32 * self.width + start) as usize..;
            let length = (end - start) as usize;
            let line = Line {
                color: &mut self.color[places.clone()][..length],
                depth: &mut self.depth[places][..length],
                values,
                across: &across,
                test: modes & DEPTH_TEST != 0,
            };
            match texture {
                Some(texture) => line.textured(texture),
                None => line.plain(),
            }
        }
    }
}

/// Part of one row.
struct Line<'a> {
    color: &'a mut [u32],
    depth: &'a mut [u32],
    values: [i64; 7],
    across: &'a [i64; 7],
    test: bool,
}

impl Line<'_> {
    /// Calls `color` with the red, green and blue of every pixel that can be seen.
    fn each(self, mut color: impl FnMut(usize, [u32; 3]) -> u32) {
        let [mut z, mut r, mut g, mut b] = [0, 1, 2, 3].map(|i| self.values[i] as u32);
        let [dz, dr, dg, db] = [0, 1, 2, 3].map(|i| self.across[i] as u32);
        for (i, (pixel, depth)) in self.color.iter_mut().zip(self.depth).enumerate() {
            if !self.test || z < *depth {
                *depth = z;
                *pixel = color(i, [r, g, b].map(|part| part >> 16 & 255));
            }
            z = z.wrapping_add(dz);
            r = r.wrapping_add(dr);
            g = g.wrapping_add(dg);
            b = b.wrapping_add(db);
        }
    }

    fn plain(self) {
        self.each(|_, [r, g, b]| r << 16 | g << 8 | b);
    }

    fn textured(self, texture: Texture) {
        let (values, across) = (self.values, self.across);
        // Place in the texture, with 8 bits behind the point.
        let place = |x: i32| {
            let [near, u, v] = [4, 5, 6].map(|i| values[i] + across[i] * i64::from(x));
            [u, v].map(|part| (((part << 8) / near.max(1)) << texture.bits >> 8) as i32)
        };
        let mut next = place(0);
        let (mut part, mut from, mut step) = (usize::MAX, next, [0; 2]);
        self.each(|i, light| {
            let (i, rest) = (i / STEP as usize, (i % STEP as usize) as i32);
            if i != part {
                from = if i == part.wrapping_add(1) {
                    next
                } else {
                    place(i as i32 * STEP)
                };
                part = i;
                next = place((i as i32 + 1) * STEP);
                step = [0, 1].map(|axis| next[axis] - from[axis]);
            }
            let [u, v] = [0, 1].map(|axis| from[axis] + step[axis] * rest / STEP);
            let color = texture.color(u, v);
            [16, 8, 0].iter().zip(light).fold(0, |all, (shift, light)| {
                all | (((color >> shift & 255) * (light + 1)) >> 8) << shift
            })
        });
    }
}

impl Texture<'_> {
    /// Mixes the four nearest pixels.
    fn color(&self, u: i32, v: i32) -> u32 {
        let (u, v) = (u - 128, v - 128);
        let mask = (1 << self.bits) - 1;
        let (x, y) = (u >> 8 & mask, v >> 8 & mask);
        let pixel = |x: i32, y: i32| self.pixels[((y & mask) << self.bits | x & mask) as usize];
        let mix = |a: u32, b: u32, part: u32| {
            let two = |mask: u32| ((a & mask) * (32 - part) + (b & mask) * part) >> 5 & mask;
            two(0xFF_00FF) | two(0x00_FF00)
        };
        let (right, down) = ((u & 255) as u32 >> 3, (v & 255) as u32 >> 3);
        let upper = mix(pixel(x, y), pixel(x + 1, y), right);
        let lower = mix(pixel(x, y + 1), pixel(x + 1, y + 1), right);
        mix(upper, lower, down)
    }
}
