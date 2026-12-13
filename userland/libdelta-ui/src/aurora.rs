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

/// Like [`sine`] with 16 times finer steps: 16384 for a whole circle, times 4096.
fn fine_sine(angle: i32) -> i32 {
    let angle = angle.rem_euclid(16_384);
    let (half, sign) = if angle < 8192 {
        (angle, 1)
    } else {
        (angle - 8192, -1)
    };
    let product = i64::from(half) * i64::from(8192 - half);
    (sign * 4096 * 4 * product / (5 * 8192 * 8192 / 4 - product)) as i32
}

/// Like [`blend`], rounded up or down by a threshold of 0..256, so that no steps show.
#[inline(always)]
fn blend_dithered(pixel: u32, color: u32, alpha: u32, threshold: u32) -> u32 {
    let keep = 256 - alpha;
    let rb = (pixel & 0x00FF_00FF) * keep + (color & 0x00FF_00FF) * alpha;
    let g = (pixel & 0x0000_FF00) * keep + (color & 0x0000_FF00) * alpha;
    let rb = (rb + threshold * 0x0001_0001) >> 8;
    let g = (g + (threshold << 8)) >> 8;
    (rb & 0x00FF_00FF) | (g & 0x0000_FF00)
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
    /// Curtains of light above a dark floor, instead of ribbons at both sides.
    pub curtains: bool,
}

/// Names of the colors, in both languages.
pub const COLORS: [(&str, &str); 10] = [
    ("Violet", "Fiolet"),
    ("Ocean", "Ocean"),
    ("Emerald", "Szmaragd"),
    ("Rose", "Róż"),
    ("Sunset", "Zachód"),
    ("Turquoise", "Turkus"),
    ("Ruby", "Rubin"),
    ("Gold", "Złoto"),
    ("Indigo", "Indygo"),
    ("Graphite", "Grafit"),
];

/// Parts of red, green and blue (of 256) that make red, green and blue of each color out of the
/// violet one. White stays white.
const MIXES: [[[u32; 3]; 3]; COLORS.len()] = [
    [[256, 0, 0], [0, 256, 0], [0, 0, 256]],
    [[77, 179, 0], [77, 102, 77], [0, 0, 256]],
    [[128, 128, 0], [0, 102, 154], [77, 128, 51]],
    [[0, 0, 256], [51, 205, 0], [128, 0, 128]],
    [[0, 0, 256], [154, 102, 0], [51, 205, 0]],
    [[128, 128, 0], [51, 77, 128], [26, 26, 204]],
    [[0, 0, 256], [51, 205, 0], [128, 128, 0]],
    [[0, 0, 256], [77, 77, 102], [0, 256, 0]],
    [[102, 154, 0], [102, 154, 0], [0, 0, 256]],
    [[90, 90, 76], [85, 85, 86], [70, 70, 116]],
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
    if look.curtains {
        return curtains::paint(canvas, area, look);
    }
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

/// `calm` for [`rays`] that move everywhere, a little: those of the login screen.
pub const NOWHERE: i32 = i32::MAX;

/// Draws the ribbons at time `ms`. Rows below `calm` look as at the beginning. On the desktop the
/// light moves further and faster than on the login screen, and gets brighter and darker.
pub fn rays(canvas: &mut Canvas, area: Rect, ms: u64, look: Look, calm: i32) {
    if look.curtains {
        return curtains::rays(canvas, area, ms, look, calm);
    }
    /// Parts of a pixel: places are kept this finely, like the points of a vector picture, so
    /// that the light moves smoothly and its edges are sharp on every screen.
    const SUB: i32 = 64;
    let visible = area.intersect(canvas.clip());
    let (left, right) = (visible.x - area.x, visible.x - area.x + visible.w);
    let (above, below) = (visible.y - area.y, visible.y - area.y + visible.h);
    let (width, height, row) = (area.w, area.h, canvas.width());
    let pixels = canvas.pixels_mut();
    // Half the width of a line.
    let line = (width * 26 * SUB / (1024 * 16)).clamp(14 * SUB / 16, 60 * SUB / 16);
    // A whole circle of the slowest movement takes about a minute.
    let lively = calm != NOWHERE;
    let time = (ms / if lively { 14 } else { 25 } % (1024 * 64)) as i32;
    let part = |value: i32| value * width * SUB / 1000;
    let bright = look.shade(0x00FF_F6FF, 0x00B4_96E6);
    let seen = 256 - i32::from(look.dark.min(16)) * 5;
    for ribbon in &RIBBONS {
        let tone = look.shade(ribbon.color, 0x00B4_96E6);
        let [way, speed, start] = ribbon.sway;
        let moved = |shift: i32| {
            let begin = (start + shift) * 16;
            let angle = time * speed * 4 + begin;
            // Where it is at the beginning belongs to the picture.
            let way = part(if lively { way * 3 } else { way });
            (fine_sine(angle) - fine_sine(begin)) / 2 * way / 4096
        };
        // How bright it is now, of 256.
        let glow = match lively {
            true => {
                let angle = time * speed.abs() / 2 + start * 3;
                256 + (sine(angle) - sine(start * 3)) * 7 / 20
            }
            false => 256,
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
            // In 1/64 of a thousandth.
            let at = y * 64_000 / height;
            let strength = [(at - from * 64, appears), (to * 64 - at, vanishes)]
                .map(|(gone, length)| ((gone + 64) * 4 / length.max(1)).clamp(0, 256));
            let calmed = match calm {
                NOWHERE => 256,
                _ => 256 + (glow - 256) * (calm - y).clamp(0, calm) / calm.max(1),
            };
            let strength = strength[0] * strength[1] / 256 * calmed / 256;
            // 16384 at the horizon.
            let down = y * 16_384 / (height * HORIZON / 1000).max(1);
            let [a, b] = sides.map(|(top, foot, bend, _, sway)| {
                let sway = match calm {
                    NOWHERE => sway,
                    _ => sway * (calm - y).clamp(0, calm) / calm.max(1),
                };
                let (top, foot) = (top + sway, foot + sway / 8);
                let slope = (i64::from(foot - top) * i64::from(down) / 16_384) as i32;
                top + slope + fine_sine(down / 2) * bend / 4096
            });
            // White from the place where the sky gets light.
            let white = ((down - 1200) / 48).clamp(0, 256);
            let color = blend(tone, bright, (white * white / 256) as u32);
            let thresholds = BAYER[(y & 3) as usize];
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
                let alpha = alpha * (235 + (down / 128).min(90)) / 256;
                let alpha = (alpha.min(250) * strength / 256 * seen / 256).min(250);
                if alpha > 1 {
                    let pixel = &mut pixels[((area.y + y) * row + area.x + x) as usize];
                    let threshold = thresholds[(x & 3) as usize] as u32 * 16;
                    *pixel = blend_dithered(*pixel, color, alpha as u32, threshold);
                }
            }
        }
    }
}

/// Curtains of light in all colors that hang above a dark floor. Columns of the picture have one
/// color each, so that it can move on slow computers.
mod curtains {
    use super::{BAYER, Look, NOWHERE, blend, blend_dithered, fine_sine, sine, stars};
    use crate::{Canvas, Rect};

    /// Colors from the top to the horizon, and below it, with their places in thousandths.
    const SKY: [(i32, u32); 4] = [
        (0, 0x0021_1A92),
        (350, 0x002C_28A6),
        (700, 0x0038_38B4),
        (1000, 0x003C_3CB6),
    ];
    const FLOOR: [(i32, u32); 4] = [
        (0, 0x0028_26A0),
        (60, 0x0010_0E5C),
        (400, 0x000D_0B55),
        (1000, 0x001B_1A8E),
    ];

    /// A broad light: its middle and half its width in thousandths of the width, color, how
    /// bright it is (of 256), how far and how fast it moves, how much its brightness changes (of
    /// 256), and where that begins.
    struct Light(i32, i32, u32, i32, [i32; 2], i32, i32);

    const LIGHTS: [Light; 11] = [
        Light(40, 130, 0x0098_B4FF, 150, [26, 3], 70, 0),
        Light(150, 60, 0x00C4_D4FF, 110, [22, -4], 90, 420),
        Light(228, 48, 0x00FF_8660, 185, [20, 3], 150, 250),
        Light(305, 70, 0x0060_74FF, 150, [28, 4], 80, 700),
        Light(405, 62, 0x00B8_52FF, 215, [34, -3], 100, 130),
        Light(500, 60, 0x008C_A4FF, 130, [30, 5], 110, 560),
        Light(585, 60, 0x00A8_B8FF, 105, [26, -4], 110, 880),
        Light(680, 80, 0x0070_60F0, 120, [30, 3], 80, 330),
        Light(785, 70, 0x00A0_48D8, 150, [28, -3], 110, 640),
        Light(900, 120, 0x00E8_3CA0, 190, [36, 3], 130, 180),
        Light(985, 80, 0x00FF_5C8C, 150, [24, -4], 130, 480),
    ];

    /// A thin line of light: where it is at the top and at the horizon (thousandths of the width),
    /// where it begins and ends (thousandths of the way to the horizon), how bright it is, and
    /// where its movement begins.
    const LINES: [[i32; 6]; 9] = [
        [128, 88, 40, 620, 120, 0],
        [196, 186, 120, 980, 70, 350],
        [214, 222, 300, 1000, 60, 600],
        [462, 458, 60, 900, 45, 800],
        [556, 566, 160, 960, 60, 150],
        [752, 748, 80, 640, 130, 500],
        [776, 780, 220, 800, 100, 240],
        [826, 822, 40, 560, 75, 900],
        [930, 944, 260, 900, 50, 700],
    ];

    /// Columns that are computed together.
    const STRIP: usize = 128;

    /// The horizon in a column, in 1/256 of a pixel: an arch that is highest left of the middle.
    fn horizon(x: i32, area: Rect) -> i32 {
        let across = (x * 1024 / area.w.max(1) - 400) * 256 / 1024;
        area.h * 256 / 1000 * (690 * 256 + across * across * 110 / 256) / 256
    }

    /// Color at a place in thousandths, in 1/256 of a level.
    fn color_at(stops: &[(i32, u32); 4], at: i32) -> [i32; 3] {
        let next = stops.iter().position(|stop| stop.0 > at);
        let next = next.unwrap_or(stops.len() - 1).max(1);
        let [(from, above), (to, below)] = [stops[next - 1], stops[next]];
        let part = ((at - from) * 256 / (to - from)).clamp(0, 256);
        [16, 8, 0].map(|shift| {
            let [above, below] = [above, below].map(|c| (c >> shift & 0xFF) as i32);
            above * 256 + (below - above) * part
        })
    }

    /// Paints the still part: the sky, and the floor with its faint streaks.
    pub fn paint(canvas: &mut Canvas, area: Rect, look: Look) {
        let shade = |stops: [(i32, u32); 4]| {
            stops.map(|(place, color)| (place, look.shade(color, 0x0058_5090)))
        };
        let (sky, floor) = (shade(SKY), shade(FLOOR));
        let glint = look.shade(0x0060_68E8, 0x0078_70B0);
        let visible = area.intersect(canvas.clip());
        let row = canvas.width();
        for x in visible.x..visible.x + visible.w {
            let line = horizon(x - area.x, area);
            let pixels = canvas.pixels_mut();
            for y in visible.y..visible.y + visible.h {
                let place = (y - area.y) * 256 + 128;
                let threshold = BAYER[(y & 3) as usize][(x & 3) as usize] * 16;
                let pack = |color: [i32; 3]| {
                    let [r, g, b] = color.map(|c| ((c + threshold) >> 8).clamp(0, 255) as u32);
                    r << 16 | g << 8 | b
                };
                let above = (line - place + 128).clamp(0, 256);
                let mut color = 0;
                if above > 0 {
                    color = pack(color_at(
                        &sky,
                        (place / 16 * 1000 / (line / 16).max(1)).min(1000),
                    ));
                }
                if above < 256 {
                    let rest = (area.h * 256 - line).max(256);
                    let down = ((place - line).max(0) / 16 * 1000 / (rest / 16)).min(1000);
                    let mut ground = pack(color_at(&floor, down));
                    // Broad soft streaks that run down to the right.
                    let along = (x - area.x) * 1024 / area.w.max(1);
                    let streak = sine(down * 11 / 10 - along * 3 / 8 + 180);
                    let streak = (streak - 110).max(0) * down.min(300) / 300;
                    ground = blend(ground, glint, (streak * 90 / 256) as u32);
                    color = blend(ground, color, above as u32);
                }
                pixels[(y * row + x) as usize] = color;
            }
        }
        if look.dark > 4 {
            stars(canvas, area, u32::from(look.dark.min(16)) * 11);
        }
    }

    /// Color and strength (of 256) of the light in a column at a time.
    fn column(x: i32, area: Rect, time: i32, colors: &[u32; LIGHTS.len()]) -> (u32, i32) {
        // In 1/16 of a thousandth.
        let place = x * 16_000 / area.w.max(1);
        let (mut sums, mut all) = ([0; 3], 0);
        for (Light(middle, half, _, strength, [way, speed], pulse, start), color) in
            LIGHTS.iter().zip(colors)
        {
            // Smooth steps, so that the lights glide instead of jumping by pixels.
            let begin = *start * 16;
            let sway = fine_sine(time * speed * 4 + begin) - fine_sine(begin);
            let away = (place - middle * 16 - sway * way / 256).abs();
            if away >= half * 16 {
                continue;
            }
            let part = away * 256 / (half * 16);
            let part = 256 - part * part / 256;
            let glow = 256 + (sine(time * speed.abs() / 3 + start * 5) - 60) * pulse / 256;
            let light = part * part / 256 * strength / 256 * glow.max(0) / 256;
            all += light;
            for (sum, shift) in sums.iter_mut().zip([16, 8, 0]) {
                *sum += (color >> shift & 0xFF) as i32 * light;
            }
        }
        if all == 0 {
            return (0, 0);
        }
        let [r, g, b] = sums.map(|sum| (sum / all) as u32);
        // Folds of the curtains.
        let folds = sine(place / 9 + time / 2) + sine(place / 23 - time / 3) * 2;
        let all = all * (216 + folds * 40 / 768) / 256;
        (r << 16 | g << 8 | b, all.min(235))
    }

    /// Draws the light at time `ms`. Rows below `calm` look as at the beginning.
    pub fn rays(canvas: &mut Canvas, area: Rect, ms: u64, look: Look, calm: i32) {
        let time = (ms / 18 % (1024 * 48)) as i32;
        let seen = 256 - i32::from(look.dark.min(16)) * 5;
        let colors = core::array::from_fn(|i| look.shade(LIGHTS[i].2, 0x00C0_A0E0));
        let visible = area.intersect(canvas.clip());
        let row = canvas.width();
        let pixels = canvas.pixels_mut();
        let calm = if calm == NOWHERE { area.h } else { calm };
        let right = visible.x + visible.w;
        for first in (visible.x..right).step_by(STRIP) {
            let count = (right - first).min(STRIP as i32) as usize;
            let mut columns = [(0, 0, 0, 0, 0); STRIP];
            for (i, column) in columns[..count].iter_mut().enumerate() {
                let x = first + i as i32 - area.x;
                let (color, light) = self::column(x, area, time, &colors);
                let (still, weak) = match time {
                    0 => (color, light),
                    _ => self::column(x, area, 0, &colors),
                };
                *column = (horizon(x, area), color, light, still, weak);
            }
            for y in visible.y..visible.y + visible.h {
                let place = (y - area.y) * 256 + 128;
                let moves = y - area.y < calm;
                let start = (y * row + first) as usize;
                let thresholds = BAYER[(y & 3) as usize];
                let pixels = pixels[start..start + count].iter_mut().zip(&columns);
                for (x, (pixel, column)) in (first..).zip(pixels) {
                    let (line, ..) = *column;
                    let (color, light) = match moves {
                        true => (column.1, column.2),
                        false => (column.3, column.4),
                    };
                    let above = (line - place + 128).clamp(0, 256);
                    // Brighter on the way down, and then a short reflection on the floor.
                    let mut part = 0;
                    if above > 0 {
                        let down = place / 16 * 256 / (line / 16).max(1);
                        let down = down.min(256);
                        part = (40 + down * 216 / 256) * down.min(96) / 96 * above / 256;
                    }
                    if above < 256 {
                        let depth = ((place - line).max(0) / (area.h * 18 / 256).max(1)).min(256);
                        part +=
                            (256 - depth) * (256 - depth) / 256 * 70 / 256 * (256 - above) / 256;
                    }
                    let alpha = light * part / 256 * seen / 256;
                    if alpha > 0 {
                        // Dithered, so that the soft light shows no steps.
                        let threshold = thresholds[(x & 3) as usize] as u32 * 16;
                        *pixel = blend_dithered(*pixel, color, alpha as u32, threshold);
                    }
                }
            }
        }
        let bright = look.shade(0x00DC_E4FF, 0x00B4_A0E0);
        for [top, foot, from, to, light, start] in LINES {
            // In 1/16 of a thousandth of the width, for smooth movement.
            let sway = (fine_sine(time * 8 + start * 16) - fine_sine(start * 16)) * 14 * 16 / 4096;
            let glow = 200 + sine(time * 2 / 3 + start * 3) * 56 / 256;
            let half = (area.w / 4).clamp(160, 1024);
            let reach = (area.h * 690 / 1000).max(1);
            for y in visible.y..(visible.y + visible.h).min(area.y + calm) {
                // In 1/16 of a thousandth of the way to the horizon, so that the line runs
                // straight instead of in steps.
                let at = ((y - area.y) * 2 + 1) * 8000 / reach;
                if at < from * 16 || at >= to * 16 {
                    continue;
                }
                let faded = ((at - from * 16) * 3 / 16)
                    .min((to * 16 - at) * 2 / 16)
                    .min(256);
                // Both in 1/256 of a pixel.
                let middle = (top * 16_000 + (foot - top) * at) / 1000 + sway;
                let middle = area.x * 256 + middle * area.w * 2 / 125;
                let (a, b) = ((middle - half) >> 8, (middle + half) >> 8);
                let thresholds = BAYER[(y & 3) as usize];
                for x in a.max(visible.x)..(b + 1).min(right) {
                    let near = half + 128 - (x * 256 + 128 - middle).abs();
                    let cover = (near * 256 / half).clamp(0, 256);
                    let alpha = cover * light / 256 * faded / 256 * glow / 256 * seen / 256;
                    if alpha > 0 {
                        let pixel = &mut pixels[(y * row + x) as usize];
                        let threshold = thresholds[(x & 3) as usize] as u32 * 16;
                        *pixel = blend_dithered(*pixel, bright, alpha as u32, threshold);
                    }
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
        let draw = |clips: &[Rect], ms, curtains| {
            let mut pixels = std::vec![0; (width * height) as usize];
            let mut canvas = Canvas::new(&mut pixels, width as usize);
            for clip in clips {
                canvas.set_clip(*clip);
                let look = Look {
                    color: 2,
                    dark: 9,
                    curtains,
                };
                paint(&mut canvas, screen, look);
                rays(&mut canvas, screen, ms, look, 90);
            }
            pixels
        };
        let halves = [Rect::new(0, 0, 77, height), Rect::new(77, 0, 123, height)];
        for curtains in [false, true] {
            for ms in [0, 12_345, u64::from(u32::MAX)] {
                assert!(draw(&[screen], ms, curtains) == draw(&halves, ms, curtains));
            }
            let [still, moved] = [0, 12_345].map(|ms| draw(&[screen], ms, curtains));
            assert!(still != moved);
            // Nothing moves below the line.
            let below = (90 * width) as usize;
            assert!(still[below..] == moved[below..]);
        }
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
