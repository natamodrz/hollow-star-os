//! Where the parts of the login screen are, and how the accounts are drawn on the light panel
//! inside the glass: the list, the chosen account with its password field, and the words below.

use core::fmt::Write;

use libdelta_ui::accounts;
use libdelta_ui::aurora::lowest;
use libdelta_ui::client::pixels;
use libdelta_ui::i18n::tr;
use libdelta_ui::wallpaper::Picture;
use libdelta_ui::{
    ACCENT, ACCENT_AMBER, ACCENT_DIM, Align, BORDER, Canvas, MUTED, OK_GREEN, PANEL, Rect, TEXT,
    Text, ease_in_out_quad, ease_out_cubic, font, lerp_color,
};

use crate::Login;
use crate::glass::{self, PAPER, STAR};

const WHITE: u32 = 0x00FF_FEFF;

/// Colors of a login screen.
pub struct Colors {
    /// The panel with the accounts.
    paper: u32,
    /// Text on the panel, and quiet text.
    ink: u32,
    quiet: u32,
    /// Of accounts whose programs are still running.
    online: u32,
    wrong: u32,
    /// The chosen row of the list: from its top to its bottom, and its edge.
    mark: [u32; 3],
    /// The password field: its edge, what is in it, and the hint.
    field: [u32; 3],
    /// The round button: its edge, its ring, around the inner part, and that from top to bottom.
    button: [u32; 5],
    /// Dots that light up, and the others.
    dots: [u32; 2],
    /// Words below the panel that do nothing now.
    idle: u32,
    /// The small menu: its color, its edge, and the chosen entry.
    menu: [u32; 4],
    /// The bar of the list and its handle.
    bar: [u32; 2],
    pub star: [u32; 3],
}

const AURORA: Colors = Colors {
    paper: PAPER,
    ink: 0x001A_1E26,
    quiet: 0x007E_8692,
    online: 0x0024_8A28,
    wrong: 0x00C8_2838,
    mark: [0x00F1_F4F8, 0x00DA_E1EA, 0x00A6_B3C4],
    field: [0x0088_94A6, 0x00FF_FFFF, 0x00AE_B5BF],
    button: [
        0x0088_94A6,
        0x00FF_FFFF,
        0x0018_7A1C,
        0x0078_D868,
        0x0024_A028,
    ],
    dots: [0x0024_A028, 0x00D2_D8E0],
    idle: 0x00B2_BAC8,
    menu: [0x0028_313F, 0x00A8_B4C4, 0x0068_788F, 0x004B_596E],
    bar: [0x00E4_E8EE, 0x00A0_ACBC],
    star: [0x00FF_FFFF, 0x00FF_CF70, 0x00FF_E6B0],
};

/// Dark slate and amber, like windows of the classic theme.
const CLASSIC: Colors = Colors {
    paper: PANEL,
    ink: TEXT,
    quiet: MUTED,
    online: OK_GREEN,
    wrong: 0x00FF_6B7E,
    mark: [0x002C_3853, 0x0024_2E46, 0x004A_5A80],
    field: [0x004A_5A80, 0x0011_1724, 0x006E_7C96],
    button: [BORDER, PANEL, ACCENT_DIM, 0, 0],
    dots: [ACCENT, BORDER],
    idle: 0x0058_6580,
    menu: [0x0022_2C43, 0x004A_5A80, 0x0034_4260, 0x002C_3853],
    bar: [0x0011_1724, 0x004A_5A80],
    star: [0x00FF_F2D0, 0x00F4_B41A, 0x00FF_D166],
};

impl Colors {
    pub fn of(aurora: bool) -> &'static Self {
        if aurora { &AURORA } else { &CLASSIC }
    }
}

/// The card of the classic theme: its size, and the part at its left with the star and the clock.
const CARD: (i32, i32) = (640, 300);
const BRAND: i32 = 222;
/// Space around the list in the card, and below it for the words.
const AROUND: i32 = 10;
const WORDS: i32 = 40;

/// Height of the panel with the accounts.
pub fn panel_height(aurora: bool) -> i32 {
    match aurora {
        true => glass::panel(Rect::new(0, 0, 0, FRAME.1)).h,
        false => CARD.1 - AROUND - WORDS,
    }
}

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
        let aurora = login.is_aurora();
        let (w, h) = if aurora { FRAME } else { CARD };
        let rise = (256 - login.shown(now)) * 20 / 256;
        // The star above the glass stays on small screens.
        let (middle, least) = if aurora { (53, STAR + 4) } else { (50, 4) };
        let y = screen.h * middle / 100 - h / 2 + rise;
        let frame = Rect::new((screen.w - w) / 2, y.max(least), w, h);
        let panel = match aurora {
            true => glass::panel(frame),
            false => Rect::new(
                frame.x + BRAND + AROUND,
                frame.y + AROUND,
                w - BRAND - 2 * AROUND,
                panel_height(false),
            ),
        };
        let opened = (ease_in_out_quad((login.opened as u32) << 8) >> 8) as i32;
        let between = |from: i32, to: i32| from + (to - from) * opened / 256;

        let size = between(PICTURE, PICTURE_GROWN);
        let own = Rect::new(
            panel.x + if aurora { 42 } else { 20 },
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
        let middle = self.panel.x + self.panel.w / 2 + if index == 0 { -66 } else { 66 };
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
    let aurora = login.is_aurora();
    let colors = Colors::of(aurora);
    if aurora {
        let place = (screen.w / 2, frame.y - STAR + 2);
        emblem(canvas, login, place, screen, now);
    }
    // The frame appears below the star, and vanishes after logging in.
    let seen = login.shown(now).min(256 - login.left(now));
    if seen == 0 {
        if !aurora {
            emblem(canvas, login, brand_star(frame), screen, now);
        }
        return;
    }
    let all = frame.grow(20).intersect(screen);
    if seen < 256 {
        canvas.save(all, pixels(&mut login.below));
    }
    match aurora {
        true => login.glass.draw(canvas, frame.x, frame.y),
        false => card(canvas, login, frame),
    }

    let saved = canvas.clip();
    canvas.set_clip(layout.panel);
    if layout.opened < 256 {
        list(canvas, login, layout);
        // The others make place for the chosen one.
        canvas.rounded(layout.panel, 7, colors.paper, layout.opened.min(255) as u8);
    }
    chosen(canvas, login, layout, now);
    canvas.set_clip(saved);

    for index in 0..2 {
        let active = index == 0 || login.can_cancel();
        let color = if active { WHITE } else { colors.idle };
        let area = layout.word(index);
        let x = area.x + 10;
        let y = area.y + (area.h - font::TEXT.capitals) / 2;
        canvas.text(&font::TEXT, x, y, word(index), color);
    }
    if let Some(entry) = login.menu {
        menu(canvas, layout, colors, entry);
    }

    if seen < 256 {
        canvas.fade(all, pixels(&mut login.below), seen.min(255) as u8);
    }
    // The star is in front of the card.
    if !aurora {
        emblem(canvas, login, brand_star(frame), screen, now);
    }
}

/// Middle and top of the star on the card.
fn brand_star(frame: Rect) -> (i32, i32) {
    (frame.x + BRAND / 2, frame.y + 26)
}

/// The card of the classic theme with the name of the system, the time and the date.
fn card(canvas: &mut Canvas, login: &Login, frame: Rect) {
    for (grow, light) in [(12, 18), (8, 26), (4, 38), (1, 60)] {
        let shadow = frame.grow(grow);
        let shadow = Rect::new(shadow.x, shadow.y + 4, shadow.w, shadow.h);
        canvas.rounded(shadow, 10 + grow, 0x0002_040A, light);
    }
    canvas.rounded(frame, 10, BORDER, 255);
    let inner = inset(frame, 1);
    canvas.rounded(inner, 9, PANEL, 255);
    // The part at the left is darker toward the bottom.
    let saved = canvas.clip();
    let brand = Rect::new(inner.x, inner.y, BRAND, inner.h);
    canvas.set_clip(brand.intersect(saved));
    let whole = Rect::new(brand.x, brand.y, inner.w, brand.h);
    gradient(canvas, whole, 9, 0x0024_2F4A, 0x0012_1828);
    canvas.set_clip(saved);
    // A line of light between both parts, which fades at its ends.
    for y in 0..inner.h {
        let end = y.min(inner.h - 1 - y);
        let light = (end * 4).min(230) as u8;
        canvas.tint(
            Rect::new(brand.x + brand.w, brand.y + y, 1, 1),
            ACCENT,
            light,
        );
    }
    let row = |y: i32, h: i32| Rect::new(brand.x, frame.y + y, brand.w, h);
    canvas.text_centered(&font::TITLE, row(118, 20), "Hollow Star OS", TEXT);
    let Some(time) = login.time else { return };
    let mut text = Text::<24>::default();
    let _ = write!(text, "{:02}:{:02}", time.hour, time.minute);
    canvas.text_centered(&font::CLOCK, row(164, 60), &text, TEXT);
    let months = tr(
        [
            "January",
            "February",
            "March",
            "April",
            "May",
            "June",
            "July",
            "August",
            "September",
            "October",
            "November",
            "December",
        ],
        [
            "stycznia",
            "lutego",
            "marca",
            "kwietnia",
            "maja",
            "czerwca",
            "lipca",
            "sierpnia",
            "września",
            "października",
            "listopada",
            "grudnia",
        ],
    );
    let month = months[usize::from(time.month.max(1) - 1) % 12];
    let mut text = Text::<32>::default();
    let _ = write!(text, "{} {month} {}", time.day, time.year);
    canvas.text_centered(&font::TEXT, row(238, 20), &text, ACCENT_AMBER);
}

/// The star. It begins in the middle of the screen and goes to its place, whose middle and top are
/// given. After
/// logging in it comes back, with words below it that say what happens.
fn emblem(canvas: &mut Canvas, login: &mut Login, place: (i32, i32), screen: Rect, now: u64) {
    // The night sky has a large star in the middle. This one goes inside of it, and the words below.
    let ends = login.farewell.is_some() && login.picture == Picture::Night;
    let night = ends || login.leaving.is_some() && login.picture == Picture::Night;
    let (middle, words_at) = match night {
        true => (screen.h / 2 - 47, 112),
        false => (screen.h * 47 / 100 - STAR / 2, STAR + 8),
    };
    let y = middle + (place.1 - middle) * login.risen(now) / 256;
    let x = screen.w / 2 + (place.0 - screen.w / 2) * login.risen(now) / 256;
    let seen = login.star_seen(now);
    if seen == 0 {
        return;
    }
    let all = Rect::new(x - 220, y, 440, words_at + 76).intersect(screen);
    if seen < 256 {
        canvas.save(all, pixels(&mut login.below));
    }
    login.star.draw(canvas, x - STAR / 2, y);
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
    if let Some(kind) = login.farewell {
        let words = match kind {
            0 => tr("Logging out", "Wylogowywanie"),
            1 => tr("Restarting", "Uruchamianie ponownie"),
            2 => tr("Switching off", "Wyłączanie"),
            _ => tr(
                "You can now switch the computer off.",
                "Możesz teraz wyłączyć komputer przyciskiem.",
            ),
        };
        let used = Canvas::wrapped_height(&font::TITLE, all.w - 32, words);
        let line = Rect::new(all.x + 16, y + words_at + 3, all.w - 32, used);
        canvas.text_wrapped(&font::TITLE, line, words, WHITE, Align::Center);
        if kind < 3 {
            let colors = [Colors::of(login.is_aurora()).star[2], 0x0058_6580];
            dots(canvas, screen.w / 2 - 15, line.y + used + 6, colors, now);
        }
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
    let colors = Colors::of(login.is_aurora());
    let first = layout.row(login, 0);
    // The mark glides from row to row.
    let mark = Rect::new(first.x, first.y + login.marked / 16, first.w, first.h);
    gradient(canvas, mark, 6, colors.mark[0], colors.mark[1]);
    canvas.outline(mark, 6, colors.mark[2]);
    if !login.is_aurora() {
        canvas.rounded(
            Rect::new(mark.x, mark.y + 10, 3, mark.h - 20),
            1,
            ACCENT,
            255,
        );
    }
    for (i, person) in login.people.iter().enumerate() {
        let row = layout.row(login, i);
        if row.intersect(layout.panel).h == 0 {
            continue;
        }
        // The chosen one is drawn on its way while the account opens.
        if i != login.chosen || layout.opened == 0 {
            let area = layout.row_picture(row);
            picture(canvas, login, area, i);
            let x = area.x + area.w + 16;
            let y = row.y + (row.h - font::TITLE.capitals) / 2 - 8;
            canvas.text(&font::TITLE, x, y, &person.name, colors.ink);
        }
        let x = row.x + 12 + PICTURE + 16;
        let y = row.y + row.h / 2 + 8;
        let end = canvas.text(&font::TEXT, x, y, kind(person.admin), colors.quiet);
        if login.online[i] {
            let text = tr(", logged in", ", konto zalogowane");
            canvas.text(&font::TEXT, end, y, text, colors.online);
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
        canvas.rounded(bar, 4, colors.bar[0], 255);
        let length = (bar.h * layout.panel.h / (layout.panel.h + furthest)).max(24);
        let y = bar.y + (bar.h - length) * (login.scrolled / 16) / furthest;
        canvas.rounded(Rect::new(bar.x, y, bar.w, length), 4, colors.bar[1], 255);
    }
}

/// The chosen account: its picture and name, and the password field with the round button.
fn chosen(canvas: &mut Canvas, login: &Login, layout: &Layout, now: u64) {
    if layout.opened == 0 {
        return;
    }
    let colors = Colors::of(login.is_aurora());
    let person = &login.people.all[login.chosen];
    picture(canvas, login, layout.picture, login.chosen);
    let (x, y) = layout.name;
    canvas.text(&font::TITLE, x, y, &person.name, colors.ink);
    // The rest appears in the second half of the way.
    let shown = ((layout.opened - 128) * 2).clamp(0, 255);
    if shown == 0 {
        return;
    }
    let ink = |color: u32| lerp_color(colors.paper, color, shown as u8);
    let field = layout.field;
    let line = field.y + (field.h - font::TEXT.capitals) / 2;
    if login.leaving.is_some() {
        canvas.text(&font::TEXT, x, line, tr("Welcome", "Witaj"), colors.quiet);
        dots(
            canvas,
            x + font::TEXT.width(tr("Welcome", "Witaj")) + 14,
            line,
            colors.dots,
            now,
        );
        return;
    }
    if !person.password {
        let hint = match login.locked == Some(login.chosen) {
            true => tr("Press Enter to unlock", "Naciśnij Enter, aby odblokować"),
            false => tr("Press Enter to log in", "Naciśnij Enter, aby się zalogować"),
        };
        canvas.text(&font::TEXT, x, line, hint, ink(colors.quiet));
        return;
    }
    let wrong = login.wrong.is_some();
    let edge = if wrong { colors.wrong } else { colors.field[0] };
    // The field unrolls from the picture.
    let part = (ease_out_cubic((shown as u32 + 1) << 8) >> 8) as i32;
    let width = field.w * part / 256;
    canvas.rounded(Rect::new(field.x, field.y, width, field.h), 3, edge, 255);
    let paper = inset(Rect::new(field.x, field.y, width, field.h), 1);
    canvas.rounded(paper, 2, colors.field[1], 255);
    let saved = canvas.clip();
    canvas.set_clip(
        Rect::new(field.x + 4, field.y, width - BUTTON / 2 - 8, field.h).intersect(saved),
    );
    let hint = tr("Password", "Hasło");
    let start = canvas.text(&font::TEXT, field.x + 8, line, hint, ink(colors.field[2])) + 7;
    // Long passwords move to the left, so that the end can be seen.
    let mut typed = Text::<192>::default();
    for _ in login.password.chars() {
        typed.push('•');
    }
    let room = field.x + field.w - BUTTON / 2 - 12;
    let length = font::BOLD.width(&typed);
    let start = if start + length > room {
        canvas.fill(inset(paper, 2), colors.field[1]);
        (room - length).min(field.x + 8)
    } else {
        start
    };
    let end = canvas.text(&font::BOLD, start, line, &typed, colors.ink);
    if !login.effects || (now / 530).is_multiple_of(2) {
        canvas.fill(
            Rect::new(end + 1, line - 3, 1, font::TEXT.capitals + 6),
            colors.ink,
        );
    }
    canvas.set_clip(saved);

    let ball = Rect::new(
        field.x + width - BUTTON / 2,
        layout.button.y,
        BUTTON,
        BUTTON,
    );
    round_button(canvas, ball, edge, colors);
    if wrong {
        let mut text = Text::<64>::default();
        let _ = match login.waits {
            0 => write!(text, "{}", tr("The password is wrong.", "Hasło jest złe.")),
            seconds => write!(
                text,
                "{} {seconds} s.",
                tr(
                    "Too many wrong passwords. Wait",
                    "Za dużo złych haseł. Poczekaj"
                )
            ),
        };
        canvas.text(&font::TEXT, x, field.y + field.h + 12, &text, colors.wrong);
    } else if login.locked == Some(login.chosen) {
        let text = tr("The screen is locked.", "Ekran jest zablokowany.");
        canvas.text(
            &font::TEXT,
            x,
            field.y + field.h + 12,
            text,
            ink(colors.quiet),
        );
    }
}

/// Three dots that light up one after another, while the desktop starts.
fn dots(canvas: &mut Canvas, x: i32, y: i32, colors: [u32; 2], now: u64) {
    for i in 0..3 {
        let on = now / 160 % 3 == i as u64;
        let area = Rect::new(x + i * 12, y + 3, 6, 6);
        canvas.rounded(area, 3, if on { colors[0] } else { colors[1] }, 255);
    }
}

/// The picture of the account `index` in a thin frame, with a shine.
fn picture(canvas: &mut Canvas, login: &Login, area: Rect, index: usize) {
    let person = &login.people.all[index];
    let photo = login.people.photo(index);
    if !login.is_aurora() {
        return accounts::picture(canvas, area, &person.name, person.face, photo);
    }
    let shadow = Rect::new(area.x, area.y + 1, area.w + 1, area.h + 1);
    canvas.rounded(shadow, 5, 0x0020_2A38, 60);
    canvas.rounded(area, 4, 0x00A4_ABB6, 255);
    canvas.rounded(inset(area, 1), 3, 0x00FF_FFFF, 255);
    let inner = inset(area, 4);
    if accounts::draw_photo(canvas, inner, 2, person.face, photo) {
        return;
    }
    let color = person.face.color(&person.name);
    let top = lerp_color(color, 0x00FF_FFFF, 90);
    gradient(canvas, inner, 2, top, lerp_color(color, 0x000A_1018, 90));
    let shine = Rect::new(inner.x, inner.y, inner.w, inner.h * 45 / 100);
    if accounts::draw_symbol(canvas, inner, person.face) {
        return canvas.rounded_parts(shine, [2, 0], 0x00FF_FFFF, 30);
    }
    let font = match area.w {
        60.. => &font::HEADING,
        _ => &font::TITLE,
    };
    let mut bytes = [0; 4];
    let letter = accounts::letter(&person.name, &mut bytes);
    let below = Rect::new(inner.x, inner.y + 1, inner.w, inner.h);
    canvas.text_centered(font, below, letter, lerp_color(color, 0, 170));
    canvas.text_centered(font, inner, letter, WHITE);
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

/// The button with an arrow, in a ring at the end of the field.
fn round_button(canvas: &mut Canvas, ball: Rect, edge: u32, colors: &Colors) {
    canvas.rounded(ball, ball.w / 2, edge, 255);
    let ring = inset(ball, 1);
    canvas.rounded(ring, ring.w / 2, colors.button[1], 255);
    let green = inset(ball, 4);
    canvas.rounded(green, green.w / 2, colors.button[2], 255);
    let inner = inset(green, 1);
    match colors.button[3] {
        // The color that the user has chosen.
        0 => canvas.rounded(inner, inner.w / 2, ACCENT, 255),
        top => gradient(canvas, inner, inner.w / 2, top, colors.button[4]),
    }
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

fn menu(canvas: &mut Canvas, layout: &Layout, colors: &Colors, chosen: usize) {
    let area = layout.menu();
    let shadow = Rect::new(area.x + 1, area.y + 3, area.w, area.h);
    canvas.rounded(shadow, 7, 0x0005_080F, 90);
    canvas.rounded(area, 6, colors.menu[0], 244);
    canvas.outline(area, 6, colors.menu[1]);
    let names = tr(["Switch off", "Restart"], ["Wyłącz", "Uruchom ponownie"]);
    for (i, name) in names.into_iter().enumerate() {
        let entry = layout.entry(i);
        if i == chosen {
            gradient(canvas, entry, 4, colors.menu[2], colors.menu[3]);
        }
        let y = entry.y + (entry.h - font::TEXT.capitals) / 2;
        canvas.text(&font::TEXT, entry.x + 10, y, name, WHITE);
    }
}
