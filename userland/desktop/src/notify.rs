//! Notifications: cards in the top-right corner for a few seconds, and all of them in a panel under
//! the bell of the top bar until the user removes them. A card may ask something with buttons.

use core::fmt::Write;

use libdelta::Result;
use libdelta::delta_abi::{NOTIFY_MAX_ACTIONS, NOTIFY_OK, NOTIFY_WARN};
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::theme::{OK_GREEN, WARN_RED};
use libdelta_ui::{
    ACCENT, ACCENT_DIM, Align, BG, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font,
    glass, icons, theme,
};

use crate::shell::TOPBAR_HEIGHT;

/// Cards in the corner at the same time.
const MAX_TOASTS: usize = 4;
/// Notifications in the panel. A new one takes the place of the oldest.
const MAX: usize = 20;
const WIDTH: i32 = 304;
const HEIGHT: i32 = 72;
/// With buttons.
const TALL: i32 = 112;
const BUTTON: i32 = 28;
const MARGIN: i32 = 12;
const GAP: i32 = 10;
const DEFAULT_MS: u64 = 4500;
/// Around the cards in the panel, and its first line.
const PAD: i32 = 10;
const HEADER: i32 = 38;
const BELL: i32 = 18;

struct Notice {
    id: u32,
    /// Who sent it, and for which account (0: for everybody).
    pid: u64,
    user: u32,
    title: Text<64>,
    body: Text<160>,
    actions: [Text<32>; NOTIFY_MAX_ACTIONS],
    kind: u32,
    since: u64,
    /// Until when it is in the corner, or 0.
    until: u64,
    is_new: bool,
}

impl Notice {
    fn is_for(&self, user: u32) -> bool {
        self.user == 0 || self.user == user
    }

    fn asks(&self) -> bool {
        !self.actions[0].is_empty()
    }

    fn height(&self) -> i32 {
        if self.asks() { TALL } else { HEIGHT }
    }

    fn button(&self, card: Rect, index: usize) -> Rect {
        let count = self.actions.iter().filter(|a| !a.is_empty()).count() as i32;
        let room = card.w - 30;
        let width = (room - 8 * (count - 1).max(0)) / count.max(1);
        let x = card.x + 18 + index as i32 * (width + 8);
        Rect::new(x, card.y + card.h - BUTTON - 10, width, BUTTON)
    }

    fn close_area(card: Rect) -> Rect {
        Rect::new(card.x + card.w - 30, card.y, 30, 30)
    }

    fn hit(&self, card: Rect, x: i32, y: i32) -> Option<Hit> {
        if !card.contains(x, y) {
            return None;
        }
        let mut actions = self.actions.iter().enumerate();
        let action = actions.find(|(i, a)| !a.is_empty() && self.button(card, *i).contains(x, y));
        Some(match action {
            Some((action, _)) => Hit::Action(self.id, action),
            None if Self::close_area(card).contains(x, y) => Hit::Close(self.id),
            None => Hit::Card(self.id),
        })
    }

    fn draw(&self, canvas: &mut Canvas, card: Rect, age: Option<u64>) {
        let accent = match self.kind {
            NOTIFY_OK => OK_GREEN,
            NOTIFY_WARN => WARN_RED,
            _ => ACCENT,
        };
        let strip = Rect::new(card.x + 6, card.y + 10, 4, card.h - 20);
        canvas.rounded(strip, 2, accent, 255);
        let mut right = card.x + card.w - 20;
        canvas.text(&font::TEXT, right, card.y + 8, "×", MUTED);
        if let Some(age) = age {
            let text = age_text(age);
            right -= font::TEXT.width(&text) + 8;
            canvas.text(&font::TEXT, right, card.y + 8, &text, MUTED);
        }
        let title = Rect::new(card.x + 18, card.y + 8, right - card.x - 24, 20);
        canvas.text_wrapped(&font::BOLD, title, &self.title, TEXT, Align::Left);
        if !self.body.is_empty() {
            let body = Rect::new(card.x + 18, card.y + 30, card.w - 28, HEIGHT - 36);
            canvas.text_wrapped(&font::TEXT, body, &self.body, MUTED, Align::Left);
        }
        for (i, action) in self.actions.iter().enumerate() {
            if action.is_empty() {
                continue;
            }
            let area = self.button(card, i);
            let (color, text) = match i {
                0 => (ACCENT, BG),
                _ => (PANEL_ALT, TEXT),
            };
            canvas.rounded(area, 7, color, 255);
            canvas.text_centered(&font::BOLD, area, action, text);
        }
    }
}

fn age_text(ms: u64) -> Text<16> {
    let mut text = Text::default();
    let minutes = ms / 60_000;
    let _ = match minutes {
        0 => write!(text, "{}", tr("now", "teraz")),
        1..60 => write!(text, "{minutes} min"),
        _ => write!(text, "{} {}", minutes / 60, tr("h", "godz.")),
    };
    text
}

/// What is at a point.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hit {
    /// Button of a notification.
    Action(u32, usize),
    /// Its `×`.
    Close(u32),
    Card(u32),
    /// Removes all.
    Clear,
}

pub struct NotifyStore {
    /// The oldest first, without gaps.
    items: &'static mut [Option<Notice>; MAX],
    last_id: u32,
    /// How many of the newest are above the upper edge of the panel.
    scrolled: usize,
}

/// A new notification, as it came from a program.
pub struct Message<'a> {
    pub pid: u64,
    pub user: u32,
    pub title: &'a str,
    pub body: &'a str,
    pub actions: [&'a str; NOTIFY_MAX_ACTIONS],
    pub kind: u32,
    pub timeout_ms: u64,
}

/// Place of the bell in the top bar, right of the system tray.
pub fn bell_area(screen: Rect) -> Rect {
    Rect::new(screen.w - 8 - BELL - 9, 3, BELL + 18, TOPBAR_HEIGHT - 7)
}

impl NotifyStore {
    pub fn new() -> Result<Self> {
        Ok(Self {
            items: crate::empty_places()?,
            last_id: 0,
            scrolled: 0,
        })
    }

    /// Keeps a notification, and shows it in the corner if it is for `user`, who uses the computer
    /// now. A question takes the place of an earlier one of the same program.
    pub fn push(&mut self, message: &Message, user: u32, panel_open: bool, now: u64) {
        let asks = !message.actions[0].is_empty();
        if asks {
            self.retain(|n| n.pid != message.pid || !n.asks());
        }
        if self.items[MAX - 1].is_some() {
            self.items[0] = None;
            self.items.rotate_left(1);
        }
        let duration = match message.timeout_ms {
            0 => DEFAULT_MS,
            ms => ms.clamp(1500, 15_000),
        };
        self.last_id = self.last_id.wrapping_add(1);
        let notice = Notice {
            id: self.last_id,
            pid: message.pid,
            user: message.user,
            title: Text::from(message.title),
            body: Text::from(message.body),
            actions: message.actions.map(Text::from),
            kind: message.kind,
            since: now,
            until: 0,
            is_new: true,
        };
        let shown = notice.is_for(user);
        let place = self.items.iter_mut().find(|item| item.is_none());
        let notice = place.expect("there is room now").insert(notice);
        if !shown {
            return;
        }
        if panel_open {
            notice.is_new = false;
        } else {
            notice.until = now.saturating_add(duration);
        }
        // The oldest cards leave the corner.
        let mut toasts = self.items.iter_mut().flatten().rev();
        let mut toasts = toasts.by_ref().filter(|n| n.until > 0).skip(MAX_TOASTS);
        toasts.by_ref().for_each(|n| n.until = 0);
        sound::play(match message.kind {
            NOTIFY_WARN => Sound::Exclamation,
            _ => Sound::Notice,
        });
    }

    fn retain(&mut self, keep: impl Fn(&Notice) -> bool) {
        let mut write = 0;
        for read in 0..MAX {
            if self.items[read].as_ref().is_some_and(&keep) {
                self.items.swap(write, read);
                write += 1;
            } else {
                self.items[read] = None;
            }
        }
        self.scrolled = self.scrolled.min(write.saturating_sub(1));
    }

    /// Takes cards out of the corner after their time. Returns whether there were any.
    pub fn expire(&mut self, now: u64) -> bool {
        let mut changed = false;
        for notice in self.items.iter_mut().flatten() {
            if notice.until > 0 && now >= notice.until {
                notice.until = 0;
                changed = true;
            }
        }
        changed
    }

    /// The panel was opened: nothing is new any more, and the corner is free.
    pub fn seen(&mut self, user: u32) {
        self.scrolled = 0;
        for notice in self.items.iter_mut().flatten().filter(|n| n.is_for(user)) {
            (notice.is_new, notice.until) = (false, 0);
        }
    }

    /// Takes a card out of the corner. It stays in the panel, and is no longer new.
    pub fn hide(&mut self, id: u32) {
        if let Some(notice) = self.items.iter_mut().flatten().find(|n| n.id == id) {
            (notice.is_new, notice.until) = (false, 0);
        }
    }

    /// Removes a notification. Returns the program that sent it.
    pub fn remove(&mut self, id: u32) -> Option<u64> {
        let pid = self.items.iter().flatten().find(|n| n.id == id)?.pid;
        self.retain(|n| n.id != id);
        Some(pid)
    }

    pub fn clear(&mut self, user: u32) {
        self.retain(|n| !n.is_for(user));
    }

    /// The account `user` has logged out.
    pub fn forget_user(&mut self, user: u32) {
        self.retain(|n| n.user != user || user == 0);
    }

    /// Nobody would hear the answer to the questions of a program that ended. Returns whether
    /// there were any.
    pub fn forget_questions(&mut self, pid: u64) -> bool {
        let found = self
            .items
            .iter()
            .flatten()
            .any(|n| n.pid == pid && n.asks());
        if found {
            self.retain(|n| n.pid != pid || !n.asks());
        }
        found
    }

    fn toasts(&self, screen: Rect, user: u32) -> impl Iterator<Item = (&Notice, Rect)> {
        let shown = self.items.iter().flatten();
        let shown = shown.filter(move |n| n.until > 0 && n.is_for(user));
        let mut y = TOPBAR_HEIGHT + MARGIN;
        shown.map(move |notice| {
            let card = Rect::new(screen.w - WIDTH - MARGIN, y, WIDTH, notice.height());
            y += card.h + GAP;
            (notice, card)
        })
    }

    /// Whether there are cards in the corner.
    pub fn any(&self, user: u32) -> bool {
        let mut items = self.items.iter().flatten();
        items.any(|n| n.until > 0 && n.is_for(user))
    }

    /// All cards in the corner.
    pub fn bounds(&self, screen: Rect, user: u32) -> Rect {
        let none = Rect::new(0, 0, 0, 0);
        self.toasts(screen, user).fold(none, |all, (_, card)| {
            let card = card.grow(2);
            if all.is_empty() {
                card
            } else {
                all.union(card)
            }
        })
    }

    pub fn toast_at(&self, screen: Rect, user: u32, x: i32, y: i32) -> Option<Hit> {
        self.toasts(screen, user)
            .find_map(|(notice, card)| notice.hit(card, x, y))
    }

    /// The newest first.
    fn list(&self, user: u32) -> impl Iterator<Item = &Notice> {
        let all = self.items.iter().rev().flatten();
        all.filter(move |n| n.is_for(user))
    }

    pub fn panel(&self, screen: Rect, user: u32) -> Rect {
        let width = WIDTH + 2 * PAD;
        let y = TOPBAR_HEIGHT + 4;
        let cards: i32 = self.list(user).map(|n| n.height() + GAP).sum();
        let height = HEADER + if cards == 0 { 64 } else { cards };
        // The dock stays free.
        let height = height.min(screen.h - y - 76);
        Rect::new(screen.w - width - 6, y, width, height)
    }

    fn cards(&self, screen: Rect, user: u32) -> impl Iterator<Item = (&Notice, Rect)> {
        let panel = self.panel(screen, user);
        let mut y = panel.y + HEADER;
        let shown = self.list(user).skip(self.scrolled);
        shown.map_while(move |notice| {
            let card = Rect::new(panel.x + PAD, y, WIDTH, notice.height());
            y += card.h + GAP;
            (card.y + card.h < panel.y + panel.h).then_some((notice, card))
        })
    }

    fn clear_area(panel: Rect) -> Rect {
        let width = font::TEXT.width(clear_text()) + 20;
        Rect::new(panel.x + panel.w - PAD - width, panel.y + 7, width, 24)
    }

    pub fn panel_at(&self, screen: Rect, user: u32, x: i32, y: i32) -> Option<Hit> {
        let panel = self.panel(screen, user);
        if self.list(user).next().is_some() && Self::clear_area(panel).contains(x, y) {
            return Some(Hit::Clear);
        }
        self.cards(screen, user)
            .find_map(|(notice, card)| notice.hit(card, x, y))
    }

    /// Moves the panel by `steps` of the wheel, up for positive ones. Returns whether it moved.
    pub fn scroll(&mut self, screen: Rect, user: u32, steps: i32) -> bool {
        let old = self.scrolled;
        let last = self.list(user).last().map(|n| n.id);
        let ends = self.cards(screen, user).last().map(|(n, _)| n.id) == last;
        if steps > 0 {
            self.scrolled = old.saturating_sub(1);
        } else if steps < 0 && !ends {
            self.scrolled = old + 1;
        }
        self.scrolled != old
    }

    /// What is in the panel, on its glass.
    pub fn draw_panel(&self, canvas: &mut Canvas, screen: Rect, user: u32, now: u64) {
        let panel = self.panel(screen, user);
        let title = tr("Notifications", "Powiadomienia");
        canvas.text(&font::BOLD, panel.x + PAD + 4, panel.y + 11, title, TEXT);
        if self.list(user).next().is_none() {
            let area = Rect::new(panel.x, panel.y + HEADER, panel.w, panel.h - HEADER - 12);
            let text = tr("Nothing new", "Nic nowego");
            return canvas.text_centered(&font::TEXT, area, text, MUTED);
        }
        let clear = Self::clear_area(panel);
        canvas.rounded(clear, 7, PANEL_ALT, 255);
        canvas.text_centered(&font::TEXT, clear, clear_text(), TEXT);
        for (notice, card) in self.cards(screen, user) {
            canvas.rounded(card, 8, BG, 120);
            canvas.outline(card, 8, BORDER);
            notice.draw(canvas, card, Some(now.saturating_sub(notice.since)));
        }
    }

    pub fn draw_bell(&self, canvas: &mut Canvas, screen: Rect, user: u32, open: bool) {
        let area = bell_area(screen);
        if open {
            canvas.rounded(area, 6, ACCENT_DIM, 255);
        }
        let (x, y) = (area.x + 9, area.y + (area.h - BELL) / 2);
        canvas.icon(&icons::TRAY_BELL, x, y, BELL);
        if self.list(user).any(|n| n.is_new) {
            canvas.rounded(Rect::new(x + BELL - 7, y - 1, 9, 9), 4, PANEL, 255);
            canvas.rounded(Rect::new(x + BELL - 6, y, 7, 7), 3, WARN_RED, 255);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &self,
        canvas: &mut Canvas,
        screen: Rect,
        user: u32,
        area: Rect,
        blur: usize,
        buf: &mut [u32],
        scratch: &mut [u32],
    ) {
        for (toast, card) in self.toasts(screen, user) {
            if card.intersect(area).is_empty() {
                continue;
            }
            let tint = if theme::aurora() { 136 } else { 190 };
            if blur > 0 && canvas.frost(card, PANEL, (tint, blur), buf, scratch) {
                canvas.glass(card, 10, buf);
            } else {
                canvas.rounded(card, 10, PANEL, if blur > 0 { 220 } else { 244 });
            }
            if theme::aurora() {
                glass::shine(canvas, card, 10, 44);
                glass::rim(canvas, card, 10);
            } else {
                canvas.outline(card, 10, BORDER);
            }
            toast.draw(canvas, card, None);
        }
    }
}

fn clear_text() -> &'static str {
    tr("Clear all", "Wyczyść")
}
