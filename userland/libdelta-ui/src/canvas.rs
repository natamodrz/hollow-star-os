//! Drawing into 32-bit pixels, limited to a rectangle.

use crate::font::{self, Font};
use crate::icons::{Icon, Pixel};
use crate::theme::chosen;
use crate::ttf::{Rasterizer, TrueType};
use crate::{Rect, blur, lerp_color};

/// Horizontal text alignment inside an area.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Canvas<'a> {
    pixels: &'a mut [u32],
    width: i32,
    height: i32,
    clip: Rect,
}

impl<'a> Canvas<'a> {
    /// Uses as many rows as `pixels` has.
    pub fn new(pixels: &'a mut [u32], width: usize) -> Self {
        let height = pixels.len() / width.max(1);
        let (width, height) = (width as i32, height as i32);
        Self {
            pixels,
            width,
            height,
            clip: Rect::new(0, 0, width, height),
        }
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// All pixels, row after row, for programs that draw them one by one. The clip does not
    /// apply.
    pub fn pixels_mut(&mut self) -> &mut [u32] {
        self.pixels
    }

    /// Where all pixels begin in memory, and how many there are.
    #[cfg(target_os = "none")]
    pub(crate) fn place(&self) -> (*const u32, usize) {
        (self.pixels.as_ptr(), self.pixels.len())
    }

    pub fn clip(&self) -> Rect {
        self.clip
    }

    /// Draws only inside `area` from now on.
    pub fn set_clip(&mut self, area: Rect) {
        self.clip = area.intersect(Rect::new(0, 0, self.width, self.height));
    }

    /// Pixels of row `y` from `x0` to `x1` that may be drawn, and where they start.
    fn row(&mut self, y: i32, x0: i32, x1: i32) -> (i32, &mut [u32]) {
        let clip = self.clip;
        let (x0, x1) = (x0.max(clip.x), x1.min(clip.x + clip.w));
        if y < clip.y || y >= clip.y + clip.h || x0 >= x1 {
            return (x0, &mut []);
        }
        let start = y * self.width;
        let pixels = &mut self.pixels[(start + x0) as usize..(start + x1) as usize];
        (x0, pixels)
    }

    pub fn fill(&mut self, area: Rect, color: u32) {
        let color = chosen(color);
        let area = area.intersect(self.clip);
        for y in area.y..area.y + area.h {
            self.row(y, area.x, area.x + area.w).1.fill(color);
        }
    }

    /// Covers `area` with a color. `alpha` 255 hides what was there.
    pub fn tint(&mut self, area: Rect, color: u32, alpha: u8) {
        let color = chosen(color);
        let area = area.intersect(self.clip);
        for y in area.y..area.y + area.h {
            for pixel in self.row(y, area.x, area.x + area.w).1 {
                *pixel = lerp_color(*pixel, color, alpha);
            }
        }
    }

    /// Fills a rectangle with rounded corners. `alpha` 255 hides what was there.
    pub fn rounded(&mut self, area: Rect, radius: i32, color: u32, alpha: u8) {
        self.rounded_parts(area, [radius; 2], color, alpha);
    }

    /// Like [`Self::rounded`], with separate radii for the corners at the top and at the bottom.
    pub fn rounded_parts(&mut self, area: Rect, radii: [i32; 2], color: u32, alpha: u8) {
        crate::press::note(area, radii[0], color, alpha);
        let color = chosen(color);
        let visible = area.intersect(self.clip);
        for y in visible.y..visible.y + visible.h {
            let (from_top, from_bottom) = (y - area.y, area.y + area.h - 1 - y);
            let (distance, radius) = if from_top < radii[0] {
                (from_top, radii[0])
            } else {
                (from_bottom, radii[1])
            };
            if distance >= radius {
                let (_, row) = self.row(y, area.x, area.x + area.w);
                if alpha == 255 {
                    row.fill(color);
                } else {
                    for pixel in row {
                        *pixel = lerp_color(*pixel, color, alpha);
                    }
                }
                continue;
            }
            let (x0, row) = self.row(y, area.x, area.x + area.w);
            for (i, pixel) in row.iter_mut().enumerate() {
                let x = x0 + i as i32 - area.x;
                let coverage = corner(x.min(area.w - 1 - x), distance, radius);
                *pixel = lerp_color(
                    *pixel,
                    color,
                    (u32::from(coverage) * u32::from(alpha) / 255) as u8,
                );
            }
        }
    }

    /// Picture of frosted glass for [`Self::glass`], made from what is below, which must have been
    /// drawn. Both buffers need room for the area. Returns whether that worked.
    pub fn frost(
        &self,
        area: Rect,
        color: u32,
        (alpha, radius): (u8, usize),
        glass: &mut [u32],
        scratch: &mut [u32],
    ) -> bool {
        let size = (area.w * area.h) as usize;
        let whole = area.intersect(Rect::new(0, 0, self.width, self.height)) == area;
        let Some(glass) = glass.get_mut(..size).filter(|_| whole) else {
            return false;
        };
        let color = chosen(color);
        #[cfg(target_os = "none")]
        if crate::host::frost(self, area, color, (alpha, radius), glass) {
            return true;
        }
        self.save(area, glass);
        blur(glass, scratch, area.w as usize, radius);
        for pixel in glass {
            *pixel = lerp_color(*pixel, color, alpha);
        }
        true
    }

    /// Draws the picture of [`Self::frost`] with round corners.
    pub fn glass(&mut self, area: Rect, radius: i32, glass: &[u32]) {
        self.glass_parts(area, [radius; 2], glass);
    }

    /// Like [`Self::glass`], with separate radii for the corners at the top and at the bottom.
    pub fn glass_parts(&mut self, area: Rect, radii: [i32; 2], glass: &[u32]) {
        let visible = area.intersect(self.clip);
        if visible.is_empty() || glass.len() < (area.w * area.h) as usize {
            return;
        }
        for y in visible.y..visible.y + visible.h {
            let (from_top, from_bottom) = (y - area.y, area.y + area.h - 1 - y);
            let (distance, radius) = if from_top < radii[0] {
                (from_top, radii[0])
            } else {
                (from_bottom, radii[1])
            };
            let start = ((y - area.y) * area.w + visible.x - area.x) as usize;
            let (x0, row) = self.row(y, area.x, area.x + area.w);
            let source = &glass[start..start + row.len()];
            if distance >= radius {
                row.copy_from_slice(source);
                continue;
            }
            for (i, (pixel, new)) in row.iter_mut().zip(source).enumerate() {
                let x = x0 + i as i32 - area.x;
                let coverage = corner(x.min(area.w - 1 - x), distance, radius);
                *pixel = lerp_color(*pixel, *new, coverage);
            }
        }
    }

    /// Copies an area, which must be inside the picture.
    pub fn save(&self, area: Rect, copy: &mut [u32]) {
        let rows = copy.chunks_exact_mut(area.w.max(1) as usize);
        for (y, row) in (area.y..area.y + area.h).zip(rows) {
            let start = (y * self.width + area.x) as usize;
            row.copy_from_slice(&self.pixels[start..start + row.len()]);
        }
    }

    /// Removes what was drawn since [`Self::save`].
    pub fn restore(&mut self, area: Rect, copy: &[u32]) {
        let rows = copy.chunks_exact(area.w.max(1) as usize);
        for (y, row) in (area.y..area.y + area.h).zip(rows) {
            let start = (y * self.width + area.x) as usize;
            self.pixels[start..start + row.len()].copy_from_slice(row);
        }
    }

    /// Makes what was drawn since [`Self::save`] transparent.
    pub fn fade(&mut self, area: Rect, copy: &[u32], alpha: u8) {
        let rows = copy.chunks_exact(area.w.max(1) as usize);
        for (y, row) in (area.y..area.y + area.h).zip(rows) {
            let start = (y * self.width + area.x) as usize;
            for (pixel, old) in self.pixels[start..].iter_mut().zip(row) {
                *pixel = lerp_color(*old, *pixel, alpha);
            }
        }
    }

    /// One pixel wide frame.
    pub fn frame(&mut self, area: Rect, color: u32) {
        let Rect { x, y, w, h } = area;
        self.fill(Rect::new(x, y, w, 1), color);
        self.fill(Rect::new(x, y + h - 1, w, 1), color);
        self.fill(Rect::new(x, y, 1, h), color);
        self.fill(Rect::new(x + w - 1, y, 1, h), color);
    }

    /// One pixel wide frame with rounded corners.
    pub fn outline(&mut self, area: Rect, radius: i32, color: u32) {
        let Rect { x, y, w, h } = area;
        self.fill(Rect::new(x + radius, y, w - 2 * radius, 1), color);
        self.fill(Rect::new(x + radius, y + h - 1, w - 2 * radius, 1), color);
        self.fill(Rect::new(x, y + radius, 1, h - 2 * radius), color);
        self.fill(Rect::new(x + w - 1, y + radius, 1, h - 2 * radius), color);
        for i in 0..radius * radius {
            let (dx, dy) = (i % radius, i / radius);
            let inner = match (dx, dy) {
                (0, _) | (_, 0) => 0,
                _ => corner(dx - 1, dy - 1, radius - 1),
            };
            let coverage = corner(dx, dy, radius).saturating_sub(inner);
            for x in [x + dx, x + w - 1 - dx] {
                for y in [y + dy, y + h - 1 - dy] {
                    self.tint(Rect::new(x, y, 1, 1), color, coverage);
                }
            }
        }
    }

    /// Copies an image that has rows of `width` pixels.
    pub fn image(&mut self, x: i32, y: i32, pixels: &[u32], width: usize) {
        for (i, source) in pixels.chunks_exact(width.max(1)).enumerate() {
            let (x0, row) = self.row(y + i as i32, x, x + width as i32);
            let skip = (x0 - x) as usize;
            if !row.is_empty() {
                row.copy_from_slice(&source[skip..skip + row.len()]);
            }
        }
    }

    /// Draws a line of text with its capital letters starting at `y`, and returns where it ends.
    pub fn text(&mut self, font: &Font, x: i32, y: i32, text: &str, color: u32) -> i32 {
        let color = chosen(color);
        let mut x = x;
        for glyph in text.chars().filter_map(|c| font.glyph(c)) {
            let top = y + font.capitals - glyph.top;
            let rows = font.pixels(glyph).chunks_exact(glyph.width.max(1));
            for (i, coverage) in rows.enumerate() {
                let left = x + glyph.left;
                let (x0, row) = self.row(top + i as i32, left, left + glyph.width as i32);
                let visible = coverage.iter().skip((x0 - left) as usize);
                for (pixel, coverage) in row.iter_mut().zip(visible) {
                    if *coverage > 0 {
                        *pixel = lerp_color(*pixel, color, *coverage);
                    }
                }
            }
            x += glyph.advance;
        }
        x
    }

    pub fn text_centered(&mut self, font: &Font, area: Rect, text: &str, color: u32) {
        if !text.contains('\n') && font.width(text) <= area.w {
            let x = area.x + (area.w - font.width(text)) / 2;
            self.text(font, x, area.y + (area.h - font.capitals) / 2, text, color);
            return;
        }
        let pad = if area.w > 24 { 4 } else { 0 };
        let area = Rect::new(area.x + pad, area.y, (area.w - 2 * pad).max(1), area.h);
        self.text_wrapped(font, area, text, color, Align::Center);
    }

    /// Vertical distance between wrapped baselines in `font`.
    pub fn line_step(font: &Font) -> i32 {
        font.capitals + (font.capitals / 2).max(6)
    }

    /// Height in pixels needed to wrap `text` within `width`.
    pub fn wrapped_height(font: &Font, width: i32, text: &str) -> i32 {
        let (step, _, lines) = wrapped_metrics(font, Rect::new(0, 0, width, i32::MAX / 2), text);
        lines as i32 * step
    }

    /// Draws `text` wrapped at spaces to stay inside `area`, returning the vertical height used.
    ///
    /// A single word wider than `area.w` is split at a character boundary, or ends with `…` when
    /// `area.h` only has room for one line.
    pub fn text_wrapped(
        &mut self,
        font: &Font,
        area: Rect,
        text: &str,
        color: u32,
        align: Align,
    ) -> i32 {
        let (step, max_lines, count) = wrapped_metrics(font, area, text);
        if count == 0 {
            return 0;
        }
        let one_line = max_lines == 1;
        let block_h = (count as i32 - 1) * step + font.capitals;
        let mut y = match align {
            Align::Center => area.y + ((area.h - block_h) / 2).max(0),
            Align::Left | Align::Right => area.y,
        };
        let mut rest = text;
        let ellipsis_w = font.width("…");
        for _ in 0..count {
            let (line, next, ellipsis) = wrap_next(font, rest, area.w, one_line);
            let line_w = font.width(line) + if ellipsis { ellipsis_w } else { 0 };
            let x = match align {
                Align::Left => area.x,
                Align::Center => area.x + (area.w - line_w) / 2,
                Align::Right => area.x + area.w - line_w,
            };
            let end_x = self.text(font, x, y, line, color);
            if ellipsis {
                self.text(font, end_x, y, "…", color);
            }
            y += step;
            rest = next;
        }
        count as i32 * step
    }

    /// Draws a line of text in a TrueType font, `size` pixels to the em, with its baseline at
    /// `baseline`. Returns where it ends.
    #[allow(clippy::too_many_arguments)]
    pub fn ttf_text(
        &mut self,
        font: &TrueType,
        raster: &mut Rasterizer,
        x: i32,
        baseline: i32,
        size: f32,
        text: &str,
        color: u32,
    ) -> i32 {
        let color = chosen(color);
        let mut pen = x as f32;
        for character in text.chars() {
            let whole = pen as i32;
            let glyph = font.glyph(character);
            let Some(drawn) = raster.draw(font, glyph, size, pen - whole as f32) else {
                continue;
            };
            let rows =
                raster.coverage[..drawn.width * drawn.height].chunks_exact(drawn.width.max(1));
            for (i, coverage) in rows.enumerate() {
                let left = whole + drawn.left;
                let (x0, row) = self.row(
                    baseline - drawn.top + i as i32,
                    left,
                    left + drawn.width as i32,
                );
                let visible = coverage.iter().skip((x0 - left) as usize);
                for (pixel, coverage) in row.iter_mut().zip(visible) {
                    if *coverage > 0 {
                        *pixel = lerp_color(*pixel, color, *coverage);
                    }
                }
            }
            pen += drawn.advance;
        }
        pen as i32
    }

    /// Width of a text in a TrueType font, in pixels.
    pub fn ttf_width(font: &TrueType, size: f32, text: &str) -> i32 {
        let scale = size / font.units_per_em();
        let units: u32 = text
            .chars()
            .map(|c| u32::from(font.advance(font.glyph(c))))
            .sum();
        (units as f32 * scale) as i32
    }

    /// Draws `0xAARRGGBB` pixels with per-pixel alpha, clipped to the canvas.
    pub fn argb(&mut self, x: i32, y: i32, w: i32, h: i32, pixels: &[u32]) {
        if w <= 0 || h <= 0 {
            return;
        }
        for row_idx in 0..h {
            let src_start = (row_idx * w) as usize;
            let Some(src) = pixels.get(src_start..src_start + w as usize) else {
                break;
            };
            let (x0, row) = self.row(y + row_idx, x, x + w);
            let visible = src.iter().skip((x0 - x) as usize);
            for (dst, &px) in row.iter_mut().zip(visible) {
                let alpha = (px >> 24) as u8;
                if alpha == 255 {
                    *dst = px & 0x00FF_FFFF;
                } else if alpha > 0 {
                    *dst = lerp_color(*dst, px & 0x00FF_FFFF, alpha);
                }
            }
        }
    }

    /// Draws an icon with the given height, which must be one of its sizes.
    pub fn icon(&mut self, icon: &Icon, x: i32, y: i32, size: i32) {
        self.faded_icon(icon, x, y, size, 255);
    }

    /// Like [`Self::icon`]. `alpha` 0 shows nothing.
    pub fn faded_icon(&mut self, icon: &Icon, x: i32, y: i32, size: i32, alpha: u8) {
        let pixels = icon.pixels(size);
        for (i, source) in pixels.chunks_exact(size.max(1) as usize).enumerate() {
            let (x0, row) = self.row(y + i as i32, x, x + size);
            let visible = source.iter().skip((x0 - x) as usize);
            for (pixel, [red, green, blue, coverage]) in row.iter_mut().zip(visible) {
                let coverage = (u32::from(*coverage) * u32::from(alpha) / 255) as u8;
                if coverage > 0 {
                    let color = u32::from_be_bytes([0, *red, *green, *blue]);
                    *pixel = lerp_color(*pixel, color, coverage);
                }
            }
        }
    }

    /// Draws an icon in any size up to its largest one.
    pub fn scaled_icon(&mut self, icon: &Icon, area: Rect) {
        if !icon.pixels(area.w).is_empty() {
            return self.icon(icon, area.x, area.y, area.w);
        }
        let (side, source) = icon.largest();
        self.scaled_pixels(area, side, source);
    }

    /// Draws a square picture, `side` pixels wide, in the size of `area`.
    pub fn scaled_pixels(&mut self, area: Rect, side: i32, source: &[Pixel]) {
        let size = area.w;
        if size <= 0 || source.len() < (side * side) as usize {
            return;
        }
        // Pixels of the icon below one pixel of the screen, and how much of them.
        let below = |at: i32| {
            let (start, end) = (at * side, (at + 1) * side);
            let part = move |i: i32| end.min((i + 1) * size) - start.max(i * size);
            (start / size..(end + size - 1) / size).map(move |i| (i, part(i) as u32))
        };
        for y in 0..size {
            let (x0, row) = self.row(area.y + y, area.x, area.x + size);
            for (x, pixel) in (x0 - area.x..).zip(row) {
                let (mut color, mut coverage) = ([0; 3], 0);
                for (from_y, part_y) in below(y) {
                    for (from_x, part_x) in below(x) {
                        let [parts @ .., alpha] = source[(from_y * side + from_x) as usize];
                        let weight = part_x * part_y * u32::from(alpha);
                        coverage += weight;
                        for (sum, part) in color.iter_mut().zip(parts) {
                            *sum += weight * u32::from(part);
                        }
                    }
                }
                if coverage > 0 {
                    let [red, green, blue] = color.map(|sum| (sum / coverage) as u8);
                    let color = u32::from_be_bytes([0, red, green, blue]);
                    *pixel = lerp_color(*pixel, color, (coverage / (side * side) as u32) as u8);
                }
            }
        }
    }

    /// Draws a tile with a letter, for programs without an icon. It looks like the drawn icons.
    pub fn letter_icon(&mut self, area: Rect, letter: char, color: u32) {
        let size = area.w;
        let edge = size / 24;
        let tile = Rect::new(
            area.x + edge,
            area.y + edge,
            size - 2 * edge,
            size - 2 * edge,
        );
        if tile.w <= 0 {
            return;
        }
        let radius = (size * 10 / 48).max(1);
        // Lighter at the top, like the others.
        for y in 0..tile.h {
            let shade = (70 * y / tile.h) as u8;
            let color = lerp_color(color, 0, shade);
            let from_edge = y.min(tile.h - 1 - y);
            let (x0, row) = self.row(tile.y + y, tile.x, tile.x + tile.w);
            for (x, pixel) in (x0 - tile.x..).zip(row) {
                let coverage = match from_edge < radius {
                    true => corner(x.min(tile.w - 1 - x), from_edge, radius),
                    false => 255,
                };
                *pixel = lerp_color(*pixel, color, coverage);
            }
        }
        let font = &font::LOGO;
        let Some(glyph) = font.glyph(letter) else {
            return;
        };
        let (wide, high) = (glyph.width as i32, glyph.height as i32);
        let source = font.pixels(glyph);
        // Capitals have half the height of the tile. In parts of `font.capitals * 2`.
        let whole = font.capitals * 2;
        let (w, h) = (wide * size / whole, high * size / whole);
        let (left, top) = (area.x + (size - w) / 2, area.y + (size - h) / 2);
        let below = |at: i32, most: i32| {
            let (start, end) = (at * whole, (at + 1) * whole);
            let part = move |i: i32| end.min((i + 1) * size) - start.max(i * size);
            (start / size..((end + size - 1) / size).min(most)).map(move |i| (i, part(i)))
        };
        for y in 0..=h {
            let (x0, row) = self.row(top + y, left, left + w + 1);
            for (x, pixel) in (x0 - left..).zip(row) {
                let mut sum = 0;
                for (from_y, part_y) in below(y, high) {
                    for (from_x, part_x) in below(x, wide) {
                        let coverage = source[(from_y * wide + from_x) as usize];
                        sum += part_x * part_y * i32::from(coverage);
                    }
                }
                *pixel = lerp_color(*pixel, 0x00FF_FFFF, (sum / (whole * whole)) as u8);
            }
        }
    }

    /// Draws a square picture, `side` pixels wide, in a smaller size and with round corners.
    pub fn scaled_picture(&mut self, area: Rect, radius: i32, picture: &[u32], side: i32) {
        let size = area.w;
        if size <= 0 || picture.len() < (side * side) as usize {
            return;
        }
        let visible = area.intersect(self.clip);
        for y in visible.y - area.y..visible.y - area.y + visible.h {
            let (x0, row) = self.row(area.y + y, area.x, area.x + size);
            for (x, pixel) in (x0 - area.x..).zip(row) {
                let (mut sum, mut count) = ([0; 3], 0);
                let below =
                    |at: i32| at * side / size..((at + 1) * side / size).max(at * side / size + 1);
                for from_y in below(y) {
                    for from_x in below(x) {
                        let color = picture[(from_y * side + from_x) as usize].to_be_bytes();
                        for (sum, part) in sum.iter_mut().zip(&color[1..]) {
                            *sum += u32::from(*part);
                        }
                        count += 1;
                    }
                }
                let [red, green, blue] = sum.map(|sum| (sum / count) as u8);
                let color = u32::from_be_bytes([0, red, green, blue]);
                let from_side = |at: i32| at.min(size - 1 - at);
                *pixel = lerp_color(*pixel, color, corner(from_side(x), from_side(y), radius));
            }
        }
    }

    /// Like [`Self::icon`] with other colors instead of red, green and blue.
    pub fn colored_icon(&mut self, icon: &Icon, x: i32, y: i32, size: i32, colors: [u32; 3]) {
        let colors = colors.map(|color| chosen(color).to_be_bytes());
        let pixels = icon.pixels(size);
        for (i, source) in pixels.chunks_exact(size.max(1) as usize).enumerate() {
            let (x0, row) = self.row(y + i as i32, x, x + size);
            let visible = source.iter().skip((x0 - x) as usize);
            for (pixel, [parts @ .., coverage]) in row.iter_mut().zip(visible) {
                if *coverage == 0 {
                    continue;
                }
                let mixed = core::array::from_fn(|i| {
                    let parts = parts.iter().zip(&colors);
                    let sum: u32 = parts.map(|(p, c)| u32::from(*p) * u32::from(c[i])).sum();
                    (sum / 255).min(255) as u8
                });
                *pixel = lerp_color(*pixel, u32::from_be_bytes(mixed), *coverage);
            }
        }
    }

    /// Draws the soft shadow of an icon, a little below it and to the right. Nothing is drawn where
    /// the icon is. `size` is at most [`Self::LARGEST_SHADOW`].
    pub fn icon_shadow(&mut self, icon: &Icon, x: i32, y: i32, size: i32, strength: u8) {
        const SIDE: usize = Canvas::LARGEST_SHADOW as usize + 2 * REACH;
        const REACH: usize = 5;
        let pixels = icon.pixels(size);
        let (wide, size) = (size, size.max(1) as usize);
        if size > Self::LARGEST_SHADOW as usize || pixels.len() < size * size {
            return;
        }
        let blur = (size / 14).clamp(1, REACH);
        let side = size + 2 * blur;
        // Each pixel gets the middle of those around it, first across and then down.
        let mut across = [0u16; SIDE * SIDE];
        for (row, line) in across.chunks_exact_mut(side).take(size).enumerate() {
            for (column, sum) in line.iter_mut().enumerate() {
                let near = column.saturating_sub(2 * blur)..(column + 1).min(size);
                *sum = near.map(|i| u16::from(pixels[row * size + i][3])).sum();
            }
        }
        let down = wide / 16 + 1;
        let whole = ((2 * blur + 1) * (2 * blur + 1)) as u32 * 255;
        for row in 0..side {
            let near = row.saturating_sub(2 * blur)..(row + 1).min(size);
            let (left, top) = (x + down - blur as i32, y + down + row as i32 - blur as i32);
            let (x0, line) = self.row(top, left, left + side as i32);
            for (column, pixel) in ((x0 - left) as usize..).zip(line) {
                let sum: u32 = near
                    .clone()
                    .map(|i| u32::from(across[i * side + column]))
                    .sum();
                let (at_x, at_y) = (left + column as i32 - x, top - y);
                let inside = (0..wide).contains(&at_x) && (0..wide).contains(&at_y);
                let free = match inside {
                    true => 255 - u32::from(pixels[at_y as usize * size + at_x as usize][3]),
                    false => 255,
                };
                let part = sum * u32::from(strength) / whole * free / 255;
                *pixel = lerp_color(*pixel, 0, part as u8);
            }
        }
    }

    pub const LARGEST_SHADOW: i32 = 56;

    /// Like [`Self::colored_icon`], but the inside is of glass in the color `tint`, and the edge is
    /// bright with a thin dark line around it.
    pub fn glass_icon(&mut self, icon: &Icon, x: i32, y: i32, size: i32, tint: u32) {
        const LIGHT: u32 = 0x00FF_FFFF;
        const DARK: u32 = 0x0022_1A44;
        let bright = lerp_color(tint, LIGHT, 200);
        let pixels = icon.pixels(size);
        let coverage = |x: i32, y: i32| {
            let inside = (0..size).contains(&x) && (0..size).contains(&y);
            let pixel = inside.then(|| pixels.get((y * size + x) as usize));
            pixel.flatten().map_or(0, |pixel| pixel[3])
        };
        for row in -1..=size {
            let (x0, line) = self.row(y + row, x - 1, x + size + 1);
            for (column, pixel) in (x0 - x..).zip(line) {
                let near = [(0, -1), (0, 1), (-1, 0), (1, 0)];
                let near = near.map(|(dx, dy)| coverage(column + dx, row + dy));
                let covered = coverage(column, row);
                // A thin dark line outside makes it visible on white.
                let next = u32::from(near.into_iter().max().unwrap_or(0));
                let line = next * (255 - u32::from(covered)) / 255 * 120 / 255;
                *pixel = lerp_color(*pixel, DARK, line as u8);
                if covered == 0 {
                    continue;
                }
                let edge = pixels[(row * size + column) as usize][2];
                // Light falls on the upper left part of it.
                let light = (size * 3 / 2 - row * 2 - column).max(0) * 150 / (size * 3 / 2);
                let glass = lerp_color(tint, LIGHT, light as u8);
                let body = lerp_color(*pixel, glass, (130 + light / 4) as u8);
                let sum: u32 = near.into_iter().map(u32::from).sum();
                let depth = (sum * 3 / 8).min(255) as u8;
                let rim = lerp_color(*pixel, lerp_color(DARK, bright, depth), 240);
                *pixel = lerp_color(*pixel, lerp_color(body, rim, edge), covered);
            }
        }
    }

    /// Draws text with a soft shadow, for pictures as background.
    pub fn shadowed(&mut self, font: &Font, x: i32, y: i32, text: &str, color: u32) {
        self.text(font, x + 1, y + 1, text, 0);
        self.text(font, x, y, text, color);
    }
}

/// Splits off the next line from `rest` fitting within `max_width`.
fn wrap_next<'a>(
    font: &Font,
    rest: &'a str,
    max_width: i32,
    one_line_ellipsis: bool,
) -> (&'a str, &'a str, bool) {
    if rest.is_empty() {
        return ("", "", false);
    }
    let hard = rest.find('\n');
    let paragraph = hard.map_or(rest, |i| &rest[..i]);
    if paragraph.is_empty() {
        return ("", &rest[1..], false);
    }
    if font.width(paragraph) <= max_width {
        let next = hard.map_or("", |i| &rest[i + 1..]);
        return (paragraph, next, false);
    }
    if one_line_ellipsis {
        let ellipsis_w = font.width("…");
        let limit = (max_width - ellipsis_w).max(0);
        let mut w = 0;
        let mut end = 0;
        for (idx, ch) in paragraph.char_indices() {
            let adv = font.glyph(ch).map_or(0, |g| g.advance);
            if w + adv > limit {
                break;
            }
            w += adv;
            end = idx + ch.len_utf8();
        }
        let shown = paragraph[..end].trim_end_matches(' ');
        return (shown, "", ellipsis_w <= max_width);
    }
    let mut w = 0;
    let mut space_start = 0;
    let mut prev_space = false;
    let mut last_space: Option<(usize, usize)> = None;
    for (idx, ch) in paragraph.char_indices() {
        let adv = font.glyph(ch).map_or(0, |g| g.advance);
        if w + adv > max_width {
            if let Some((end, after)) = last_space {
                let trimmed = paragraph[after..].trim_start_matches(' ');
                let consumed = paragraph.len() - trimmed.len();
                let next = if consumed < paragraph.len() {
                    &rest[consumed..]
                } else {
                    hard.map_or("", |i| &rest[i + 1..])
                };
                return (&paragraph[..end], next, false);
            }
            let split = if idx == 0 { ch.len_utf8() } else { idx };
            return (&paragraph[..split], &rest[split..], false);
        }
        w += adv;
        if ch == ' ' {
            if !prev_space {
                space_start = idx;
            }
            prev_space = true;
            if space_start > 0 {
                last_space = Some((space_start, idx + 1));
            }
        } else {
            prev_space = false;
        }
    }
    let next = hard.map_or("", |i| &rest[i + 1..]);
    (paragraph, next, false)
}

fn wrapped_metrics(font: &Font, area: Rect, text: &str) -> (i32, usize, usize) {
    let step = Canvas::line_step(font);
    if area.w <= 0 || area.h <= 0 || text.is_empty() {
        return (step, 0, 0);
    }
    let max_lines = if area.h >= font.capitals + step {
        ((area.h - font.capitals) / step + 1).max(1) as usize
    } else {
        1
    };
    let one_line = max_lines == 1;
    let mut rest = text;
    let mut count = 0;
    while !rest.is_empty() && count < max_lines {
        let (_, next, _) = wrap_next(font, rest, area.w, one_line);
        count += 1;
        rest = next;
    }
    (step, max_lines, count)
}

/// Coverage of a pixel at this distance from both sides of a rounded corner.
pub(crate) fn corner(x: i32, y: i32, radius: i32) -> u8 {
    if x >= radius {
        return 255;
    }
    // Four samples in each direction, in eighths of a pixel.
    let mut inside = 0;
    for sample in 0..16 {
        let dx = radius * 8 - x * 8 - 1 - sample % 4 * 2;
        let dy = radius * 8 - y * 8 - 1 - sample / 4 * 2;
        if dx * dx + dy * dy <= radius * radius * 64 {
            inside += 1;
        }
    }
    (inside * 255 / 16) as u8
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use crate::font;

    #[test]
    fn pointers_stay_in_their_area() {
        for size in [24, 32, 44, 56] {
            // As much as the desktop keeps of what is below the pointer.
            let more = size / 8 + 2;
            for at in [40, -20, 85] {
                let mut pixels = std::vec![0xFF_FFFF; 120 * 120];
                let mut canvas = Canvas::new(&mut pixels, 120);
                canvas.icon_shadow(&crate::icons::POINTER, at, at, size, 130);
                canvas.glass_icon(&crate::icons::POINTER, at, at, size, 0x0084_98C8);
                let area = Rect::new(at - more, at - more, size + 2 * more, size + 2 * more);
                let mut changed = 0;
                for (i, pixel) in pixels.iter().enumerate() {
                    if *pixel != 0xFF_FFFF {
                        changed += 1;
                        assert!(area.contains(i as i32 % 120, i as i32 / 120));
                    }
                }
                assert!(changed > 0 || size == 24);
            }
        }
    }

    #[test]
    fn drawing_stays_inside_the_clip() {
        let mut pixels = [0; 40 * 30];
        let mut canvas = Canvas::new(&mut pixels, 40);
        let clip = Rect::new(10, 10, 8, 6);
        canvas.set_clip(clip);
        for offset in [-200, -7, 0, 3, 35, 200] {
            let area = Rect::new(offset, offset, 60, 60);
            canvas.fill(area, 1);
            canvas.tint(area, 0xFF_FFFF, 90);
            canvas.rounded(area, 8, 2, 200);
            canvas.frame(area, 3);
            canvas.outline(area, 9, 3);
            canvas.image(offset, offset, &[4; 200], 20);
            canvas.text(&font::TITLE, offset, offset, "Hollow Star", 5);
            canvas.icon(&crate::icons::FOLDER, offset, offset, 48);
        }
        for (i, pixel) in pixels.iter().enumerate() {
            let (x, y) = ((i % 40) as i32, (i / 40) as i32);
            let inside = clip.contains(x, y);
            assert!(inside || *pixel == 0, "{x} {y}");
        }
    }

    #[test]
    fn rounded_corners_are_symmetric() {
        let mut pixels = [0; 20 * 20];
        Canvas::new(&mut pixels, 20).rounded(Rect::new(0, 0, 20, 20), 8, 0xFF, 255);
        let at = |x: usize, y: usize| pixels[y * 20 + x];
        assert_eq!((at(0, 0), at(10, 0), at(10, 10)), (0, 0xFF, 0xFF));
        for y in 0..20 {
            for x in 0..20 {
                assert_eq!(at(x, y), at(19 - x, y));
                assert_eq!(at(x, y), at(x, 19 - y));
                assert_eq!(at(x, y), at(y, x));
            }
        }
    }

    #[test]
    fn text_wrapped_breaks_words_polish_and_single_line_ellipsis() {
        let step = Canvas::line_step(&font::BOLD);
        // Space wrap for long Polish button labels inside a narrow 105px x 38px button.
        let mut pixels = std::vec![0; 140 * 60];
        let mut canvas = Canvas::new(&mut pixels, 140);
        let area = Rect::new(15, 10, 105, 38);
        let h = canvas.text_wrapped(
            &font::BOLD,
            area,
            "Sprawdź powierzchnię",
            0xFF_FFFF,
            Align::Center,
        );
        assert_eq!(h, 2 * step);
        // Empty text takes zero height and draws nothing.
        assert_eq!(
            canvas.text_wrapped(&font::TEXT, area, "", 0xFF_FFFF, Align::Left),
            0
        );
        assert_eq!(
            Canvas::wrapped_height(&font::TEXT, 105, "Co zajmuje miejsce"),
            2 * Canvas::line_step(&font::TEXT)
        );
        // Wrapping must not draw pixels outside `area`.
        for (i, pixel) in pixels.iter().enumerate() {
            let (x, y) = ((i % 140) as i32, (i / 140) as i32);
            if *pixel != 0 {
                assert!(
                    x >= area.x
                        && x < area.x + area.w
                        && y >= area.y - 4
                        && y < area.y + area.h + 4,
                    "pixel outside area at ({x}, {y})"
                );
            }
        }

        // Single-line box truncates with ellipsis rather than splitting or overflowing.
        let (line, rest, ellipsis) = wrap_next(&font::TEXT, "NiedostępneŚcieżkiPlików", 72, true);
        assert!(ellipsis);
        assert!(rest.is_empty());
        assert!(font::TEXT.width(line) + font::TEXT.width("…") <= 72);

        // Multi-line box splits an overlong Polish/UTF-8 word cleanly at a char boundary.
        let (part1, part2, ellipsis) = wrap_next(&font::TEXT, "ZażółćGęśląJaźń", 60, false);
        assert!(!ellipsis);
        assert!(!part1.is_empty() && !part2.is_empty());
        assert!(font::TEXT.width(part1) <= 60);

        // Exact-width rects (such as the boot screen EMBLEM and LOGO) must draw in full.
        for (f, label) in [(&font::EMBLEM, "★"), (&font::LOGO, "Hollow Star OS")] {
            let w = f.width(label);
            let mut buf = std::vec![0u32; (w as usize + 20) * 120];
            let mut c = Canvas::new(&mut buf, w as usize + 20);
            c.text_centered(f, Rect::new(10, 5, w, 110), label, 0xFF_FFFF);
            assert!(
                buf.iter().any(|&p| p != 0),
                "boot logo text missing: {label}"
            );
        }
    }
}
