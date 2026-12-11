//! Where the parts of the login screen are, and how they are drawn: glass bars, the emblem,
//! glossy pictures of the accounts in a glowing glass frame, the password field with its round
//! arrow button and the power buttons.

use libdelta::clock;
use libdelta_ui::accounts;
use libdelta_ui::i18n::tr;
use libdelta_ui::{ACCENT_AMBER, Canvas, Rect, Text, ease_out_cubic, font, lerp_color};

use crate::Login;
use crate::sky::blend;

/// Colors of the screen: light text, quiet text, the glass and its glow.
const WHITE: u32 = 0x00F4_FAFF;
const QUIET: u32 = 0x009C_C4D4;
const GLASS: u32 = 0x0018_5A74;
const GLOW: u32 = 0x0070_DCFF;
const EDGE: u32 = 0x0096_E6FF;
/// The password field, light like paper, and the text in it.
const FIELD: u32 = 0x00F2_F8FC;
const INK: u32 = 0x0012_2A38;

/// Sizes in pixels.
const PICTURE: i32 = 52;
const PICTURE_GROWN: i32 = 64;
const ROW: i32 = 70;
const FIELD_WIDTH: i32 = 200;
const FIELD_HEIGHT: i32 = 30;
const BUTTON: i32 = 32;

/// Heights of the bars at the top and the bottom.
fn bar_heights(screen: Rect) -> (i32, i32) {
    (
        (screen.h * 9 / 100).clamp(44, 72),
        (screen.h * 11 / 100).clamp(52, 84),
    )
}

/// Paints the glass bars.
fn bars(pixels: &mut [u32], screen: Rect) {
    let (top, bottom) = bar_heights(screen);
    let width = screen.w as usize;
    let mut shade = |rows: core::ops::Range<i32>, color: u32, alpha: u32| {
        for y in rows.clone().filter(|y| *y >= 0 && *y < screen.h) {
            for pixel in &mut pixels[y as usize * width..][..width] {
                *pixel = blend(*pixel, color, alpha);
            }
        }
    };
    // Dark glass, a little lighter in its upper half.
    shade(0..top, 0x0001_070C, 180);
    shade(0..top / 2, 0x00FF_FFFF, 7);
    let low = screen.h - bottom;
    shade(low..screen.h, 0x0001_070C, 170);
    shade(low..low + bottom / 2, 0x00FF_FFFF, 8);
    // Lines of light at their edges, fading to both sides.
    for (y, strength) in [
        (top, 160),
        (top + 1, 50),
        (top - 1, 40),
        (low - 1, 150),
        (low, 40),
    ] {
        if y < 0 || y >= screen.h {
            continue;
        }
        for x in 0..screen.w {
            let middle = (screen.w / 2 - (x - screen.w / 2).abs()) * 512 / screen.w.max(1);
            let alpha = strength * middle.min(256) as u32 / 256;
            let pixel = &mut pixels[y as usize * width + x as usize];
            *pixel = blend(*pixel, EDGE, alpha);
        }
    }
}

/// Where things are in one picture.
pub struct Layout {
    pub screen: Rect,
    /// Rows between the bars, where the ribbons are.
    pub top: i32,
    pub bottom: i32,
    pub divider: i32,
    /// Left edge of the accounts.
    pub list: i32,
    /// Top of the first row.
    first: i32,
    pub frame: Rect,
    pub field: Rect,
    pub arrow: Rect,
}

impl Layout {
    pub fn new(login: &Login, screen: Rect, now: u64) -> Self {
        let (bar, low) = bar_heights(screen);
        let (top, bottom) = (bar, screen.h - low);
        let middle = (top + bottom) / 2;
        let divider = screen.w * 47 / 100;
        let list = divider + 44;
        let shown = login.shown(now);
        let slide = (256 - shown) * 60 / 256;
        let mut layout = Self {
            screen,
            top,
            bottom,
            divider,
            list: list + slide,
            first: 0,
            frame: Rect::new(0, 0, 0, 0),
            field: Rect::new(0, 0, 0, 0),
            arrow: Rect::new(0, 0, 0, 0),
        };
        // The rows are centered; when they do not fit, the chosen one is.
        let count = login.people.count;
        let total: i32 = (0..count).map(|i| layout.height(login, i)).sum();
        let (mut weight, mut focus) = (0, 0);
        let mut y = 0;
        for i in 0..count {
            let height = layout.height(login, i);
            focus += (y + height / 2) * login.grown[i];
            weight += login.grown[i];
            y += height;
        }
        let focus = focus / weight.max(1);
        let room = bottom - top - 40;
        layout.first = if total <= room {
            middle - total / 2
        } else {
            (middle - focus).clamp(bottom - 20 - total, top + 20)
        };
        // The glass frame glides between the rows as they are chosen.
        let (mut x, mut y, mut w, mut h) = (0, 0, 0, 0);
        for i in 0..count {
            let row = layout.row(login, i);
            let g = login.grown[i];
            (x, y, w, h) = (x + row.x * g, y + row.y * g, w + row.w * g, h + row.h * g);
        }
        let weight = weight.max(1);
        layout.frame = Rect::new(x / weight, y / weight, w / weight, h / weight);

        let chosen = layout.row(login, login.chosen);
        let size = layout.picture(login, login.chosen).w;
        let opened = (ease_out_cubic((login.opened as u32) << 8) >> 8) as i32;
        let x = chosen.x + 14 + size + 18 + login.shake(now) - (256 - opened) * 24 / 256;
        let width = (FIELD_WIDTH.min(chosen.x + chosen.w - x - BUTTON - 20)) * opened / 256;
        layout.field = Rect::new(x, chosen.y + 42, width.max(0), FIELD_HEIGHT);
        layout.arrow = Rect::new(
            x + width + 8,
            chosen.y + 42 - 1,
            BUTTON * opened / 256,
            BUTTON,
        );
        layout
    }

    fn height(&self, login: &Login, index: usize) -> i32 {
        let extra = if login.people.all[index].password {
            40
        } else {
            18
        };
        ROW + extra * login.grown[index] / 256
    }

    /// Row of the account `index`, which can be clicked.
    pub fn row(&self, login: &Login, index: usize) -> Rect {
        let y = self.first + (0..index).map(|i| self.height(login, i)).sum::<i32>();
        let width = (self.screen.w - self.list - 30).min(400);
        Rect::new(self.list - 14, y, width, self.height(login, index) - 8)
    }

    pub fn picture(&self, login: &Login, index: usize) -> Rect {
        let row = self.row(login, index);
        let size = PICTURE + (PICTURE_GROWN - PICTURE) * login.grown[index] / 256;
        Rect::new(row.x + 14, row.y + (ROW - 8 - size) / 2, size, size)
    }

    /// Power button `index` with its name: 0 switches off, 1 restarts.
    pub fn power(&self, index: i32) -> Rect {
        let (_, low) = bar_heights(self.screen);
        let y = self.screen.h - low + (low - BUTTON) / 2;
        let off = font::TEXT.width(power_name(0)) + BUTTON + 12;
        let x = 28 + index * (off + 26);
        let width = font::TEXT.width(power_name(index)) + BUTTON + 12;
        Rect::new(x, y, width, BUTTON)
    }
}

fn power_name(index: i32) -> &'static str {
    match index {
        0 => tr("Switch off", "Wyłącz"),
        _ => tr("Restart", "Uruchom ponownie"),
    }
}

/// Paints what never moves into the still picture: the bars, the emblem with the name of the
/// system, and the line between it and the accounts.
pub fn still(canvas: &mut Canvas, layout: &Layout) {
    bars(canvas.pixels_mut(), layout.screen);
    brand(canvas, layout);
    divider(canvas, layout);
}

pub fn draw(login: &Login, canvas: &mut Canvas, layout: &Layout, now: u64) {
    let screen = layout.screen;
    frame(canvas, login, layout.frame);
    for i in 0..login.people.count {
        person(canvas, login, layout, i);
    }
    if login.opened > 8 {
        password(canvas, login, layout);
    }
    top_bar(canvas, layout);
    for i in 0..2 {
        power(canvas, layout.power(i), i);
    }
    let keys = tr(
        "[↑/↓] Account   [Enter] Log in",
        "[↑/↓] Konto   [Enter] Zaloguj",
    );
    let y = layout.power(0).y + (BUTTON - font::TEXT.capitals) / 2;
    let x = screen.w - 28 - font::TEXT.width(keys);
    canvas.text(&font::TEXT, x, y, keys, QUIET);

    // Appearing from the dark, and going back into it after logging in.
    let shown = login.shown(now);
    if shown < 256 {
        canvas.tint(screen, 0, (255 - shown).clamp(0, 255) as u8);
    }
    let left = login.left(now);
    if left > 0 {
        leaving(canvas, login, layout, left);
    }
}

/// The emblem and the name of the system, to the left of the line.
fn brand(canvas: &mut Canvas, layout: &Layout) {
    let right = layout.divider - 40;
    let middle = (layout.top + layout.bottom) / 2;
    let name = "Hollow Star OS";
    let width = font::HEADING.width(name);
    let star = Rect::new(right - width / 2 - 70, middle - 150, 140, 140);
    // A soft light behind the star.
    for ring in (0..5).rev() {
        let grow = ring * 10;
        let area = Rect::new(
            star.x + 20 - grow,
            star.y + 20 - grow,
            star.w - 40 + 2 * grow,
            star.h - 40 + 2 * grow,
        );
        canvas.rounded(area, area.w / 2, GLOW, 7);
    }
    canvas.text_centered(&font::EMBLEM, star, "★", ACCENT_AMBER);
    canvas.text(&font::HEADING, right - width, middle + 6, name, WHITE);
    let hint = tr(
        "Choose your account to begin",
        "Wybierz swoje konto, aby zacząć",
    );
    let x = right - font::TEXT.width(hint);
    canvas.text(&font::TEXT, x, middle + 46, hint, QUIET);
}

/// A thin upright line of light between the emblem and the accounts.
fn divider(canvas: &mut Canvas, layout: &Layout) {
    let middle = (layout.top + layout.bottom) / 2;
    let half = (layout.bottom - layout.top) * 42 / 100;
    for y in middle - half..middle + half {
        let near = 256 - (y - middle).abs() * 256 / half.max(1);
        let strength = near * near / 256;
        let x = layout.divider;
        canvas.tint(Rect::new(x, y, 1, 1), EDGE, (strength * 150 / 256) as u8);
        canvas.tint(Rect::new(x - 1, y, 1, 1), EDGE, (strength * 30 / 256) as u8);
        canvas.tint(Rect::new(x + 1, y, 1, 1), EDGE, (strength * 30 / 256) as u8);
    }
}

/// The glowing glass frame of the chosen account.
fn frame(canvas: &mut Canvas, login: &Login, area: Rect) {
    if area.w <= 0 || area.h <= 0 {
        return;
    }
    login.glow.draw(canvas, area, GLOW);
    canvas.rounded(area, RADIUS, GLASS, 150);
    // The glass is lighter in its upper half.
    let saved = canvas.clip();
    canvas.set_clip(Rect::new(area.x, area.y, area.w, area.h * 45 / 100));
    canvas.rounded(area, RADIUS, 0x00FF_FFFF, 22);
    canvas.set_clip(saved);
    canvas.outline(area, RADIUS, lerp_color(GLASS, EDGE, 170));
}

/// Corner radius of the glass frame, and how far its light reaches.
const RADIUS: i32 = 16;
const REACH: i32 = 10;
const CORNER: usize = (RADIUS + REACH) as usize;

/// The soft light around the glass frame, computed once: one corner (the others are its mirror
/// images) and the fall-off along the straight edges.
pub struct Glow {
    corner: [u8; CORNER * CORNER],
    edge: [u8; REACH as usize],
}

impl Glow {
    pub fn new() -> Self {
        // Strongest at the edge of the frame, fading as (1 - d)^2. Sixteenths of a pixel.
        let strength = |distance: i32| -> u8 {
            let reach = REACH * 16;
            if distance <= 0 || distance >= reach {
                // Inside, a half pixel of light gives the edge a soft border.
                return if (-8..=0).contains(&distance) { 80 } else { 0 };
            }
            let left = reach - distance;
            (90 * left * left / (reach * reach)) as u8
        };
        let mut glow = Self {
            corner: [0; CORNER * CORNER],
            edge: [0; REACH as usize],
        };
        let centre = CORNER as i32 * 16;
        for j in 0..CORNER as i32 {
            for i in 0..CORNER as i32 {
                let (dx, dy) = (centre - i * 16 - 8, centre - j * 16 - 8);
                let length = ((dx * dx + dy * dy) as u32).isqrt() as i32;
                glow.corner[j as usize * CORNER + i as usize] = strength(length - RADIUS * 16);
            }
        }
        for (k, edge) in glow.edge.iter_mut().enumerate() {
            *edge = strength(k as i32 * 16 + 8);
        }
        glow
    }

    /// Lights the band around `area`.
    fn draw(&self, canvas: &mut Canvas, area: Rect, color: u32) {
        let (width, height) = (canvas.width(), canvas.height());
        let pixels = canvas.pixels_mut();
        let outer = Rect::new(
            area.x - REACH,
            area.y - REACH,
            area.w + 2 * REACH,
            area.h + 2 * REACH,
        );
        let corner = CORNER as i32;
        for y in outer.y.max(0)..(outer.y + outer.h).min(height) {
            let from_top = y - outer.y;
            let from_bottom = outer.y + outer.h - 1 - y;
            let row_in_corner = from_top < corner || from_bottom < corner;
            let band = from_top < REACH || from_bottom < REACH;
            for x in outer.x.max(0)..(outer.x + outer.w).min(width) {
                let from_left = x - outer.x;
                let from_right = outer.x + outer.w - 1 - x;
                let column_in_corner = from_left < corner || from_right < corner;
                // Inside the frame, away from its edges, nothing is lit.
                if !band && !column_in_corner {
                    continue;
                }
                let alpha = if row_in_corner && column_in_corner {
                    let i = from_left.min(from_right) as usize;
                    let j = from_top.min(from_bottom) as usize;
                    self.corner[j * CORNER + i]
                } else if band {
                    self.edge[(REACH - 1 - from_top.min(from_bottom)) as usize]
                } else if from_left < REACH || from_right < REACH {
                    self.edge[(REACH - 1 - from_left.min(from_right)) as usize]
                } else {
                    0
                };
                if alpha > 0 {
                    let pixel = &mut pixels[(y * width + x) as usize];
                    *pixel = blend(*pixel, color, u32::from(alpha));
                }
            }
        }
    }
}

/// A glossy picture: a light frame, the color of the account with its letter, and a shine.
fn picture(canvas: &mut Canvas, area: Rect, name: &str, chosen: bool) {
    let radius = area.w / 5;
    // Shadow below.
    let shadow = Rect::new(area.x + 1, area.y + 3, area.w, area.h);
    canvas.rounded(shadow, radius, 0, 70);
    gradient(canvas, area, radius, 0x00F0_F8FC, 0x0090_B0C0);
    let inner = Rect::new(area.x + 3, area.y + 3, area.w - 6, area.h - 6);
    let color = accounts::color(name);
    gradient(
        canvas,
        inner,
        radius - 2,
        lerp_color(color, 0x00FF_FFFF, 70),
        lerp_color(color, 0, 90),
    );
    let font = if area.w >= 56 {
        &font::HEADING
    } else {
        &font::TITLE
    };
    let mut bytes = [0; 4];
    let letter = accounts::letter(name, &mut bytes);
    let mut shadowed = inner;
    shadowed.y += 1;
    canvas.text_centered(font, shadowed, letter, 0x0010_2028);
    canvas.text_centered(font, inner, letter, WHITE);
    // The shine on the upper part.
    let shine = Rect::new(inner.x, inner.y, inner.w, inner.h * 46 / 100);
    canvas.rounded_parts(
        shine,
        [radius - 2, 4],
        0x00FF_FFFF,
        if chosen { 70 } else { 50 },
    );
}

/// Rounded rectangle whose color goes from `top` to `bottom`.
fn gradient(canvas: &mut Canvas, area: Rect, radius: i32, top: u32, bottom: u32) {
    let saved = canvas.clip();
    for y in 0..area.h {
        let row = Rect::new(area.x, area.y + y, area.w, 1).intersect(saved);
        if row.h == 0 {
            continue;
        }
        canvas.set_clip(row);
        let color = lerp_color(top, bottom, (y * 255 / area.h.max(1)) as u8);
        canvas.rounded(area, radius, color, 255);
    }
    canvas.set_clip(saved);
}

fn person(canvas: &mut Canvas, login: &Login, layout: &Layout, index: usize) {
    let person = &login.people.all[index];
    let chosen = index == login.chosen;
    let area = layout.picture(login, index);
    picture(canvas, area, &person.name, chosen);
    let row = layout.row(login, index);
    let x = area.x + area.w + 18;
    let (font, color) = match login.grown[index] > 128 {
        true => (&font::HEADING, WHITE),
        false => (&font::TITLE, lerp_color(QUIET, WHITE, 150)),
    };
    let name_y = row.y + if login.grown[index] > 128 { 10 } else { 18 };
    canvas.text(font, x, name_y, &person.name, color);
    if !chosen || login.opened < 64 {
        let kind = match person.admin {
            true => tr("Administrator", "Administrator"),
            false => tr("User", "Użytkownik"),
        };
        let y = name_y + font.capitals + 10;
        canvas.text(&font::TEXT, x, y, kind, QUIET);
    }
}

/// The light password field and the round arrow next to it.
fn password(canvas: &mut Canvas, login: &Login, layout: &Layout) {
    let field = layout.field;
    if field.w < 12 {
        return;
    }
    let wrong = login.wrong.is_some();
    canvas.rounded(Rect::new(field.x, field.y + 2, field.w, field.h), 7, 0, 60);
    gradient(canvas, field, 7, 0x00DC_E8F0, FIELD);
    canvas.outline(field, 7, if wrong { 0x00FF_6B6B } else { 0x0070_A8C0 });
    if login.opened > 200 {
        let saved = canvas.clip();
        canvas.set_clip(Rect::new(field.x + 10, field.y, field.w - 16, field.h));
        let y = field.y + (field.h - font::TEXT.capitals) / 2;
        if login.password.is_empty() {
            let (hint, color) = match wrong {
                true => (tr("Wrong password", "Złe hasło"), 0x00D0_3030),
                false => (tr("Password", "Hasło"), 0x0080_98A8),
            };
            canvas.text(&font::TEXT, field.x + 10, y, hint, color);
            canvas.fill(
                Rect::new(field.x + 9, y - 3, 2, font::TEXT.capitals + 6),
                INK,
            );
        } else {
            let mut dots = Text::<64>::default();
            for _ in login.password.chars() {
                dots.push('•');
            }
            let end = canvas.text(&font::BOLD, field.x + 10, y, &dots, INK);
            canvas.fill(Rect::new(end + 2, y - 3, 2, font::TEXT.capitals + 6), INK);
        }
        canvas.set_clip(saved);
    }
    let arrow = layout.arrow;
    if arrow.w < BUTTON / 2 {
        return;
    }
    let ball = Rect::new(arrow.x, arrow.y, BUTTON, BUTTON);
    round_button(canvas, ball, 0x00FF_D166, 0x00E0_9A10);
    canvas.text_centered(&font::BOLD, ball, "→", 0x0030_2000);
}

/// A glossy round button.
fn round_button(canvas: &mut Canvas, ball: Rect, top: u32, bottom: u32) {
    let radius = ball.w / 2;
    for ring in (1..=3).rev() {
        let glow = Rect::new(
            ball.x - ring,
            ball.y - ring,
            ball.w + 2 * ring,
            ball.h + 2 * ring,
        );
        canvas.rounded(glow, radius + ring, top, (14 - ring * 3) as u8);
    }
    gradient(canvas, ball, radius, top, bottom);
    let shine = Rect::new(ball.x + 4, ball.y + 2, ball.w - 8, ball.h * 45 / 100);
    canvas.rounded(shine, shine.h / 2, 0x00FF_FFFF, 80);
}

fn power(canvas: &mut Canvas, area: Rect, index: i32) {
    let ball = Rect::new(area.x, area.y, BUTTON, BUTTON);
    let (top, bottom) = match index {
        0 => (0x00FF_7A5C, 0x00C8_3420),
        _ => (0x0060_D8A0, 0x0020_8A60),
    };
    round_button(canvas, ball, top, bottom);
    let symbol = if index == 0 { "⏻" } else { "↑" };
    if index == 0 {
        canvas.text_centered(&font::BOLD, ball, symbol, WHITE);
    } else {
        // Restart: a ring with an opening and an arrow at it.
        let ring = Rect::new(ball.x + 9, ball.y + 9, 14, 14);
        canvas.outline(ring, 7, WHITE);
        canvas.outline(Rect::new(ring.x + 1, ring.y + 1, 12, 12), 6, WHITE);
        canvas.fill(
            Rect::new(ring.x + 9, ring.y - 1, 6, 6),
            lerp_color(top, bottom, 60),
        );
        canvas.fill(Rect::new(ring.x + 8, ring.y - 1, 5, 2), WHITE);
        canvas.fill(Rect::new(ring.x + 11, ring.y - 1, 2, 5), WHITE);
    }
    let y = area.y + (BUTTON - font::TEXT.capitals) / 2;
    canvas.text(
        &font::TEXT,
        area.x + BUTTON + 12,
        y,
        power_name(index),
        WHITE,
    );
}

fn top_bar(canvas: &mut Canvas, layout: &Layout) {
    let Some(time) = clock() else { return };
    let mut text = Text::<8>::default();
    for (i, part) in [time.hour, time.minute].into_iter().enumerate() {
        if i > 0 {
            text.push(':');
        }
        text.push(char::from(b'0' + part / 10));
        text.push(char::from(b'0' + part % 10));
    }
    let x = layout.screen.w - 28 - font::TITLE.width(&text);
    let y = (layout.top - font::TITLE.capitals) / 2;
    canvas.text(&font::TITLE, x, y, &text, WHITE);
}

/// After logging in: the picture of the account grows while the rest goes dark.
fn leaving(canvas: &mut Canvas, login: &Login, layout: &Layout, left: i32) {
    let screen = layout.screen;
    let eased = (ease_out_cubic((left as u32) << 8) >> 8) as i32;
    canvas.tint(screen, 0, (eased * 210 / 256) as u8);
    let area = layout.picture(login, login.chosen);
    let size = area.w + area.w * eased / 256;
    let (cx, cy) = (area.x + area.w / 2, area.y + area.h / 2);
    // It moves toward the middle of the screen as it grows.
    let cx = cx + (screen.w / 2 - cx) * eased / 256;
    let cy = cy + (screen.h / 2 - cy) * eased / 256;
    let grown = Rect::new(cx - size / 2, cy - size / 2, size, size);
    picture(canvas, grown, &login.people.all[login.chosen].name, true);
    if left > 150 {
        canvas.tint(screen, 0, ((left - 150) * 255 / 106).min(255) as u8);
    }
}
