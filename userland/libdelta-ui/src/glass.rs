//! Clear glass like the frame of the login screen: reflections on it and a bright rim.

use crate::aurora::{blend, sine};
use crate::canvas::corner;
use crate::{Canvas, Rect};

/// Sixteenths of a pixel.
pub const SUB: i32 = 16;

/// Distance of a point from the edge of a rounded rectangle, negative inside. The point and the
/// result are in sixteenths of a pixel.
pub fn distance(x: i32, y: i32, area: Rect, radius: i32) -> i32 {
    let [w, h, radius] = [area.w, area.h, radius].map(|v| v * SUB);
    let dx = (x - area.x * SUB - w / 2).abs() - w / 2 + radius;
    let dy = (y - area.y * SUB - h / 2).abs() - h / 2 + radius;
    let corner = (dx.max(0).pow(2) + dy.max(0).pow(2)) as u32;
    corner.isqrt() as i32 + dx.max(dy).min(0) - radius
}

/// How white the glass is at a point, of 256: brighter at the top, and where light falls across.
pub fn reflection(x: i32, y: i32, width: i32, height: i32) -> i32 {
    let third = (height / 3).max(1);
    let top = (third - y).max(0) * 256 / third;
    let slope = (x * 2 + y * 3) * 512 / width.max(1);
    let beam = (sine(slope - 60) + sine(slope * 5 / 2 + 400) / 3).max(0);
    46 + top * 58 / 256 + beam * (30 + top * 60 / 256) / 256
}

/// A key of clear glass on a panel: a little light in it, more in its upper half, and a thin rim.
/// `color` is what shines through it, and `part` of 255 how much.
pub fn tile(canvas: &mut Canvas, area: Rect, radius: i32, (color, part): (u32, u8)) {
    canvas.rounded(area, radius, color, part);
    let half = Rect::new(area.x + 1, area.y + 1, area.w - 2, area.h * 45 / 100);
    canvas.rounded_parts(half, [radius - 1, radius / 2], 0x00FF_FFFF, 26);
    let light = Rect::new(area.x + radius, area.y + 1, area.w - 2 * radius, 1);
    canvas.tint(light, 0x00FF_FFFF, 90);
}

/// Puts reflections over what is in `area`. `part` of 256 is how strong they are.
pub fn shine(canvas: &mut Canvas, area: Rect, radius: i32, part: i32) {
    let visible = area.intersect(canvas.clip());
    let width = canvas.width();
    let pixels = canvas.pixels_mut();
    for y in visible.y..visible.y + visible.h {
        let down = (y - area.y).min(area.y + area.h - 1 - y);
        for x in visible.x..visible.x + visible.w {
            let mut white = reflection(x - area.x, y - area.y, area.w, area.h) * part / 256;
            if down < radius {
                let across = (x - area.x).min(area.x + area.w - 1 - x);
                white = white * i32::from(corner(across, down, radius)) / 255;
            }
            let pixel = &mut pixels[(y * width + x) as usize];
            *pixel = blend(*pixel, 0x00F4_EEFF, white.clamp(0, 256) as u32);
        }
    }
}

/// Draws the edge of the glass: a dark line outside and a bright one inside of it.
pub fn rim(canvas: &mut Canvas, area: Rect, radius: i32) {
    let visible = area.intersect(canvas.clip());
    let width = canvas.width();
    let pixels = canvas.pixels_mut();
    for y in visible.y..visible.y + visible.h {
        let near = (y - area.y).min(area.y + area.h - 1 - y) <= radius.max(3);
        let mut x = visible.x;
        while x < visible.x + visible.w {
            // Nothing to do between the sides.
            if !near && x >= area.x + 3 && x < area.x + area.w - 3 {
                x = area.x + area.w - 3;
                continue;
            }
            let outer = distance(x * SUB + SUB / 2, y * SUB + SUB / 2, area, radius);
            let ring = |at: i32| (256 - (outer - at).abs() * 256 / SUB).max(0);
            let pixel = &mut pixels[(y * width + x) as usize];
            for (color, alpha) in [
                (0x0018_0C50, ring(-SUB / 2) * 190),
                (0x00FF_FFFF, ring(-SUB * 3 / 2) * 170),
                (0x00FF_FFFF, ring(-SUB * 5 / 2) * 46),
            ] {
                *pixel = blend(*pixel, color, (alpha / 256) as u32);
            }
            x += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_stays_inside_the_clip() {
        let mut pixels = [0; 60 * 40];
        let mut canvas = Canvas::new(&mut pixels, 60);
        let clip = Rect::new(10, 8, 30, 20);
        canvas.set_clip(clip);
        for area in [
            Rect::new(-20, -20, 200, 200),
            Rect::new(12, 10, 20, 12),
            Rect::new(0, 0, 3, 2),
            Rect::new(0, 0, 0, 0),
        ] {
            shine(&mut canvas, area, 9, 256);
            rim(&mut canvas, area, 9);
        }
        assert!(pixels.iter().any(|pixel| *pixel != 0));
        for (i, pixel) in pixels.iter().enumerate() {
            let (x, y) = ((i % 60) as i32, (i / 60) as i32);
            assert!(clip.contains(x, y) || *pixel == 0, "{x} {y}");
        }
    }
}
