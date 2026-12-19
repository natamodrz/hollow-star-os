//! Windows that appear and vanish: a picture is drawn smaller, tilted and transparent.

use crate::{Canvas, Rect, lerp_color};

/// How a picture is shown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// Where its middle is on the screen, and its size there without the tilt.
    pub area: Rect,
    /// How far the upper edge leans back: 1 is a quarter of a turn, and 0 is upright.
    pub tilt: f32,
    pub alpha: u8,
}

impl Pose {
    /// Everything that it can cover. The lower edge comes closer and gets wider.
    pub fn bounds(&self) -> Rect {
        let more = if self.tilt == 0.0 {
            0
        } else {
            self.area.w.max(self.area.h) / 8
        };
        self.area.grow(more + 1)
    }

    /// Draws a picture of the size of `whole` with round corners. `pixels` only has the part
    /// `known` of it, in rows of that width. Both are places on the screen.
    pub fn draw(&self, canvas: &mut Canvas, pixels: &[u32], whole: Rect, known: Rect, radius: i32) {
        if whole.is_empty() || known.is_empty() || self.area.is_empty() || self.alpha == 0 {
            return;
        }
        let Some(pixels) = pixels.get(..(known.w * known.h) as usize) else {
            return;
        };
        #[cfg(target_os = "none")]
        if crate::host::pose(self, canvas, pixels, whole, known, radius) {
            return;
        }
        let (w, h) = (whole.w as f32, whole.h as f32);
        let scale = self.area.w as f32 / w;
        // Good enough for small angles.
        let sine = self.tilt * 1.57;
        let cosine = 1.0 - sine * sine / 2.0;
        // The eye is this far away.
        let eye = 2.0 * w.max(h) * scale;
        let (middle_x, middle_y) = (
            self.area.x as f32 + self.area.w as f32 / 2.0,
            self.area.y as f32 + self.area.h as f32 / 2.0,
        );
        let clip = canvas.clip();
        let visible = self.bounds().intersect(clip);
        let width = canvas.width();
        let target = canvas.pixels_mut();
        let first = (known.x - whole.x, known.y - whole.y);
        for y in visible.y..visible.y + visible.h {
            let down = y as f32 + 0.5 - middle_y;
            // Where this row is on the picture, from its middle.
            let row = down * eye / (eye * cosine + down * sine);
            let closer = eye / (eye - row * sine);
            let from_y = row / scale + h / 2.0;
            if !(from_y >= 0.0 && from_y < h) {
                continue;
            }
            let near = (from_y as i32).min(whole.h - 1 - from_y as i32);
            let inset = if near < radius {
                let up = (radius - near) as f32 - 0.5;
                let square = (radius * radius) as f32 - up * up;
                radius - (square.max(0.0) as u32).isqrt() as i32
            } else {
                0
            };
            // Columns of the picture that this row shows.
            let start = first.0.max(inset) as f32;
            let end = (first.0 + known.w).min(whole.w - inset) as f32;
            let step = scale * closer;
            let left = middle_x + (start - w / 2.0) * step;
            let right = middle_x + (end - w / 2.0) * step;
            let x0 = (left + 0.5).max(visible.x as f32) as i32;
            let x1 = (right + 0.5).clamp(0.0, (visible.x + visible.w) as f32) as i32;
            if x0 >= x1 {
                continue;
            }
            // In 1/65536 of a pixel of `pixels`.
            let fixed = |value: f32| (value * 65_536.0) as i64;
            let mut from_x =
                fixed((x0 as f32 + 0.5 - middle_x) / step + w / 2.0 - 0.5 - first.0 as f32);
            let next = fixed(1.0 / step);
            let last = i64::from(known.w - 1) << 16;
            let from_y =
                (fixed(from_y - 0.5 - first.1 as f32)).clamp(0, i64::from(known.h - 1) << 16);
            let line = |y: i64| {
                let start = y.min(i64::from(known.h) - 1) as usize * known.w as usize;
                &pixels[start..start + known.w as usize]
            };
            let (upper, lower) = (line(from_y >> 16), line((from_y >> 16) + 1));
            let part_y = (from_y >> 8 & 0xFF) as u8;
            let out = &mut target[(y * width + x0) as usize..(y * width + x1) as usize];
            for pixel in out {
                let at = from_x.clamp(0, last);
                let (i, part_x) = ((at >> 16) as usize, (at >> 8 & 0xFF) as u8);
                let j = (i + 1).min(known.w as usize - 1);
                let color = lerp_color(
                    lerp_color(upper[i], upper[j], part_x),
                    lerp_color(lower[i], lower[j], part_x),
                    part_y,
                );
                *pixel = lerp_color(*pixel, color, self.alpha);
                from_x += next;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec;

    const WHOLE: Rect = Rect::new(10, 8, 40, 30);

    fn picture() -> std::vec::Vec<u32> {
        (0..WHOLE.w * WHOLE.h)
            .map(|i| 0x10_0000 + i as u32)
            .collect()
    }

    #[test]
    fn upright_and_whole_is_the_picture() {
        let pixels = picture();
        let mut screen = vec![0; 64 * 48];
        let pose = Pose {
            area: WHOLE,
            tilt: 0.0,
            alpha: 255,
        };
        pose.draw(&mut Canvas::new(&mut screen, 64), &pixels, WHOLE, WHOLE, 0);
        for y in 0..48 {
            for x in 0..64 {
                let pixel = screen[(y * 64 + x) as usize];
                if WHOLE.contains(x, y) {
                    let from = (y - WHOLE.y) * WHOLE.w + x - WHOLE.x;
                    assert_eq!(pixel, pixels[from as usize], "{x} {y}");
                } else {
                    assert_eq!(pixel, 0, "{x} {y}");
                }
            }
        }
    }

    #[test]
    fn stays_inside_its_bounds() {
        let pixels = picture();
        let known = Rect::new(10, 12, 30, 26);
        for (w, tilt) in [(40, 0.15), (30, 0.2), (8, 0.1), (1, 0.0)] {
            for (x, y) in [(10, 8), (-20, -10), (50, 40)] {
                let pose = Pose {
                    area: Rect::new(x, y, w, (w * 3 / 4).max(1)),
                    tilt,
                    alpha: 200,
                };
                let mut screen = vec![0; 64 * 48];
                let mut canvas = Canvas::new(&mut screen, 64);
                let clip = Rect::new(3, 3, 58, 42);
                canvas.set_clip(clip);
                pose.draw(&mut canvas, &pixels, WHOLE, known, 9);
                let allowed = pose.bounds().intersect(clip);
                for (i, pixel) in screen.iter().enumerate() {
                    let (x, y) = (i as i32 % 64, i as i32 / 64);
                    assert!(allowed.contains(x, y) || *pixel == 0, "{x} {y}");
                }
            }
        }
    }

    #[test]
    fn the_upper_edge_leans_back() {
        let pixels = vec![0xFF_FFFF; (WHOLE.w * WHOLE.h) as usize];
        let mut screen = vec![0; 64 * 48];
        let pose = Pose {
            area: WHOLE,
            tilt: 0.3,
            alpha: 255,
        };
        pose.draw(&mut Canvas::new(&mut screen, 64), &pixels, WHOLE, WHOLE, 0);
        let widths = screen
            .chunks(64)
            .map(|row| row.iter().filter(|p| **p > 0).count());
        let widths: std::vec::Vec<_> = widths.filter(|width| *width > 0).collect();
        assert!(widths.is_sorted());
        assert!(widths.last() > widths.first());
        assert!((widths.len() as i32) < WHOLE.h);
    }
}
