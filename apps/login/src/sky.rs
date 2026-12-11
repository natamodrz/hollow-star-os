//! The sky behind the login screen: a deep blue-green glow that is painted once, and ribbons of
//! light that slowly bend and drift over it. Everything is computed with integers, with smooth
//! edges (each edge covers parts of two pixels) and dithering, so that no steps show.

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

/// Light in the sky: where it is (thousandths of the width and height), how far it reaches
/// (thousandths of the width) and its color (strength per channel, 0..255).
const GLOWS: [(i32, i32, i32, [i32; 3]); 3] = [
    (300, 470, 620, [12, 66, 86]),
    (820, 720, 520, [6, 42, 80]),
    (560, 160, 420, [8, 34, 50]),
];

/// Paints the still part of the sky: dark at the top and the bottom, teal light in the middle.
pub fn paint(pixels: &mut [u32], width: i32, height: i32) {
    // Colors of the sky from top to bottom, in steps of a quarter.
    const STOPS: [[i32; 3]; 5] = [
        [2, 8, 14],
        [4, 20, 30],
        [6, 30, 42],
        [4, 22, 34],
        [2, 9, 16],
    ];
    let (w, h) = (width.max(1), height.max(1));
    for y in 0..height {
        // Position between two stops, 0..256.
        let place = y * 4 * 256 / h;
        let (stop, part) = ((place / 256).min(3) as usize, place % 256);
        let mut sky = [0; 3];
        for (c, value) in sky.iter_mut().enumerate() {
            let (a, b) = (STOPS[stop][c], STOPS[stop + 1][c]);
            // In 1/256 of a level, for the dither.
            *value = a * 256 + (b - a) * part;
        }
        let row = &mut pixels[(y * width) as usize..][..width as usize];
        for (x, pixel) in row.iter_mut().enumerate() {
            let x = x as i32;
            let mut color = sky;
            for (gx, gy, reach, light) in GLOWS {
                let dx = (x - w * gx / 1000) * 1024 / (w * reach / 1000).max(1);
                // Flatter than round, like light behind a band of clouds.
                let dy = (y - h * gy / 1000) * 1024 * 2 / (w * reach / 1000).max(1);
                let distance = (dx * dx + dy * dy) >> 10;
                if distance < 1024 {
                    let near = 1024 - distance;
                    // Falls off softly: (1 - d)^2.
                    let strength = (near * near) >> 10;
                    for c in 0..3 {
                        color[c] += light[c] * strength / 4;
                    }
                }
            }
            let threshold = BAYER[(y & 3) as usize][(x & 3) as usize] * 16;
            let channel = |value: i32| ((value + threshold) >> 8).clamp(0, 255) as u32;
            *pixel = channel(color[0]) << 16 | channel(color[1]) << 8 | channel(color[2]);
        }
    }
}

/// One ribbon: where it starts and ends (thousandths of the height at the left and right edge),
/// how high its waves are and how many there are, how fast they move, how thick it is
/// (thousandths of the height) and its color.
struct Ribbon {
    left: i32,
    right: i32,
    height: i32,
    waves: i32,
    speed: i32,
    thick: i32,
    color: u32,
}

const RIBBONS: [Ribbon; 4] = [
    Ribbon {
        left: 300,
        right: 610,
        height: 70,
        waves: 1,
        speed: 5,
        thick: 150,
        color: 0x0046_D2F0,
    },
    Ribbon {
        left: 720,
        right: 380,
        height: 55,
        waves: 2,
        speed: -4,
        thick: 110,
        color: 0x0040_E0B0,
    },
    Ribbon {
        left: 520,
        right: 800,
        height: 45,
        waves: 2,
        speed: 3,
        thick: 60,
        color: 0x0080_B0FF,
    },
    Ribbon {
        left: 640,
        right: 560,
        height: 80,
        waves: 1,
        speed: -2,
        thick: 200,
        color: 0x0030_A0C8,
    },
];

/// Draws the ribbons at time `ms` between the rows `top` and `bottom`. `strength` (0..256) fades
/// them in.
pub fn ribbons(pixels: &mut [u32], width: i32, height: i32, (top, bottom): (i32, i32), ms: u64) {
    let time = (ms / 28) as i32;
    let (w, h) = (width.max(1), height.max(1));
    // Sixteenths of a pixel.
    const SUB: i32 = 16;
    // Half the width of a bright edge.
    const EDGE: i32 = 22;
    for ribbon in &RIBBONS {
        let thick = h * ribbon.thick / 1000 * SUB;
        let amplitude = h * ribbon.height / 1000;
        for x in 0..width {
            let line = h * ribbon.left / 1000 * SUB
                + (ribbon.right - ribbon.left) * h / 1000 * x * SUB / w;
            let angle = x * 1024 * ribbon.waves / w / 2 + time * ribbon.speed / 4;
            let wave = sine(angle) * amplitude
                + sine(angle * 3 / 2 - time * ribbon.speed / 6) * amplitude / 3;
            let middle = line + wave * SUB / 256;
            // The ribbon breathes: thicker and thinner along its way.
            let size = thick * (192 + sine(angle * 2 + time * 2) / 4) / 256;
            let (upper, lower) = (middle - size / 2, middle + size / 2);
            let first = ((upper - EDGE) / SUB).max(top);
            let last = ((lower + EDGE) / SUB + 1).min(bottom);
            for y in first..last {
                let centre = y * SUB + SUB / 2;
                let from_top = centre - upper;
                // A sharp, bright upper edge...
                let mut alpha = (EDGE - from_top.abs()).max(0) * 150 / EDGE;
                // ...a glassy sheet that fades downwards...
                if from_top > 0 && from_top < size {
                    let left = (size - from_top) * 256 / size.max(1);
                    alpha += (62 * left * left) >> 16;
                }
                // ...and a faint lower edge.
                alpha += (EDGE - (centre - lower).abs()).max(0) * 46 / EDGE;
                if alpha > 1 {
                    let pixel = &mut pixels[(y * width + x) as usize];
                    *pixel = blend(*pixel, ribbon.color, alpha.min(230) as u32);
                }
            }
        }
    }
}
