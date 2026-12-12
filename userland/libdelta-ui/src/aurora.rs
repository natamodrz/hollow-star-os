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

/// How the Aurora looks: its color, and how dark the sky is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Look {
    /// Place in [`COLORS`].
    pub color: u8,
    /// `0..=16`, from day to night.
    pub dark: u8,
}

/// Names of the colors, in both languages.
pub const COLORS: [(&str, &str); 5] = [
    ("Violet", "Fiolet"),
    ("Ocean", "Ocean"),
    ("Emerald", "Szmaragd"),
    ("Rose", "Róż"),
    ("Sunset", "Zachód"),
];

/// Parts of red, green and blue (of 256) that make red, green and blue of each color out of the
/// violet one. White stays white.
const MIXES: [[[u32; 3]; 3]; COLORS.len()] = [
    [[256, 0, 0], [0, 256, 0], [0, 0, 256]],
    [[77, 179, 0], [77, 102, 77], [0, 0, 256]],
    [[128, 128, 0], [0, 102, 154], [77, 128, 51]],
    [[0, 0, 256], [51, 205, 0], [128, 0, 128]],
    [[0, 0, 256], [154, 102, 0], [51, 205, 0]],
];

/// A violet color of the Aurora in one of its other colors.
pub fn recolor(color: u32, to: usize) -> u32 {
    let parts = [16, 8, 0].map(|shift| color >> shift & 0xFF);
    let mixed = MIXES[if to < MIXES.len() { to } else { 0 }].map(|mix| {
        let sum: u32 = mix
            .iter()
            .zip(parts)
            .map(|(part, light)| part * light)
            .sum();
        (sum + 128) >> 8
    });
    mixed[0] << 16 | mixed[1] << 8 | mixed[2]
}

impl Look {
    /// A color of the violet sky by day, where `night` is what is left of white at night.
    fn shade(self, color: u32, night: u32) -> u32 {
        let dark = [16, 8, 0].map(|shift| {
            let [light, left] = [color, night].map(|c| c >> shift & 0xFF);
            (light * left / 255) << shift
        });
        let dark = dark[0] | dark[1] | dark[2];
        let part = u32::from(self.dark.min(16)) * 16;
        recolor(blend(color, dark, part), self.color.into())
    }
}

/// How dark the sky is at a time of the day, `0..=16`. It changes from 6 to 8 and from 18 to 20
/// o'clock.
pub fn darkness(hour: u8, minute: u8) -> u8 {
    let minutes = i32::from(hour) * 60 + i32::from(minute);
    let day = (minutes - 6 * 60).min(20 * 60 - minutes);
    (16 - day * 16 / 120).clamp(0, 16) as u8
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
pub fn paint(canvas: &mut Canvas, area: Rect, look: Look) {
    let sky = SKY.map(|(place, color)| (place, look.shade(color, 0x006C_4EA0)));
    let visible = area.intersect(canvas.clip());
    let width = canvas.width();
    let pixels = canvas.pixels_mut();
    for y in visible.y..visible.y + visible.h {
        // In 1/64 of a thousandth.
        let at = (y - area.y) * 64_000 / area.h.max(1);
        let next = sky.iter().position(|stop| stop.0 * 64 > at);
        let next = next.unwrap_or(SKY.len() - 1).max(1);
        let [(from, above), (to, below)] = [sky[next - 1], sky[next]];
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
    if look.dark > 4 {
        stars(canvas, area, u32::from(look.dark.min(16)) * 11);
    }
}

/// Small stars in the upper part of the night sky.
fn stars(canvas: &mut Canvas, area: Rect, light: u32) {
    let mut random = 0x3A51_77C3_u32;
    let mut next = |limit: i32| {
        random = random.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (random >> 16) as i32 % limit.max(1)
    };
    for _ in 0..if area.h < 240 { 16 } else { 80 } {
        let (x, y) = (next(area.w), next(area.h * 7 / 10));
        // Fainter toward the light of the horizon.
        let high = (256 - y * 256 / area.h.max(1)) as u32;
        let alpha = (light * high / 256 * (next(160) as u32 + 96) / 256).min(255) as u8;
        let (x, y) = (area.x + x, area.y + y);
        canvas.tint(Rect::new(x, y, 1, 1), 0x00FF_FAFF, alpha);
        canvas.tint(Rect::new(x - 1, y, 3, 1), 0x00FF_FAFF, alpha / 4);
        canvas.tint(Rect::new(x, y - 1, 1, 3), 0x00FF_FAFF, alpha / 4);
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

/// `calm` for [`rays`] that move everywhere.
pub const NOWHERE: i32 = i32::MAX;

/// Draws the ribbons at time `ms`. Rows below `calm` look as at the beginning.
pub fn rays(canvas: &mut Canvas, area: Rect, ms: u64, look: Look, calm: i32) {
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
    let bright = look.shade(0x00FF_F6FF, 0x00B4_96E6);
    let seen = 256 - i32::from(look.dark.min(16)) * 5;
    for ribbon in &RIBBONS {
        let tone = look.shade(ribbon.color, 0x00B4_96E6);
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
            (part(top), part(foot), part(bend), light, sway)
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
            let [a, b] = sides.map(|(top, foot, bend, _, sway)| {
                let sway = match calm {
                    NOWHERE => sway,
                    _ => sway * (calm - y).clamp(0, calm) / calm.max(1),
                };
                let (top, foot) = (top + sway, foot + sway / 8);
                top + (foot - top) * (down >> 2) / 1024 + sine(down / 8) * bend / 256
            });
            // White from the place where the sky gets light.
            let white = ((down - 300) / 12).clamp(0, 256);
            let color = blend(tone, bright, (white * white / 256) as u32);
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
                let alpha = alpha.min(250) * strength / 256 * seen / 256;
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
                let look = Look { color: 2, dark: 9 };
                paint(&mut canvas, screen, look);
                rays(&mut canvas, screen, ms, look, 90);
            }
            pixels
        };
        let halves = [Rect::new(0, 0, 77, height), Rect::new(77, 0, 123, height)];
        for ms in [0, 12_345, u64::from(u32::MAX)] {
            assert!(draw(&[screen], ms) == draw(&halves, ms));
        }
        assert!(draw(&[screen], 0) != draw(&[screen], 12_345));
        // Nothing moves below the line.
        let below = (90 * width) as usize;
        assert!(draw(&[screen], 0)[below..] == draw(&[screen], 12_345)[below..]);
    }

    #[test]
    fn days_are_bright_and_nights_are_dark() {
        let times = [
            (0, 0),
            (5, 59),
            (7, 0),
            (8, 0),
            (12, 0),
            (18, 0),
            (19, 0),
            (23, 59),
        ];
        let found = times.map(|(hour, minute)| darkness(hour, minute));
        assert_eq!(found, [16, 16, 8, 0, 0, 0, 8, 16]);
        for color in 0..COLORS.len() {
            assert_eq!(recolor(0x00FF_FFFF, color), 0x00FF_FFFF);
        }
        assert_eq!(recolor(0x0028_1170, 0), 0x0028_1170);
    }
}
