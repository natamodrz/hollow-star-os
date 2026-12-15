//! Lists of commands that open next to the pointer or below the top bar.

use crate::{
    ACCENT, Align, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, font, glass, press, shadow,
    theme,
};

const ROW: i32 = 28;
const EDGE: i32 = 5;

/// Text of an item, and its key after a tab character.
fn parts(item: &str) -> (&str, &str) {
    item.split_once('\t').unwrap_or((item, ""))
}

/// Place of a menu that starts at this point if it fits into `bounds`.
pub fn area(x: i32, y: i32, items: &[&str], bounds: Rect) -> Rect {
    let width = |item: &&str| {
        let (text, key) = parts(item);
        let space = if key.is_empty() { 0 } else { 26 };
        font::TEXT.width(text) + space + font::TEXT.width(key)
    };
    let w = (items.iter().map(width).max().unwrap_or(0) + 48).min(bounds.w);
    let h = items.len() as i32 * ROW + 2 * EDGE;
    let x = x.min(bounds.x + bounds.w - w).max(bounds.x);
    let y = y.min(bounds.y + bounds.h - h).max(bounds.y);
    Rect::new(x, y, w, h)
}

fn row(area: Rect, index: usize) -> Rect {
    let y = area.y + EDGE + index as i32 * ROW;
    Rect::new(area.x + EDGE, y, area.w - 2 * EDGE, ROW)
}

/// Item at a point.
pub fn hit(area: Rect, count: usize, x: i32, y: i32) -> Option<usize> {
    (0..count).find(|i| row(area, *i).contains(x, y))
}

pub fn draw(canvas: &mut Canvas, area: Rect, items: &[&str], selected: usize) {
    press::without_buttons(|| {
        shadow::MENU.draw(canvas, area, 8);
        if theme::aurora() {
            canvas.rounded(area, 8, PANEL, 240);
            glass::shine(canvas, area, 8, 90);
            glass::rim(canvas, area, 8);
        } else {
            canvas.rounded(area, 8, PANEL, 245);
            canvas.outline(area, 8, BORDER);
        }
        rows(canvas, area, items, selected);
    });
}

/// The items without the panel behind them.
pub fn rows(canvas: &mut Canvas, area: Rect, items: &[&str], selected: usize) {
    for (i, item) in items.iter().enumerate() {
        let row = row(area, i);
        if i == selected {
            if theme::aurora() {
                glass::tile(canvas, row, 5, (ACCENT, 120));
            } else {
                canvas.rounded(row, 5, PANEL_ALT, 255);
            }
            canvas.rounded(Rect::new(row.x, row.y + 6, 3, ROW - 12), 1, ACCENT, 255);
        }
        let y = row.y + (ROW - font::TEXT.capitals) / 2;
        let (text, key) = parts(item);
        let key_w = if key.is_empty() {
            0
        } else {
            font::TEXT.width(key) + 16
        };
        let max_w = (row.w - 26 - key_w).max(1);
        if font::TEXT.width(text) > max_w {
            canvas.text_wrapped(
                &font::TEXT,
                Rect::new(row.x + 14, y, max_w, font::TEXT.capitals + 4),
                text,
                TEXT,
                Align::Left,
            );
        } else if theme::aurora() {
            // Bright things may shine through the glass.
            canvas.shadowed(&font::TEXT, row.x + 14, y, text, TEXT);
        } else {
            canvas.text(&font::TEXT, row.x + 14, y, text, TEXT);
        }
        let x = row.x + row.w - 12 - font::TEXT.width(key);
        canvas.text(&font::TEXT, x, y, key, MUTED);
    }
}
