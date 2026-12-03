//! List of pages at the left edge of a window.

use crate::icons::{self, Icon};
use crate::{ACCENT_DIM, BORDER, Canvas, PANEL, Rect, TEXT, font, pages};

pub const WIDTH: i32 = 176;
const ROW: i32 = 34;
const EDGE: i32 = 10;
/// Between groups.
const GAP: i32 = 14;

pub struct Sidebar<'a> {
    pub pages: &'a str,
    /// Chooses the pages that can be used.
    pub shown: fn(&str, &str) -> bool,
    pub selected: usize,
    pub height: i32,
}

impl<'a> Sidebar<'a> {
    pub fn titles(&self) -> impl Iterator<Item = &'a str> {
        let (text, shown) = (self.pages, self.shown);
        pages::titles(text).filter(move |page| shown(text, page))
    }

    pub fn page(&self) -> &'a str {
        self.titles().nth(self.selected).unwrap_or("")
    }

    pub fn count(&self) -> usize {
        self.titles().count()
    }

    /// Places of all pages. The selected one is always visible.
    fn rows(&self) -> impl Iterator<Item = (&'a str, Rect)> {
        let text = self.pages;
        let places = || {
            let mut y = EDGE;
            self.titles().map(move |page| {
                if pages::property(text, page, "group").is_some() {
                    y += GAP;
                }
                y += ROW;
                (page, y - ROW)
            })
        };
        let bottom = places().nth(self.selected).map_or(0, |row| row.1) + ROW + EDGE;
        let hidden = (bottom - self.height).max(0);
        let place = |y| Rect::new(8, y, WIDTH - 16, ROW - 2);
        places().map(move |(page, y)| (page, place(y - hidden)))
    }

    /// Page at a point.
    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.rows().position(|row| row.1.contains(x, y))
    }

    pub fn draw(&self, canvas: &mut Canvas) {
        canvas.fill(Rect::new(0, 0, WIDTH, self.height), PANEL);
        canvas.fill(Rect::new(WIDTH - 1, 0, 1, self.height), BORDER);
        for (i, (page, row)) in self.rows().enumerate() {
            if i == self.selected {
                canvas.rounded(row, 7, ACCENT_DIM, 255);
            }
            let name = pages::property(self.pages, page, "icon").unwrap_or("app");
            let icon: Option<&Icon> = icons::small(name).or(icons::small("app"));
            if let Some(icon) = icon {
                canvas.icon(icon, row.x + 7, row.y + 4, 24);
            }
            let y = row.y + (row.h - font::TEXT.capitals) / 2;
            let label = font::TEXT.shorten(pages::local(page), row.w - 46);
            canvas.text(&font::TEXT, row.x + 40, y, &label, TEXT);
        }
    }
}
