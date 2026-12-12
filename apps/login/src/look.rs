//! Where the parts of the login screen are, and how the accounts are drawn on the light panel
//! inside the glass: the list, the chosen account with its password field, and the words below.

use libdelta_ui::accounts;
use libdelta_ui::aurora::lowest;
use libdelta_ui::client::pixels;
use libdelta_ui::i18n::tr;
use libdelta_ui::wallpaper::Picture;
use libdelta_ui::{Canvas, Rect, Text, ease_in_out_quad, ease_out_cubic, font, lerp_color};

use crate::Login;
use crate::glass::{self, PAPER, STAR};

const WHITE: u32 = 0x00FF_FEFF;
/// Text on the light panel, and quiet text.
const INK: u32 = 0x0018_1428;
/// Of accounts whose programs are still running.
const ONLINE: u32 = 0x0024_8A28;
const QUIET: u32 = 0x0086_8298;
const WRONG: u32 = 0x00C8_2838;
/// The chosen row of the list.
const MARK: u32 = 0x00DC_D6FA;

/// Size of the glass frame, in pixels.
pub const FRAME: (i32, i32) = (534, 278);
/// The list: height of a row, and size of its picture.
pub const ROW: i32 = 62;
const PICTURE: i32 = 46;
/// The chosen account: size of its picture, its password field and the round button.
const PICTURE_GROWN: i32 = 72;
const FIELD: (i32, i32) = (244, 24);
const BUTTON: i32 = 30;
/// Entries of the small menu that switches the computer off.
pub const ENTRIES: usize = 2;
const ENTRY: (i32, i32) = (168, 28);

/// Where things are in one picture.
pub struct Layout {
    pub frame: Rect,
    pub panel: Rect,
    /// How far the chosen account has taken the place of the list, `0..=256`, eased.
    opened: i32,
    /// Picture and name of the chosen account, on the way between the list and its own place.
    pub picture: Rect,
    name: (i32, i32),
    pub field: Rect,
    pub button: Rect,
}

impl Layout {
    pub fn new(login: &Login, screen: Rect, now: u64) -> Self {
        let (w, h) = FRAME;
        let rise = (256 - login.shown(now)) * 20 / 256;
        let y = screen.h * 53 / 100 - h / 2 + rise;
        // The star above stays on small screens.
        let frame = Rect::new((screen.w - w) / 2, y.max(STAR + 4), w, h);
        let panel = glass::panel(frame);
        let opened = (ease_in_out_quad((login.opened as u32) << 8) >> 8) as i32;
        let between = |from: i32, to: i32| from + (to - from) * opened / 256;

        let size = between(PICTURE, PICTURE_GROWN);
        let own = Rect::new(
            panel.x + 42,
            panel.y + (panel.h - PICTURE_GROWN) / 2,
            PICTURE_GROWN,
            PICTURE_GROWN,
        );
        let mut layout = Self {
            frame,
            panel,
            opened,
            picture: own,
            name: (0, 0),
            field: own,
            button: own,
        };
        let row = layout.row(login, login.chosen);
        let listed = layout.row_picture(row);
        let picture = Rect::new(
            between(listed.x, own.x),
            between(listed.y, own.y),
            size,
            size,
        );
        let line = font::TITLE.capitals;
        let text = own.x + own.w + 18;
        layout.picture = picture;
        layout.name = (
            between(listed.x + listed.w + 16, text),
            between(row.y + (row.h - line) / 2 - 8, own.y + 8),
        );
        let (w, h) = FIELD;
        let x = text + login.shake(now);
        layout.field = Rect::new(x, own.y + 39, w, h);
        layout.button = Rect::new(
            x + w - BUTTON / 2,
            own.y + 39 + (h - BUTTON) / 2,
            BUTTON,
            BUTTON,
        );
        layout
    }

    /// Rows of the screen that change while only the light moves.
    pub fn lively(&self, screen: Rect) -> Rect {
        let bottom = lowest(screen.h).max(self.frame.y + self.frame.h + 20);
        let bottom = bottom.min(screen.h);
        Rect::new(0, 0, screen.w, bottom)
    }

    /// Row of the account `index` in the list. It may be outside of the panel.
    pub fn row(&self, login: &Login, index: usize) -> Rect {
        let total = login.people.count as i32 * ROW;
        let free = (self.panel.h - total).max(0) / 2;
        let y = self.panel.y + free + index as i32 * ROW - login.scrolled / 16;
        let bar = if login.furthest(self.panel.h) > 0 {
            16
        } else {
            0
        };
        Rect::new(self.panel.x + 10, y + 3, self.panel.w - 20 - bar, ROW - 6)
    }

    fn row_picture(&self, row: Rect) -> Rect {
        Rect::new(row.x + 12, row.y + (row.h - PICTURE) / 2, PICTURE, PICTURE)
    }

    /// Words on the glass: 0 switches off, 1 goes back to the list.
    pub fn word(&self, index: i32) -> Rect {
        let width = font::TEXT.width(word(index)) + 20;
        let middle = self.frame.x + self.frame.w / 2 + if index == 0 { -66 } else { 66 };
        let top = self.panel.y + self.panel.h;
        let height = self.frame.y + self.frame.h - top;
        Rect::new(middle - width / 2, top + 2, width, height - 4)
    }

    /// The small menu above the word that switches off.
    fn menu(&self) -> Rect {
        let word = self.word(0);
        let height = ENTRIES as i32 * ENTRY.1 + 10;
        Rect::new(word.x, word.y - height, ENTRY.0, height)
    }

    /// Entry of the small menu: 0 switches off, 1 restarts.
    pub fn entry(&self, index: usize) -> Rect {
        let menu = self.menu();
        let y = menu.y + 5 + index as i32 * ENTRY.1;
        Rect::new(menu.x + 5, y, menu.w - 10, ENTRY.1)
    }
}

fn word(index: i32) -> &'static str {
    match index {
        0 => tr("Switch off >", "Wyłącz >"),
        _ => tr("Cancel", "Anuluj"),
    }
}

/// Draws everything in front of the light.
pub fn draw(login: &mut Login, canvas: &mut Canvas, layout: &Layout, screen: Rect, now: u64) {
    let frame = layout.frame;
    emblem(canvas, login, frame.y - STAR + 2, screen, now);
    // The frame appears below the star, and vanishes after logging in.
    let seen = login.shown(now).min(256 - login.left(now));
    if seen == 0 {
        return;
    }
    let all = frame.grow(20).intersect(screen);
    if seen < 256 {
        canvas.save(all, pixels(&mut login.below));
    }
    login.glass.draw(canvas, frame.x, frame.y);

    let saved = canvas.clip();
    canvas.set_clip(layout.panel);
    if layout.opened < 256 {
        list(canvas, login, layout);
        // The others make place for the chosen one.
        canvas.rounded(layout.panel, 7, PAPER, layout.opened.min(255) as u8);
    }
    chosen(canvas, login, layout, now);
    canvas.set_clip(saved);

    for index in 0..2 {
        let active = index == 0 || login.can_cancel();
        let color = if active { WHITE } else { 0x00B4_A6E0 };
        let area = layout.word(index);
        let x = area.x + 10;
        let y = area.y + (area.h - font::TEXT.capitals) / 2;
        canvas.text(&font::TEXT, x, y, word(index), color);
    }
    if let Some(entry) = login.menu {
        menu(canvas, layout, entry);
    }

    if seen < 256 {
        canvas.fade(all, pixels(&mut login.below), seen.min(255) as u8);
    }
}

/// The star. It begins in the middle of the screen and goes to its place above the frame. After
/// logging in it comes back, with words below it that say what happens.
fn emblem(canvas: &mut Canvas, login: &mut Login, place: i32, screen: Rect, now: u64) {
    // The night sky has a large star in the middle. This one goes inside of it, and the words below.
    let night = login.leaving.is_some() && login.picture == Picture::Night;
    let (middle, words_at) = match night {
        true => (screen.h / 2 - 47, 112),
        false => (screen.h * 47 / 100 - STAR / 2, STAR + 8),
    };
    let y = middle + (place - middle) * login.risen(now) / 256;
    let seen = login.star_seen(now);
    if seen == 0 {
        return;
    }
    let all = Rect::new((screen.w - 400) / 2, y, 400, STAR + 60).intersect(screen);
    if seen < 256 {
        canvas.save(all, pixels(&mut login.below));
    }
    login.star.draw(canvas, (screen.w - STAR) / 2, y);
    if let Some(step) = login.stage(now) {
        let words = tr(
            [
                "Loading your settings...",
                "Loading the wallpaper...",
                "Starting the desktop...",
            ],
            [
                "Wczytywanie ustawień...",
                "Wczytywanie tapety...",
                "Uruchamianie pulpitu...",
            ],
        );
        let line = Rect::new(all.x, y + words_at, all.w, 20);
        canvas.text_centered(&font::TEXT, line, words[step], WHITE);
    }
    if seen < 256 {
        canvas.fade(all, pixels(&mut login.below), seen.min(255) as u8);
    }
}

fn inset(area: Rect, by: i32) -> Rect {
    Rect::new(area.x + by, area.y + by, area.w - 2 * by, area.h - 2 * by)
}

fn kind(admin: bool) -> &'static str {
    match admin {
        true => "Administrator",
        false => tr("User", "Użytkownik"),
    }
}

fn list(canvas: &mut Canvas, login: &Login, layout: &Layout) {
    let first = layout.row(login, 0);
    // The mark glides from row to row.
    let mark = Rect::new(first.x, first.y + login.marked / 16, first.w, first.h);
    gradient(canvas, mark, 6, lerp_color(MARK, 0x00FF_FFFF, 150), MARK);
    canvas.outline(mark, 6, 0x00B4_A8E8);
    for (i, person) in login.people.iter().enumerate() {
        let row = layout.row(login, i);
        if row.intersect(layout.panel).h == 0 {
            continue;
        }
        // The chosen one is drawn on its way while the account opens.
        if i != login.chosen || layout.opened == 0 {
            let area = layout.row_picture(row);
            picture(canvas, area, &person.name);
            let x = area.x + area.w + 16;
            let y = row.y + (row.h - font::TITLE.capitals) / 2 - 8;
            canvas.text(&font::TITLE, x, y, &person.name, INK);
        }
        let x = row.x + 12 + PICTURE + 16;
        let y = row.y + row.h / 2 + 8;
        let end = canvas.text(&font::TEXT, x, y, kind(person.admin), QUIET);
        if login.online[i] {
            let text = tr(", logged in", ", konto zalogowane");
            canvas.text(&font::TEXT, end, y, text, ONLINE);
        }
    }
    let furthest = login.furthest(layout.panel.h);
    if furthest > 0 {
        let bar = Rect::new(
            layout.panel.x + layout.panel.w - 18,
            layout.panel.y + 8,
            8,
            layout.panel.h - 16,
        );
        canvas.rounded(bar, 4, 0x00E6_E2F2, 255);
        let length = (bar.h * layout.panel.h / (layout.panel.h + furthest)).max(24);
        let y = bar.y + (bar.h - length) * (login.scrolled / 16) / furthest;
        canvas.rounded(Rect::new(bar.x, y, bar.w, length), 4, 0x00A8_9ED8, 255);
    }
}

/// The chosen account: its picture and name, and the password field with the round button.
fn chosen(canvas: &mut Canvas, login: &Login, layout: &Layout, now: u64) {
    if layout.opened == 0 {
        return;
    }
    let person = &login.people.all[login.chosen];
    picture(canvas, layout.picture, &person.name);
    let (x, y) = layout.name;
    canvas.text(&font::TITLE, x, y, &person.name, INK);
    // The rest appears in the second half of the way.
    let shown = ((layout.opened - 128) * 2).clamp(0, 255);
    if shown == 0 {
        return;
    }
    let ink = |color: u32| lerp_color(PAPER, color, shown as u8);
    let field = layout.field;
    let line = field.y + (field.h - font::TEXT.capitals) / 2;
    if login.leaving.is_some() {
        canvas.text(&font::TEXT, x, line, tr("Welcome", "Witaj"), QUIET);
        dots(
            canvas,
            x + font::TEXT.width(tr("Welcome", "Witaj")) + 14,
            line,
            now,
        );
        return;
    }
    if !person.password {
        let hint = match login.locked == Some(login.chosen) {
            true => tr("Press Enter to unlock", "Naciśnij Enter, aby odblokować"),
            false => tr("Press Enter to log in", "Naciśnij Enter, aby się zalogować"),
        };
        canvas.text(&font::TEXT, x, line, hint, ink(QUIET));
        return;
    }
    let wrong = login.wrong.is_some();
    let edge = if wrong { WRONG } else { 0x008C_84C0 };
    // The field unrolls from the picture.
    let part = (ease_out_cubic((shown as u32 + 1) << 8) >> 8) as i32;
    let width = field.w * part / 256;
    canvas.rounded(Rect::new(field.x, field.y, width, field.h), 3, edge, 255);
    let paper = inset(Rect::new(field.x, field.y, width, field.h), 1);
    canvas.rounded(paper, 2, 0x00FF_FFFF, 255);
    let saved = canvas.clip();
    canvas.set_clip(
        Rect::new(field.x + 4, field.y, width - BUTTON / 2 - 8, field.h).intersect(saved),
    );
    let hint = tr("Password", "Hasło");
    let start = canvas.text(&font::TEXT, field.x + 8, line, hint, ink(0x00B4_B0C4)) + 7;
    // Long passwords move to the left, so that the end can be seen.
    let mut typed = Text::<192>::default();
    for _ in login.password.chars() {
        typed.push('•');
    }
    let room = field.x + field.w - BUTTON / 2 - 12;
    let length = font::BOLD.width(&typed);
    let start = if start + length > room {
        canvas.fill(inset(paper, 2), 0x00FF_FFFF);
        (room - length).min(field.x + 8)
    } else {
        start
    };
    let end = canvas.text(&font::BOLD, start, line, &typed, INK);
    if !login.effects || (now / 530).is_multiple_of(2) {
        canvas.fill(
            Rect::new(end + 1, line - 3, 1, font::TEXT.capitals + 6),
            INK,
        );
    }
    canvas.set_clip(saved);

    let ball = Rect::new(
        field.x + width - BUTTON / 2,
        layout.button.y,
        BUTTON,
        BUTTON,
    );
    round_button(canvas, ball, edge);
    if wrong {
        let text = tr("The password is wrong.", "Hasło jest złe.");
        canvas.text(&font::TEXT, x, field.y + field.h + 12, text, WRONG);
    } else if login.locked == Some(login.chosen) {
        let text = tr("The screen is locked.", "Ekran jest zablokowany.");
        canvas.text(&font::TEXT, x, field.y + field.h + 12, text, ink(QUIET));
    }
}

/// Three dots that light up one after another, while the desktop starts.
fn dots(canvas: &mut Canvas, x: i32, y: i32, now: u64) {
    for i in 0..3 {
        let on = now / 160 % 3 == i as u64;
        let area = Rect::new(x + i * 12, y + 3, 6, 6);
        canvas.rounded(area, 3, if on { 0x0070_50D0 } else { 0x00D4_CEEC }, 255);
    }
}

/// The picture of an account in a thin frame: its color with its first letter, and a shine.
fn picture(canvas: &mut Canvas, area: Rect, name: &str) {
    let shadow = Rect::new(area.x, area.y + 1, area.w + 1, area.h + 1);
    canvas.rounded(shadow, 5, 0x0030_2860, 60);
    canvas.rounded(area, 4, 0x00A8_A4B8, 255);
    canvas.rounded(inset(area, 1), 3, 0x00FF_FFFF, 255);
    let inner = inset(area, 4);
    let color = accounts::color(name);
    let top = lerp_color(color, 0x00FF_FFFF, 90);
    gradient(canvas, inner, 2, top, lerp_color(color, 0x0010_0838, 90));
    let font = match area.w {
        60.. => &font::HEADING,
        _ => &font::TITLE,
    };
    let mut bytes = [0; 4];
    let letter = accounts::letter(name, &mut bytes);
    let below = Rect::new(inner.x, inner.y + 1, inner.w, inner.h);
    canvas.text_centered(font, below, letter, lerp_color(color, 0, 170));
    canvas.text_centered(font, inner, letter, WHITE);
    let shine = Rect::new(inner.x, inner.y, inner.w, inner.h * 45 / 100);
    canvas.rounded_parts(shine, [2, 0], 0x00FF_FFFF, 46);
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

/// The green button with an arrow, in a white ring at the end of the field.
fn round_button(canvas: &mut Canvas, ball: Rect, edge: u32) {
    canvas.rounded(ball, ball.w / 2, edge, 255);
    let ring = inset(ball, 1);
    canvas.rounded(ring, ring.w / 2, 0x00FF_FFFF, 255);
    let green = inset(ball, 4);
    canvas.rounded(green, green.w / 2, 0x0018_7A1C, 255);
    let inner = inset(green, 1);
    gradient(canvas, inner, inner.w / 2, 0x0078_D868, 0x0024_A028);
    let shine = Rect::new(inner.x + 4, inner.y + 1, inner.w - 8, inner.h * 4 / 10);
    canvas.rounded(shine, shine.h / 2, 0x00FF_FFFF, 80);
    let middle = (inner.x + inner.w / 2, inner.y + inner.h / 2);
    canvas.fill(Rect::new(middle.0 - 5, middle.1 - 1, 9, 2), WHITE);
    for i in 0..5 {
        let x = middle.0 + 4 - i;
        canvas.fill(Rect::new(x - 1, middle.1 - 1 - i, 2, 1), WHITE);
        canvas.fill(Rect::new(x - 1, middle.1 + i, 2, 1), WHITE);
    }
}

fn menu(canvas: &mut Canvas, layout: &Layout, chosen: usize) {
    let area = layout.menu();
    let shadow = Rect::new(area.x + 1, area.y + 3, area.w, area.h);
    canvas.rounded(shadow, 7, 0x000A_0430, 90);
    canvas.rounded(area, 6, 0x0040_2C98, 244);
    canvas.outline(area, 6, 0x00C0_B0F4);
    let names = tr(["Switch off", "Restart"], ["Wyłącz", "Uruchom ponownie"]);
    for (i, name) in names.into_iter().enumerate() {
        let entry = layout.entry(i);
        if i == chosen {
            gradient(canvas, entry, 4, 0x0098_80EC, 0x0070_54CC);
        }
        let y = entry.y + (entry.h - font::TEXT.capitals) / 2;
        canvas.text(&font::TEXT, entry.x + 10, y, name, WHITE);
    }
}
