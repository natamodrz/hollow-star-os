//! The Aurora: violet curtains of light above a bright horizon, and rays in front of them. It is
//! behind the login screen, where the rays slowly sway, and a wallpaper. Everything is computed with integers, with smooth
//! edges (each edge covers parts of two pixels) and dithering, so that no steps show.

use crate::{Canvas, Rect};

/// Sine of `angle` (1024 for a whole circle) times 256.
pub fn sine(angle: i32) -> i32 {
    let angle = angle.rem_euclid(1024);
    let (half, sign) = if angle < 512 {
        (angle, 1)
    } else {
        (angle - 512, -1)
    };
    // Bhaskara's approximation on the half circle 0..512.
    let product = half * (512 - half);
    sign * 256 * 4 * product / (5 * 512 * 512 / 4 - product)
}

/// Mixes `color` into `pixel`; `alpha` 256 gives `color`.
#[inline(always)]
pub fn blend(pixel: u32, color: u32, alpha: u32) -> u32 {
    let keep = 256 - alpha;
    let rb = ((pixel & 0x00FF_00FF) * keep + (color & 0x00FF_00FF) * alpha) >> 8;
    let g = ((pixel & 0x0000_FF00) * keep + (color & 0x0000_FF00) * alpha) >> 8;
    (rb & 0x00FF_00FF) | (g & 0x0000_FF00)
}

/// Thresholds of a 4 x 4 ordered dither, 0..16.
const BAYER: [[i32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// A curtain of light: its middle and how far it reaches (thousandths of the width), and the light
/// it adds (strength per channel).
const CURTAINS: [(i32, i32, [i32; 3]); 7] = [
    (40, 170, [52, 74, 70]),
    (210, 110, [30, 20, 34]),
    (330, 90, [62, 10, 26]),
    (470, 130, [58, 34, 74]),
    (640, 110, [34, 52, 64]),
    (800, 120, [66, 12, 30]),
    (960, 170, [100, 14, 10]),
];

/// Row of the horizon in the middle of the screen. It is a little lower at both sides.
pub fn horizon(height: i32) -> i32 {
    height * 73 / 100
}

/// The horizon in this column, in sixteenths of a pixel.
fn horizon_at(x: i32, width: i32, height: i32) -> i32 {
    let side = (2 * x - width) * 1024 / width.max(1);
    horizon(height) * 16 + side * side / 1024 * (height * 16 / 50) / 1024
}

/// Light of the curtains in this column: with fine folds, and as the floor reflects it.
fn curtains(x: i32, width: i32) -> [[i32; 3]; 2] {
    let mut light = [0; 3];
    for (middle, reach, color) in CURTAINS {
        let distance = (x * 1000 / width - middle).abs() * 256 / reach;
        if distance < 256 {
            let near = 256 - distance;
            let soft = near * near / 256 * (768 - 2 * near) / 256;
            for c in 0..3 {
                light[c] += color[c] * soft / 256;
            }
        }
    }
    let place = x * 1024 / width;
    let folds = 256 + (sine(place * 5 + 90) + sine(place * 11) + sine(place * 23)) / 9;
    [light.map(|light| light * folds / 256), light]
}

/// Paints the still part: the curtains, the horizon and the dark floor that reflects them.
pub fn paint(canvas: &mut Canvas, area: Rect) {
    // Colors at the top, above the horizon, below it and at the bottom.
    const TOP: [i32; 3] = [30, 16, 138];
    const LOW: [i32; 3] = [84, 56, 178];
    const FLOOR: [i32; 3] = [40, 24, 132];
    const BOTTOM: [i32; 3] = [14, 8, 78];
    let visible = area.intersect(canvas.clip());
    let (width, height) = (area.w, area.h);
    let row = canvas.width();
    let pixels = canvas.pixels_mut();
    // The light of a column is the same in all rows.
    for x in visible.x - area.x..visible.x - area.x + visible.w {
        let line = horizon_at(x, width, height);
        let light = curtains(x, width);
        for y in visible.y - area.y..visible.y - area.y + visible.h {
            let edge = (line / 16).max(1);
            let away = (y * 16 + 8 - line).abs();
            // In 1/256 of a level, for the dither.
            let mut color = [0; 3];
            if y < edge {
                let down = y * 256 / edge;
                for c in 0..3 {
                    let curtain = light[0][c] * (70 + down * 186 / 256);
                    color[c] = TOP[c] * 256 + (LOW[c] - TOP[c]) * down * down / 256 + curtain;
                }
            } else {
                let down = (y - edge) * 256 / (height - edge).max(1);
                let mirror = (256 - down) * (256 - down) / 256;
                for c in 0..3 {
                    color[c] = FLOOR[c] * 256
                        + (BOTTOM[c] - FLOOR[c]) * down
                        + light[1][c] * mirror * 5 / 8;
                }
            }
            // The horizon shines, more upwards than on the floor.
            let reach = if y < edge { height / 7 } else { height / 16 };
            let distance = away * 16 / reach.max(1);
            if distance < 256 {
                let near = 256 - distance;
                let glow = near * near / 256 * near / 256;
                for (c, strength) in [110, 84, 70].into_iter().enumerate() {
                    color[c] += strength * glow;
                }
            }
            let bright = (44 - away).max(0);
            for value in &mut color {
                *value += bright * 30 * 16;
            }
            let threshold = BAYER[(y & 3) as usize][(x & 3) as usize] * 16;
            let channel = |value: i32| ((value + threshold) >> 8).clamp(0, 255) as u32;
            pixels[((area.y + y) * row + area.x + x) as usize] =
                channel(color[0]) << 16 | channel(color[1]) << 8 | channel(color[2]);
        }
    }
}

/// A ray of light with one sharp side: where it is at the top and at the horizon (thousandths of
/// the width), how far it bends and sways, how wide it is, how fast it moves and from where, its
/// color and its strength. A negative width puts the soft side on the left.
struct Ray {
    top: i32,
    foot: i32,
    bend: i32,
    sway: i32,
    wide: i32,
    speed: i32,
    start: i32,
    color: u32,
    strength: i32,
}

const RAYS: [Ray; 8] = [
    ray([-30, 130, -24, 34], 110, [5, 0], 0x0058_B4FF, 230),
    ray([160, 96, 18, 30], -90, [-4, 300], 0x0088_D8FF, 220),
    ray([70, 160, 30, 46], 60, [3, 620], 0x00B0_A0FF, 150),
    ray([350, 290, -30, 60], 120, [-2, 100], 0x00D0_90FF, 80),
    ray([640, 700, 30, 60], -120, [2, 500], 0x0090_A8FF, 80),
    ray([800, 890, 26, 36], -105, [-5, 800], 0x0060_BCFF, 225),
    ray([1030, 868, 20, 34], 95, [4, 420], 0x0090_DCFF, 220),
    ray([930, 840, -34, 46], -64, [-3, 960], 0x00FF_A0E8, 140),
];

const fn ray(
    [top, foot, bend, sway]: [i32; 4],
    wide: i32,
    [speed, start]: [i32; 2],
    color: u32,
    strength: i32,
) -> Ray {
    Ray {
        top,
        foot,
        bend,
        sway,
        wide,
        speed,
        start,
        color,
        strength,
    }
}

/// Draws the rays at time `ms`, and the light that wanders along the horizon.
pub fn rays(canvas: &mut Canvas, area: Rect, ms: u64) {
    let visible = area.intersect(canvas.clip());
    let (left, right) = (visible.x - area.x, visible.x - area.x + visible.w);
    let (above, below) = (visible.y - area.y, visible.y - area.y + visible.h);
    let (width, height, row) = (area.w, area.h, canvas.width());
    let pixels = canvas.pixels_mut();
    let place = |x: i32, y: i32| ((area.y + y) * row + area.x + x) as usize;
    // Sixteenths of a pixel, and half the width of the sharp side.
    const SUB: i32 = 16;
    const EDGE: i32 = 26;
    // A whole circle of the slowest movement takes about two minutes.
    let time = (ms / 60 % (1024 * 64)) as i32;
    let part = |value: i32| value * width / 1000 * SUB;
    for ray in &RAYS {
        let angle = time * ray.speed / 2 + ray.start;
        let top = part(ray.top) + sine(angle) * part(ray.sway) / 256;
        let foot = part(ray.foot) + sine(angle / 2 + 256) * part(ray.sway) / 1024;
        // It ends in the bright line.
        let bottom = horizon_at(foot / SUB, width, height) / 16;
        let bend = part(ray.bend) * (320 + sine(angle + 200)) / 448;
        let side = ray.wide.signum();
        let strength = ray.strength * (224 + sine(angle * 2) / 8) / 256;
        for y in above..bottom.min(below) {
            let down = y * 256 / bottom.max(1);
            let middle = (top * (256 - down) + foot * down) / 256 + sine(down * 2) * bend / 256;
            let wide = (part(ray.wide.abs()) * (300 - down) / 256).max(SUB);
            let light = strength * (110 + down * 146 / 256) / 256;
            let (from, to) = match side {
                1 => (middle - EDGE, middle + wide),
                _ => (middle - wide, middle + EDGE),
            };
            let first = from.div_euclid(SUB).max(left);
            let last = (to.div_euclid(SUB) + 1).min(right);
            for x in first..last {
                let inside = (x * SUB + SUB / 2 - middle) * side;
                let mut alpha = (EDGE - inside.abs()).max(0) * 190 / EDGE;
                if inside > 0 && inside < wide {
                    let rest = (wide - inside) * 256 / wide;
                    alpha += (150 * rest * rest) >> 16;
                }
                let alpha = alpha * light / 256;
                if alpha > 1 {
                    let pixel = &mut pixels[place(x, y)];
                    *pixel = blend(*pixel, ray.color, alpha.min(240) as u32);
                }
            }
        }
    }
    let centre = width / 2 + sine(time * 3) * width / 560;
    let reach = width / 5;
    for x in (centre - reach).max(left)..(centre + reach).min(right) {
        let near = 256 - (x - centre).abs() * 256 / reach.max(1);
        let edge = horizon_at(x, width, height);
        for y in (edge / 16 - 8).max(above)..(edge / 16 + 9).min(below) {
            let close = (120 - (y * 16 + 8 - edge).abs()).max(0);
            let alpha = near * near / 256 * close / 150;
            let pixel = &mut pixels[place(x, y)];
            *pixel = blend(*pixel, 0x00FF_F4FF, alpha as u32);
        }
    }
}
