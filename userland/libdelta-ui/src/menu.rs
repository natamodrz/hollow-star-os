//! Lists of commands that open next to the pointer or below the top bar.

use crate::{ACCENT, BORDER, Canvas, PANEL, PANEL_ALT, Rect, TEXT, font};

const ROW: i32 = 28;
const EDGE: i32 = 5;

/// Place of a menu that starts at this point if it fits into `bounds`.
pub fn area(x: i32, y: i32, items: &[&str], bounds: Rect) -> Rect {
    let widest = items.iter().map(|item| font::TEXT.width(item)).max();
    let w = widest.unwrap_or(0) + 48;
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
    canvas.rounded(area, 8, PANEL, 245);
    canvas.outline(area, 8, BORDER);
    for (i, item) in items.iter().enumerate() {
        let row = row(area, i);
        if i == selected {
            canvas.rounded(row, 5, PANEL_ALT, 255);
            canvas.rounded(Rect::new(row.x, row.y + 6, 3, ROW - 12), 1, ACCENT, 255);
        }
        let y = row.y + (ROW - font::TEXT.capitals) / 2;
        canvas.text(&font::TEXT, row.x + 14, y, item, TEXT);
    }
}
