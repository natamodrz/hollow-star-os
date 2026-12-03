//! Pure-integer frosted blur, fixed-point easing animations, and Arc-Sharp rasterizers.

use crate::theme::{ArcSharpStyle, CornerStyle};

/// Fixed-point `1.0` scale (`Q16.16` normalized parameter `0..=65536`).
pub const Q16_ONE: u32 = 65_536;

/// Mutable `XRGB8888` pixel surface descriptor.
pub struct SurfaceMut<'a> {
    pub pixels: &'a mut [u32],
    pub width: usize,
    pub height: usize,
}

impl<'a> SurfaceMut<'a> {
    pub fn new(pixels: &'a mut [u32], width: usize, height: usize) -> Self {
        Self {
            pixels,
            width,
            height,
        }
    }
}

/// Axis-aligned pixel rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    pub const fn is_empty(self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    /// Common part. Never has a negative size.
    pub fn intersect(self, other: Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let right = (self.x + self.w).min(other.x + other.w);
        let bottom = (self.y + self.h).min(other.y + other.h);
        Self::new(x, y, (right - x).max(0), (bottom - y).max(0))
    }

    /// Smallest rectangle that contains both. Empty ones do not count.
    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let right = (self.x + self.w).max(other.x + other.w);
        let bottom = (self.y + self.h).max(other.y + other.h);
        Self::new(x, y, right - x, bottom - y)
    }

    /// Larger by `border` on each side.
    pub const fn grow(self, border: i32) -> Self {
        let size = 2 * border;
        Self::new(
            self.x - border,
            self.y - border,
            self.w + size,
            self.h + size,
        )
    }
}

/// Linearly interpolates between `c0` and `c1` (`XRGB8888`), where `t` is `0..=255`.
#[inline]
pub const fn lerp_color(c0: u32, c1: u32, t: u8) -> u32 {
    let t32 = t as u32;
    let inv = 255 - t32;
    let r = ((((c0 >> 16) & 0xFF) * inv) + (((c1 >> 16) & 0xFF) * t32) + 127) / 255;
    let g = ((((c0 >> 8) & 0xFF) * inv) + (((c1 >> 8) & 0xFF) * t32) + 127) / 255;
    let b = (((c0 & 0xFF) * inv) + ((c1 & 0xFF) * t32) + 127) / 255;
    (r << 16) | (g << 8) | b
}

/// Cubic ease-out animation curve (`1 - (1 - t)^3`) in `0..=65536` fixed-point.
pub const fn ease_out_cubic(t_q16: u32) -> u32 {
    let t = if t_q16 > Q16_ONE { Q16_ONE } else { t_q16 };
    let inv = (Q16_ONE - t) as u64;
    let inv2 = (inv * inv) >> 16;
    let inv3 = (inv2 * inv) >> 16;
    Q16_ONE - (inv3 as u32)
}

/// Quadratic ease-in-out animation curve in `0..=65536` fixed-point.
pub const fn ease_in_out_quad(t_q16: u32) -> u32 {
    let t = if t_q16 > Q16_ONE { Q16_ONE } else { t_q16 } as u64;
    if t < (Q16_ONE as u64) / 2 {
        ((2 * t * t) >> 16) as u32
    } else {
        let inv = (Q16_ONE as u64) - t;
        Q16_ONE - (((2 * inv * inv) >> 16) as u32)
    }
}

/// Applies a fast 2-pass integer box blur over `rect` inside `surf`.
///
/// Requires a caller-provided `scratch` slice of length at least `cw * ch`
/// so no heap allocation is needed inside `#![no_std]` Ring-3 servers.
pub fn box_blur_region(surf: &mut SurfaceMut<'_>, rect: Rect, radius: usize, scratch: &mut [u32]) {
    if radius == 0 || surf.width == 0 || surf.height == 0 || rect.w <= 0 || rect.h <= 0 {
        return;
    }
    let rx = rect.x.max(0) as usize;
    let ry = rect.y.max(0) as usize;
    let x1 = (rect.x + rect.w).max(0).min(surf.width as i32) as usize;
    let y1 = (rect.y + rect.h).max(0).min(surf.height as i32) as usize;
    if rx >= x1 || ry >= y1 {
        return;
    }
    let cw = x1 - rx;
    let ch = y1 - ry;
    if surf.pixels.len() < surf.width * surf.height || scratch.len() < cw * ch {
        return;
    }

    let r = radius as isize;
    for py in 0..ch {
        let row_off = (ry + py) * surf.width;
        let out_off = py * cw;
        for px in 0..cw {
            let mut sr = 0u32;
            let mut sg = 0u32;
            let mut sb = 0u32;
            let mut count = 0u32;
            let sx0 = (px as isize - r).max(0) as usize;
            let sx1 = (px as isize + r).min((cw - 1) as isize) as usize;
            for sx in sx0..=sx1 {
                let c = surf.pixels[row_off + rx + sx];
                sr += (c >> 16) & 0xFF;
                sg += (c >> 8) & 0xFF;
                sb += c & 0xFF;
                count += 1;
            }
            scratch[out_off + px] = ((sr / count) << 16) | ((sg / count) << 8) | (sb / count);
        }
    }

    for py in 0..ch {
        let row_off = (ry + py) * surf.width;
        let sy0 = (py as isize - r).max(0) as usize;
        let sy1 = (py as isize + r).min((ch - 1) as isize) as usize;
        for px in 0..cw {
            let mut sr = 0u32;
            let mut sg = 0u32;
            let mut sb = 0u32;
            let mut count = 0u32;
            for sy in sy0..=sy1 {
                let c = scratch[sy * cw + px];
                sr += (c >> 16) & 0xFF;
                sg += (c >> 8) & 0xFF;
                sb += c & 0xFF;
                count += 1;
            }
            surf.pixels[row_off + rx + px] =
                ((sr / count) << 16) | ((sg / count) << 8) | (sb / count);
        }
    }
}

/// Blurs `rect` and tints it with `tint` at opacity `alpha` (`0..=255`) for frosted glass panels.
pub fn blur_tinted_panel(
    surf: &mut SurfaceMut<'_>,
    rect: Rect,
    radius: usize,
    tint: u32,
    alpha: u8,
    scratch: &mut [u32],
) {
    box_blur_region(surf, rect, radius, scratch);
    let rx = rect.x.max(0) as usize;
    let ry = rect.y.max(0) as usize;
    let x1 = (rect.x + rect.w).max(0).min(surf.width as i32) as usize;
    let y1 = (rect.y + rect.h).max(0).min(surf.height as i32) as usize;
    if rx >= x1 || ry >= y1 || surf.pixels.len() < surf.width * surf.height {
        return;
    }
    for py in ry..y1 {
        let row = &mut surf.pixels[py * surf.width..py * surf.width + surf.width];
        for px_mut in &mut row[rx..x1] {
            *px_mut = lerp_color(*px_mut, tint, alpha);
        }
    }
}

/// Checks whether local coordinate `(lx, ly)` inside a `(w, h)` box lies within an `ArcSharpStyle` silhouette.
pub fn point_in_arc_sharp(lx: i32, ly: i32, w: i32, h: i32, style: ArcSharpStyle) -> bool {
    if lx < 0 || ly < 0 || lx >= w || ly >= h {
        return false;
    }
    corner_contains(lx, ly, style.top_left)
        && corner_contains(w - 1 - lx, ly, style.top_right)
        && corner_contains(w - 1 - lx, h - 1 - ly, style.bottom_right)
        && corner_contains(lx, h - 1 - ly, style.bottom_left)
}

const fn corner_contains(dx: i32, dy: i32, corner: CornerStyle) -> bool {
    match corner {
        CornerStyle::Rounded(r_u16) => {
            let r = r_u16 as i32;
            if dx >= r || dy >= r {
                return true;
            }
            let cx = r - 1 - dx;
            let cy = r - 1 - dy;
            cx * cx + cy * cy <= r * r
        }
        CornerStyle::Sharp => true,
    }
}

/// Draws an Arc-Sharp desktop panel with border into `surf`.
pub fn draw_arc_sharp_panel(
    surf: &mut SurfaceMut<'_>,
    rect: Rect,
    style: ArcSharpStyle,
    fill: u32,
    border: u32,
) {
    if rect.w <= 0 || rect.h <= 0 || surf.pixels.len() < surf.width * surf.height {
        return;
    }
    for ly in 0..rect.h {
        let py = rect.y + ly;
        if py < 0 || py >= surf.height as i32 {
            continue;
        }
        for lx in 0..rect.w {
            let px = rect.x + lx;
            if px < 0 || px >= surf.width as i32 {
                continue;
            }
            if point_in_arc_sharp(lx, ly, rect.w, rect.h, style) {
                let is_edge = !point_in_arc_sharp(lx - 1, ly, rect.w, rect.h, style)
                    || !point_in_arc_sharp(lx + 1, ly, rect.w, rect.h, style)
                    || !point_in_arc_sharp(lx, ly - 1, rect.w, rect.h, style)
                    || !point_in_arc_sharp(lx, ly + 1, rect.w, rect.h, style);
                surf.pixels[(py as usize) * surf.width + (px as usize)] =
                    if is_edge { border } else { fill };
            }
        }
    }
}

/// Draws the 5-pointed **Hollow Star** emblem using smooth concave quadratic Bezier arcs
/// that join cleanly at crisp, sharp outer star tips (matching the new logo aesthetic).
pub fn draw_arc_star(
    surf: &mut SurfaceMut<'_>,
    cx: i32,
    cy: i32,
    r_outer: i32,
    color_primary: u32,
    color_highlight: u32,
) {
    if r_outer <= 2 || surf.pixels.len() < surf.width * surf.height {
        return;
    }
    const TIPS: [(i32, i32); 5] = [(0, -256), (243, -79), (150, 207), (-150, 207), (-243, -79)];
    const CTRL: [(i32, i32); 5] = [(58, -80), (94, 31), (0, 98), (-94, 31), (-58, -80)];

    for i in 0..5 {
        let next = (i + 1) % 5;
        let p0x = cx + (TIPS[i].0 * r_outer) / 256;
        let p0y = cy + (TIPS[i].1 * r_outer) / 256;
        let p1x = cx + (CTRL[i].0 * r_outer) / 256;
        let p1y = cy + (CTRL[i].1 * r_outer) / 256;
        let p2x = cx + (TIPS[next].0 * r_outer) / 256;
        let p2y = cy + (TIPS[next].1 * r_outer) / 256;

        let mut prev_x = p0x;
        let mut prev_y = p0y;
        for step in 1..=32 {
            let t = step;
            let inv = 32 - t;
            let qx = (inv * inv * p0x + 2 * inv * t * p1x + t * t * p2x) / 1024;
            let qy = (inv * inv * p0y + 2 * inv * t * p1y + t * t * p2y) / 1024;
            let grad_t = (((i as i32) * 32 + step) * 255 / 160) as u8;
            let col = lerp_color(color_primary, color_highlight, grad_t);
            draw_line(surf, prev_x, prev_y, qx, qy, col);
            prev_x = qx;
            prev_y = qy;
        }
    }
}

fn draw_line(surf: &mut SurfaceMut<'_>, mut x0: i32, mut y0: i32, x1: i32, y1: i32, color: u32) {
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut err = dx + dy;
    loop {
        if x0 >= 0 && y0 >= 0 && (x0 as usize) < surf.width && (y0 as usize) < surf.height {
            surf.pixels[(y0 as usize) * surf.width + (x0 as usize)] = color;
        }
        if x0 == x1 && y0 == y1 {
            break;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{ACCENT_AMBER, ACCENT_YELLOW, BG, BORDER, PANEL};

    #[test]
    fn lerp_and_easing_curves_are_monotonic() {
        assert_eq!(lerp_color(ACCENT_YELLOW, ACCENT_AMBER, 0), ACCENT_YELLOW);
        assert_eq!(lerp_color(ACCENT_YELLOW, ACCENT_AMBER, 255), ACCENT_AMBER);

        assert_eq!(ease_out_cubic(0), 0);
        assert_eq!(ease_out_cubic(Q16_ONE), Q16_ONE);
        assert!(ease_out_cubic(Q16_ONE / 2) > Q16_ONE / 2);

        assert_eq!(ease_in_out_quad(0), 0);
        assert_eq!(ease_in_out_quad(Q16_ONE / 2), Q16_ONE / 2);
        assert_eq!(ease_in_out_quad(Q16_ONE), Q16_ONE);
    }

    #[test]
    fn blur_smooths_sharp_impulse_and_preserves_bounds() {
        let mut buf = [0u32; 16 * 16];
        buf[8 * 16 + 8] = 0x00FF_FFFF;
        let mut scratch = [0u32; 16 * 16];
        let mut surf = SurfaceMut::new(&mut buf, 16, 16);

        blur_tinted_panel(&mut surf, Rect::new(4, 4, 8, 8), 2, PANEL, 64, &mut scratch);
        assert!(surf.pixels[8 * 16 + 8] < 0x00FF_FFFF);
        assert!(surf.pixels[8 * 16 + 9] > 0);
    }

    #[test]
    fn rounded_and_sharp_panels_have_no_concave_corner_bites() {
        let style = ArcSharpStyle::desktop_window();
        assert!(!point_in_arc_sharp(0, 0, 80, 60, style));
        assert!(point_in_arc_sharp(8, 0, 80, 60, style));
        assert!(point_in_arc_sharp(0, 8, 80, 60, style));
        assert!(point_in_arc_sharp(40, 30, 80, 60, style));

        let sharp = ArcSharpStyle::sharp();
        assert!(point_in_arc_sharp(0, 0, 80, 60, sharp));

        let mut fb = [BG; 96 * 64];
        let mut surf = SurfaceMut::new(&mut fb, 96, 64);
        draw_arc_sharp_panel(&mut surf, Rect::new(4, 2, 80, 60), style, PANEL, BORDER);
        draw_arc_star(&mut surf, 48, 32, 20, ACCENT_YELLOW, ACCENT_AMBER);
        assert!(surf.pixels.iter().any(|&px| px == PANEL));
        assert!(surf.pixels.iter().any(|&px| px == BORDER));
        assert!(
            surf.pixels
                .iter()
                .any(|&px| px != BG && px != PANEL && px != BORDER)
        );
    }
}
