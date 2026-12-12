//! Soft shadows of windows, menus and the pointer.

use crate::canvas::corner;
use crate::{Canvas, Rect};

/// How a shadow looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shadow {
    /// How far it goes in all directions, at most [`MAX_REACH`].
    pub reach: i32,
    /// How much lower than its object it is.
    pub down: i32,
    /// How dark it is, of 255.
    pub strength: u8,
}

pub const MAX_REACH: i32 = 24;

/// Below menus and panels.
pub const MENU: Shadow = Shadow {
    reach: 12,
    down: 4,
    strength: 120,
};

impl Shadow {
    /// Everything that the shadow of `area` covers.
    pub fn area(&self, area: Rect) -> Rect {
        if area.is_empty() {
            return area;
        }
        let Rect { x, y, w, h } = area.grow(self.reach);
        Rect::new(x, y, w, h + self.down)
    }

    /// Draws the shadow around `area`, which has round corners. Nothing is drawn below the area
    /// itself, which may be of glass.
    pub fn draw(&self, canvas: &mut Canvas, area: Rect, radius: i32) {
        if area.is_empty() || self.strength == 0 {
            return;
        }
        let reach = self.reach.clamp(1, MAX_REACH);
        // Part of the light that is gone at a distance from the edge, from far inside to outside.
        let mut fall = [0; 2 * MAX_REACH as usize + 1];
        for (i, part) in (0..=2 * reach).zip(&mut fall) {
            let t = (2 * reach - i) * 256 / (2 * reach);
            *part = (t * t * (768 - 2 * t)) >> 16;
        }
        let dark = |outside: i32| match outside + reach {
            ..0 => 256,
            at if at > 2 * reach => 0,
            at => fall[at as usize],
        };
        let shadow = Rect::new(area.x, area.y + self.down, area.w, area.h);
        let (right, bottom) = (area.x + area.w, area.y + area.h);
        let visible = self.area(area).intersect(canvas.clip());
        let width = canvas.width();
        let pixels = canvas.pixels_mut();
        for y in visible.y..visible.y + visible.h {
            let outside = (shadow.y - y).max(y - (shadow.y + shadow.h - 1));
            let row = dark(outside) * i32::from(self.strength);
            if row == 0 {
                continue;
            }
            // Rows next to the area, and how close they are to its upper or lower edge.
            let near = (y - area.y).min(bottom - 1 - y);
            let skip = if near >= 0 {
                let round = if near < radius { radius } else { 0 };
                area.x + round..right - round
            } else {
                right..right
            };
            let mut x = visible.x;
            while x < visible.x + visible.w {
                if skip.contains(&x) {
                    x = skip.end;
                    continue;
                }
                let outside = (shadow.x - x).max(x - (shadow.x + shadow.w - 1));
                let mut part = (row * dark(outside)) >> 8;
                if near >= 0 && near < radius && x >= area.x && x < right {
                    let side = (x - area.x).min(right - 1 - x);
                    part = part * (255 - i32::from(corner(side, near, radius))) / 255;
                }
                // `part` is between 0 and 255 * 256 / 256.
                let light = 256 - (part >> 8) as u32;
                let pixel = &mut pixels[(y * width + x) as usize];
                let red_blue = (((*pixel & 0xFF_00FF) * light) >> 8) & 0xFF_00FF;
                let green = (((*pixel & 0xFF00) * light) >> 8) & 0xFF00;
                *pixel = red_blue | green;
                x += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec;

    #[test]
    fn is_outside_and_gets_lighter() {
        const SIZE: i32 = 80;
        let mut pixels = vec![0xFF_FFFF; (SIZE * SIZE) as usize];
        let area = Rect::new(24, 20, 30, 30);
        MENU.draw(&mut Canvas::new(&mut pixels, SIZE as usize), area, 6);
        let at = |x: i32, y: i32| pixels[(y * SIZE + x) as usize] & 0xFF;
        // The inside and everything far away stay as they were.
        assert_eq!((at(39, 35), at(24, 35), at(53, 35)), (0xFF, 0xFF, 0xFF));
        for y in 0..SIZE {
            for x in 0..SIZE {
                assert!(
                    MENU.area(area).contains(x, y) || at(x, y) == 0xFF,
                    "{x} {y}"
                );
            }
        }
        // Darkest at the edge, and darker below than above.
        assert!(at(39, 50) < 200);
        assert!((50..62).all(|y| at(39, y) <= at(39, y + 1)));
        assert!(at(39, 50) < at(39, 19));
        // Below a round corner.
        assert!(at(24, 49) < 0xFF);
    }

    #[test]
    fn stays_inside_the_clip() {
        let mut pixels = vec![9; 40 * 40];
        let mut canvas = Canvas::new(&mut pixels, 40);
        canvas.set_clip(Rect::new(5, 5, 10, 10));
        for area in [
            Rect::new(-50, -50, 60, 60),
            Rect::new(8, 8, 2, 2),
            Rect::new(0, 0, 0, 0),
            Rect::new(12, 12, 500, 3),
        ] {
            MENU.draw(&mut canvas, area, 8);
        }
        let clip = Rect::new(5, 5, 10, 10);
        for (i, pixel) in pixels.iter().enumerate() {
            let inside = clip.contains(i as i32 % 40, i as i32 / 40);
            assert!(inside || *pixel == 9);
        }
    }
}
