//! The Aurora: deep violet above a blazing horizon, with ribbons of light at both sides. It is
//! behind the login screen, where the ribbons slowly sway, and a wallpaper. Everything is computed with integers, with smooth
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

/// Colors from the top to the bottom, with their places in thousandths of the height.
const SKY: [(i32, u32); 16] = [
    (0, 0x0028_1170),
    (250, 0x0030_1475),
    (420, 0x0039_1879),
    (570, 0x0044_2083),
    (650, 0x0052_2E8E),
    (730, 0x0070_45A6),
    (790, 0x00A0_6CC8),
    (830, 0x00D0_A4E4),
    (850, 0x00EA_D4FB),
    (868, 0x00FB_FAFE),
    (886, 0x00FB_FBFE),
    (900, 0x00F4_E4FE),
    (912, 0x00E0_C6F2),
    (930, 0x00C6_9AE0),
    (950, 0x00B7_88D8),
    (1000, 0x00BA_8BDD),
];

/// Thousandths of the height where the horizon is, and where the light below it ends.
const HORIZON: i32 = 875;
const END: i32 = 985;

/// Last row in which something moves.
pub fn lowest(height: i32) -> i32 {
    height * END / 1000 + 1
}

/// Paints the still part: the sky, the horizon and the floor that reflects it.
pub fn paint(canvas: &mut Canvas, area: Rect) {
    let visible = area.intersect(canvas.clip());
    let width = canvas.width();
    let pixels = canvas.pixels_mut();
    for y in visible.y..visible.y + visible.h {
        // In 1/64 of a thousandth.
        let at = (y - area.y) * 64_000 / area.h.max(1);
        let next = SKY.iter().position(|stop| stop.0 * 64 > at);
        let next = next.unwrap_or(SKY.len() - 1).max(1);
        let [(from, above), (to, below)] = [SKY[next - 1], SKY[next]];
        let part = ((at - from * 64) * 4 / (to - from)).clamp(0, 256);
        // In 1/256 of a level, for the dither.
        let color = [16, 8, 0].map(|shift| {
            let [above, below] = [above, below].map(|c| (c >> shift & 0xFF) as i32);
            above * 256 + (below - above) * part
        });
        for x in visible.x..visible.x + visible.w {
            let threshold = BAYER[(y & 3) as usize][(x & 3) as usize] * 16;
            let channel = |value: i32| ((value + threshold) >> 8).clamp(0, 255) as u32;
            pixels[(y * width + x) as usize] =
                channel(color[0]) << 16 | channel(color[1]) << 8 | channel(color[2]);
        }
    }
}

/// One side of a ribbon: where it is at the top and at the horizon, and how far it bends
/// between them (thousandths of the width), and how bright its line is (of 256).
type Side = [i32; 4];

/// A ribbon of light, which becomes white on its way down.
struct Ribbon {
    sides: [Side; 2],
    /// How bright it is next to both sides, of 256.
    body: [i32; 2],
    /// Where it begins and ends, in thousandths of the height, and how long it takes to appear
    /// and to vanish there.
    reach: [i32; 4],
    color: u32,
    /// How far it sways at the top, how fast, and from where.
    sway: [i32; 3],
}

const RIBBONS: [Ribbon; 10] = [
    // On the left: a broad blue one and a narrow one that meet at the horizon.
    Ribbon {
        sides: [[-12, 104, 8, 150], [36, 132, -4, 60]],
        body: [90, 220],
        reach: [0, END, 0, 110],
        color: 0x0038_94FF,
        sway: [13, 3, 0],
    },
    Ribbon {
        sides: [[123, 107, 7, 130], [148, 120, 0, 170]],
        body: [215, 80],
        reach: [0, 950, 0, 75],
        color: 0x0048_E8FF,
        sway: [-11, 4, 300],
    },
    Ribbon {
        sides: [[124, 206, 3, 120], [128, 216, 3, 30]],
        body: [120, 20],
        reach: [60, 690, 120, 420],
        color: 0x003C_B4FF,
        sway: [16, -5, 520],
    },
    Ribbon {
        sides: [[14, 37, 0, 120], [13, 41, 0, 90]],
        body: [150, 150],
        reach: [440, 970, 330, 95],
        color: 0x00D8_9CFF,
        sway: [8, 4, 700],
    },
    // On the right: one with a sharp side alone, and some that cross.
    Ribbon {
        sides: [[791, 878, -4, 215], [838, 892, 4, 0]],
        body: [200, 0],
        reach: [0, END, 0, 110],
        color: 0x0032_A0FF,
        sway: [-12, 3, 200],
    },
    Ribbon {
        sides: [[921, 966, 0, 30], [929, 970, 0, 10]],
        body: [64, 30],
        reach: [0, 560, 0, 300],
        color: 0x0048_70FF,
        sway: [14, -4, 860],
    },
    Ribbon {
        sides: [[978, 1008, -3, 190], [1030, 1040, 0, 0]],
        body: [130, 70],
        reach: [150, 800, 130, 330],
        color: 0x0060_A8FF,
        sway: [9, 4, 120],
    },
    Ribbon {
        sides: [[940, 978, 6, 20], [966, 984, 2, 150]],
        body: [30, 130],
        reach: [330, 840, 200, 260],
        color: 0x0070_70FF,
        sway: [-8, 3, 440],
    },
    Ribbon {
        sides: [[958, 910, 13, 200], [976, 923, 12, 90]],
        body: [185, 130],
        reach: [0, 915, 0, 45],
        color: 0x0060_D4FF,
        sway: [10, -3, 640],
    },
    Ribbon {
        sides: [[990, 921, 5, 190], [1016, 931, 4, 60]],
        body: [225, 160],
        reach: [0, 760, 0, 260],
        color: 0x0090_F8FF,
        sway: [-13, 4, 980],
    },
];

/// Draws the ribbons at time `ms`.
pub fn rays(canvas: &mut Canvas, area: Rect, ms: u64) {
    /// Sixteenths of a pixel.
    const SUB: i32 = 16;
    let visible = area.intersect(canvas.clip());
    let (left, right) = (visible.x - area.x, visible.x - area.x + visible.w);
    let (above, below) = (visible.y - area.y, visible.y - area.y + visible.h);
    let (width, height, row) = (area.w, area.h, canvas.width());
    let pixels = canvas.pixels_mut();
    // Half the width of a line.
    let line = (width * 26 / 1024).clamp(14, 60);
    // A whole circle of the slowest movement takes about a minute.
    let time = (ms / 25 % (1024 * 64)) as i32;
    let part = |value: i32| value * width * SUB / 1000;
    for ribbon in &RIBBONS {
        let [way, speed, start] = ribbon.sway;
        let moved = |shift: i32| {
            let angle = time * speed / 4 + start + shift;
            // Where it is at the beginning belongs to the picture.
            (sine(angle) - sine(start + shift)) * part(way) / 512
        };
        let sides = [0, 1].map(|i| {
            let [top, foot, bend, light] = ribbon.sides[i];
            // The sides move a little apart and together again.
            let sway = moved(i as i32 * 90);
            (part(top) + sway, part(foot) + sway / 8, part(bend), light)
        });
        let [from, to, appears, vanishes] = ribbon.reach;
        let rows = (height * from / 1000).max(above)..(height * to / 1000).min(below);
        for y in rows {
            let at = y * 1000 / height;
            let strength = [(at - from, appears), (to - at, vanishes)]
                .map(|(gone, length)| ((gone + 1) * 256 / length.max(1)).clamp(0, 256));
            let strength = strength[0] * strength[1] / 256;
            // 4096 at the horizon.
            let down = y * 4096 / (height * HORIZON / 1000).max(1);
            let [a, b] = sides.map(|(top, foot, bend, _)| {
                top + (foot - top) * (down >> 2) / 1024 + sine(down / 8) * bend / 256
            });
            // White from the place where the sky gets light.
            let white = ((down - 300) / 12).clamp(0, 256);
            let color = blend(ribbon.color, 0x00FF_F6FF, (white * white / 256) as u32);
            let first = (a.min(b) - line).div_euclid(SUB).max(left);
            let last = ((a.max(b) + line).div_euclid(SUB) + 1).min(right);
            let inner = (b - a).max(1);
            for x in first..last {
                let middle = x * SUB + SUB / 2;
                let mut alpha = 0;
                for (side, light) in [(a, sides[0].3), (b, sides[1].3)] {
                    let near = (line - (middle - side).abs()).max(0);
                    alpha += near * light / line;
                }
                // The body has soft ends of its own, so that no steps show at its sides.
                let cover = (middle - a + SUB / 2)
                    .min(b - middle + SUB / 2)
                    .clamp(0, SUB);
                if cover > 0 {
                    let across = ((middle - a) * 256 / inner).clamp(0, 256);
                    let [start, end] = ribbon.body;
                    alpha += (start + (end - start) * across / 256) * cover / SUB;
                }
                // Brighter toward the horizon.
                let alpha = alpha * (235 + (down / 32).min(90)) / 256;
                let alpha = alpha.min(250) * strength / 256;
                if alpha > 1 {
                    let pixel = &mut pixels[((area.y + y) * row + area.x + x) as usize];
                    *pixel = blend(*pixel, color, alpha as u32);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;

    #[test]
    fn parts_of_the_picture_fit_together() {
        let (width, height) = (200, 120);
        let screen = Rect::new(0, 0, width, height);
        let draw = |clips: &[Rect], ms| {
            let mut pixels = std::vec![0; (width * height) as usize];
            let mut canvas = Canvas::new(&mut pixels, width as usize);
            for clip in clips {
                canvas.set_clip(*clip);
                paint(&mut canvas, screen);
                rays(&mut canvas, screen, ms);
            }
            pixels
        };
        let halves = [Rect::new(0, 0, 77, height), Rect::new(77, 0, 123, height)];
        for ms in [0, 12_345, u64::from(u32::MAX)] {
            assert!(draw(&[screen], ms) == draw(&halves, ms));
        }
        assert!(draw(&[screen], 0) != draw(&[screen], 12_345));
    }
}
