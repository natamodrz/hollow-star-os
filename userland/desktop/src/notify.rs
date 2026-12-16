//! System toast notifications displayed in the top-right corner of the desktop.

use libdelta::delta_abi::{NOTIFY_OK, NOTIFY_WARN};
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::theme::{OK_GREEN, WARN_RED};
use libdelta_ui::{
    ACCENT, Align, BORDER, Canvas, MUTED, PANEL, Rect, TEXT, Text, font, glass, theme,
};

use crate::shell::TOPBAR_HEIGHT;

const MAX_TOASTS: usize = 4;
const WIDTH: i32 = 304;
const HEIGHT: i32 = 72;
const MARGIN: i32 = 12;
const GAP: i32 = 10;
const DEFAULT_MS: u64 = 4500;

struct Toast {
    title: Text<64>,
    body: Text<160>,
    kind: u32,
    until: u64,
}

#[derive(Default)]
pub struct NotifyStore {
    items: [Option<Toast>; MAX_TOASTS],
}

impl NotifyStore {
    pub fn push(
        &mut self,
        title: &str,
        body: &str,
        kind: u32,
        timeout_ms: u64,
        now: u64,
        screen: Rect,
    ) -> Rect {
        let old = self.bounds(screen);
        let duration = if timeout_ms == 0 {
            DEFAULT_MS
        } else {
            timeout_ms.clamp(1500, 15_000)
        };
        let toast = Toast {
            title: Text::from(title),
            body: Text::from(body),
            kind,
            until: now.saturating_add(duration),
        };
        if let Some(slot) = self.items.iter_mut().find(|s| s.is_none()) {
            *slot = Some(toast);
        } else {
            // Drop oldest notification to make room.
            self.items.rotate_left(1);
            self.items[MAX_TOASTS - 1] = Some(toast);
        }
        sound::play(if kind == NOTIFY_WARN {
            Sound::Exclamation
        } else {
            Sound::Notice
        });
        let new = self.bounds(screen);
        if old.is_empty() { new } else { old.union(new) }
    }

    pub fn expire(&mut self, now: u64, screen: Rect) -> Option<Rect> {
        let before = self.bounds(screen);
        let mut changed = false;
        for slot in &mut self.items {
            if slot.as_ref().is_some_and(|t| now >= t.until) {
                *slot = None;
                changed = true;
            }
        }
        if changed {
            // Compact active toasts upward.
            let mut write = 0;
            for read in 0..MAX_TOASTS {
                if self.items[read].is_some() {
                    if write != read {
                        self.items[write] = self.items[read].take();
                    }
                    write += 1;
                }
            }
            Some(before)
        } else {
            None
        }
    }

    pub fn click(&mut self, x: i32, y: i32, screen: Rect) -> Option<Rect> {
        let before = self.bounds(screen);
        let mut slot_y = TOPBAR_HEIGHT + MARGIN;
        let left = screen.w - WIDTH - MARGIN;
        for i in 0..MAX_TOASTS {
            if self.items[i].is_some() {
                let r = Rect::new(left, slot_y, WIDTH, HEIGHT);
                if r.contains(x, y) {
                    self.items[i] = None;
                    for j in i..MAX_TOASTS - 1 {
                        self.items[j] = self.items[j + 1].take();
                    }
                    return Some(before);
                }
                slot_y += HEIGHT + GAP;
            }
        }
        None
    }

    pub fn any(&self) -> bool {
        self.items.iter().any(Option::is_some)
    }

    pub fn bounds(&self, screen: Rect) -> Rect {
        let count = self.items.iter().flatten().count() as i32;
        if count == 0 {
            return Rect::new(0, 0, 0, 0);
        }
        let left = screen.w - WIDTH - MARGIN;
        let top = TOPBAR_HEIGHT + MARGIN;
        let h = count * HEIGHT + (count - 1) * GAP;
        Rect::new(left - 2, top - 2, WIDTH + 4, h + 4)
    }

    pub fn draw(
        &self,
        canvas: &mut Canvas,
        screen: Rect,
        area: Rect,
        blur: usize,
        buf: &mut [u32],
        scratch: &mut [u32],
    ) {
        let mut y = TOPBAR_HEIGHT + MARGIN;
        let x = screen.w - WIDTH - MARGIN;
        for toast in self.items.iter().flatten() {
            let card = Rect::new(x, y, WIDTH, HEIGHT);
            y += HEIGHT + GAP;
            if card.intersect(area).is_empty() {
                continue;
            }
            let accent = match toast.kind {
                NOTIFY_OK => OK_GREEN,
                NOTIFY_WARN => WARN_RED,
                _ => ACCENT,
            };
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
            // Left accent strip
            canvas.rounded(
                Rect::new(card.x + 6, card.y + 10, 4, card.h - 20),
                2,
                accent,
                255,
            );
            // Title + close '×'
            let title_area = Rect::new(card.x + 18, card.y + 8, card.w - 40, 20);
            canvas.text_wrapped(&font::BOLD, title_area, &toast.title, TEXT, Align::Left);
            canvas.text(&font::TEXT, card.x + card.w - 20, card.y + 8, "×", MUTED);
            // Body
            if !toast.body.is_empty() {
                let body_area = Rect::new(card.x + 18, card.y + 30, card.w - 28, card.h - 36);
                canvas.text_wrapped(&font::TEXT, body_area, &toast.body, MUTED, Align::Left);
            }
        }
    }
}
