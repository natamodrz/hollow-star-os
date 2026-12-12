//! Parts of the login screen that are painted once, with an alpha value for each pixel: the glass
//! frame with its light panel, and the star above it.

use libdelta::{Result, Shm};
use libdelta_ui::client::pixels;
use libdelta_ui::{Canvas, Rect, lerp_color};

use crate::sky::{blend, sine};

/// The light panel inside the glass.
pub const PAPER: u32 = 0x00FA_FAFD;
/// Width of the glass to the left and right of the panel, above and below it.
const SIDE: i32 = 34;
const ABOVE: i32 = 44;
const BELOW: i32 = 38;
/// How far the shadow around the glass reaches.
const SHADOW: i32 = 16;
/// Sixteenths of a pixel.
const SUB: i32 = 16;

/// Rows of `0xAARRGGBB`.
pub struct Overlay {
    memory: Shm,
    width: i32,
    height: i32,
    /// Where its first pixel is, seen from the part it belongs to.
    margin: i32,
}

impl Overlay {
    fn new(width: i32, height: i32, margin: i32) -> Result<Self> {
        Ok(Self {
            memory: Shm::new((width * height * 4) as usize)?,
            width,
            height,
            margin,
        })
    }

    /// Draws it over `canvas` for the part whose top left corner is at `x`, `y`.
    pub fn draw(&mut self, canvas: &mut Canvas, x: i32, y: i32) {
        let (left, top) = (x - self.margin, y - self.margin);
        let (width, height) = (canvas.width(), canvas.height());
        let target = canvas.pixels_mut();
        let rows = pixels(&mut self.memory).chunks_exact(self.width as usize);
        for (row, y) in rows.zip(top..top + self.height) {
            if y < 0 || y >= height {
                continue;
            }
            for (from, x) in row.iter().zip(left..) {
                let alpha = from >> 24;
                if alpha == 0 || x < 0 || x >= width {
                    continue;
                }
                let pixel = &mut target[(y * width + x) as usize];
                *pixel = match alpha {
                    255 => from & 0x00FF_FFFF,
                    _ => blend(*pixel, *from, alpha + (alpha >> 7)),
                };
            }
        }
    }
}

/// Puts `color` with `alpha` (0..=255) over a pixel that has an alpha value itself.
fn over(pixel: &mut u32, color: u32, alpha: i32) {
    let alpha = alpha.clamp(0, 255) as u32;
    if alpha == 0 {
        return;
    }
    let below = (*pixel >> 24) * (255 - alpha) / 255;
    let total = alpha + below;
    let mix = |shift: u32| {
        let [new, old] = [color, *pixel].map(|c| c >> shift & 0xFF);
        ((new * alpha + old * below) / total) << shift
    };
    *pixel = total << 24 | mix(16) | mix(8) | mix(0);
}

/// Distance of a point from the edge of a rounded rectangle, negative inside. All in sixteenths.
fn distance(x: i32, y: i32, area: Rect, radius: i32) -> i32 {
    let [w, h, radius] = [area.w, area.h, radius].map(|v| v * SUB);
    let dx = (x - area.x * SUB - w / 2).abs() - w / 2 + radius;
    let dy = (y - area.y * SUB - h / 2).abs() - h / 2 + radius;
    let corner = (dx.max(0).pow(2) + dy.max(0).pow(2)) as u32;
    corner.isqrt() as i32 + dx.max(dy).min(0) - radius
}

/// How much of a pixel is inside, `0..=256`, when its middle is at this distance.
fn cover(distance: i32) -> i32 {
    ((SUB / 2 - distance) * 256 / SUB).clamp(0, 256)
}

/// The light panel inside a glass frame.
pub fn panel(frame: Rect) -> Rect {
    Rect::new(
        frame.x + SIDE,
        frame.y + ABOVE,
        frame.w - 2 * SIDE,
        frame.h - ABOVE - BELOW,
    )
}

/// The glass: clear, with reflections, a bright rim, and the light panel.
pub fn frame(width: i32, height: i32) -> Result<Overlay> {
    let (w, h) = (width + 2 * SHADOW, height + 2 * SHADOW);
    let mut overlay = Overlay::new(w, h, SHADOW)?;
    let glass = Rect::new(SHADOW, SHADOW, width, height);
    let paper = panel(glass);
    let rows = pixels(&mut overlay.memory).chunks_exact_mut(w as usize);
    for (y, row) in (0..h).zip(rows) {
        for (x, pixel) in (0..w).zip(row) {
            let (sx, sy) = (x * SUB + SUB / 2, y * SUB + SUB / 2);
            let outer = distance(sx, sy, glass, 9);
            // The shadow, a little lower than the glass.
            let far = distance(sx, sy - 4 * SUB, glass, 9).max(0) * 256 / (12 * SUB);
            if far < 256 {
                let near = 256 - far;
                over(
                    pixel,
                    0x000A_0430,
                    96 * near / 256 * near / 256 * cover(-outer) / 256,
                );
            }
            let inside = cover(outer);
            if inside > 0 {
                let (gx, gy) = (x - glass.x, y - glass.y);
                // Brighter at the top, and where light falls across it.
                let top = (height / 3 - gy).max(0) * 256 / (height / 3);
                let slope = (gx * 2 + gy * 3) * 1024 / (width * 2);
                let beam = (sine(slope - 60) + sine(slope * 5 / 2 + 400) / 3).max(0);
                let white = 46 + top * 58 / 256 + beam * (30 + top * 60 / 256) / 256;
                over(pixel, 0x00F4_EEFF, white * inside / 256);
                // Darker again at the bottom, below the words.
                let low = (gy - height + BELOW).max(0) * 256 / BELOW;
                over(
                    pixel,
                    0x0030_1890,
                    (low * 3).min(256) * 150 / 256 * inside / 256,
                );
                // A dark line outside and a bright one inside of it.
                let ring = |at: i32| (256 - (outer - at).abs() * 256 / SUB).max(0);
                over(pixel, 0x0018_0C50, ring(-SUB / 2) * 190 / 256);
                over(pixel, 0x00FF_FFFF, ring(-SUB * 3 / 2) * 190 / 256);
                over(pixel, 0x00FF_FFFF, ring(-SUB * 5 / 2) * 50 / 256);
            }
            let inner = distance(sx, sy, paper, 7);
            // The panel lies a little deeper than the glass.
            let near = (256 - (inner - SUB).abs() * 256 / (SUB * 2)).max(0);
            over(pixel, 0x0020_1060, near * 60 / 256);
            let down = ((y - paper.y).clamp(0, paper.h) * 255 / paper.h) as u8;
            let color = lerp_color(0x00FF_FFFF, PAPER, down);
            over(pixel, color, (cover(inner) * 255) >> 8);
        }
    }
    Ok(overlay)
}

/// Width and height of the picture of the star.
pub const STAR: i32 = 84;

/// The Hollow Star as a piece of glass: a bright outline with clear glass inside.
pub fn star() -> Result<Overlay> {
    const TIPS: [(i32, i32); 5] = [(0, -256), (243, -79), (150, 207), (-150, 207), (-243, -79)];
    const CURVES: [(i32, i32); 5] = [(58, -80), (94, 31), (0, 98), (-94, 31), (-58, -80)];
    const STEPS: i32 = 12;
    let radius = 32 * SUB;
    let middle = (STAR / 2 * SUB, (STAR / 2 + 2) * SUB);
    let mut line = [(0, 0); 5 * STEPS as usize];
    for (i, point) in line.iter_mut().enumerate() {
        let (side, t) = (i / STEPS as usize, i as i32 % STEPS);
        let (a, b, c) = (TIPS[side], CURVES[side], TIPS[(side + 1) % 5]);
        let left = STEPS - t;
        let curve = |a: i32, b: i32, c: i32| {
            let sum = left * left * a + 2 * left * t * b + t * t * c;
            sum * radius / (256 * STEPS * STEPS)
        };
        *point = (
            middle.0 + curve(a.0, b.0, c.0),
            middle.1 + curve(a.1, b.1, c.1),
        );
    }
    let mut overlay = Overlay::new(STAR, STAR, 0)?;
    let rows = pixels(&mut overlay.memory)
        .as_chunks_mut::<{ STAR as usize }>()
        .0
        .iter_mut();
    for (y, row) in (0..STAR).zip(rows) {
        for (x, pixel) in (0..STAR).zip(row) {
            let (px, py) = (x * SUB + SUB / 2, y * SUB + SUB / 2);
            let (mut nearest, mut inside) = (i32::MAX, false);
            for (i, &(ax, ay)) in line.iter().enumerate() {
                let (bx, by) = line[(i + 1) % line.len()];
                let (dx, dy) = (bx - ax, by - ay);
                let length = (dx * dx + dy * dy).max(1);
                let along = ((px - ax) * dx + (py - ay) * dy).clamp(0, length);
                let ox = px - ax - dx * along / length;
                let oy = py - ay - dy * along / length;
                nearest = nearest.min(ox * ox + oy * oy);
                if (ay > py) != (by > py) && px < ax + dx * (py - ay) / dy {
                    inside = !inside;
                }
            }
            let far = (nearest as u32).isqrt() as i32;
            // Light around it.
            let glow = (256 - far * 256 / (10 * SUB)).max(0);
            over(pixel, 0x00E8_D8FF, 70 * glow / 256 * glow / 256);
            if inside {
                let top = (STAR - y).clamp(0, STAR) * 70 / STAR;
                let shine = if x + y / 2 < STAR * 3 / 5 { 34 } else { 0 };
                over(pixel, 0x00FF_FFFF, 24 + top + shine);
            }
            let down = (y * 255 / STAR) as u8;
            let color = lerp_color(0x00FF_FFFF, 0x00FF_CF70, down);
            over(pixel, color, (cover(far - 2 * SUB) * 255) >> 8);
        }
    }
    Ok(overlay)
}
