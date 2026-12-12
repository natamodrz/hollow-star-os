//! List of pages at the left edge of a window. A list taller than the window scrolls: the wheel
//! over it ([`Sidebar::scroll`]), its bar ([`Sidebar::view`] with a `ScrollBar`), and the keys,
//! after which [`Sidebar::follow`] shows the selected page.

use crate::icons::{self, Icon};
use crate::scroll::{self, View};
use crate::{ACCENT, ACCENT_DIM, BORDER, Canvas, PANEL, Rect, TEXT, font, glass, pages, theme};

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
    /// Pixels of the list above the window.
    pub scrolled: i32,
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

    /// Pages and where they start when nothing is scrolled.
    fn places(&self) -> impl Iterator<Item = (&'a str, i32)> {
        let text = self.pages;
        let mut y = EDGE;
        self.titles().map(move |page| {
            if pages::property(text, page, "group").is_some() {
                y += GAP;
            }
            y += ROW;
            (page, y - ROW)
        })
    }

    /// The visible part of the list and the place of its bar.
    pub fn view(&self) -> View {
        let total = self.places().last().map_or(0, |row| row.1) + ROW + EDGE;
        let mut view = View {
            area: Rect::new(WIDTH - scroll::WIDTH - 2, 4, scroll::WIDTH, self.height - 8),
            total,
            visible: self.height.max(1),
            first: 0,
        };
        view.first = self.scrolled.clamp(0, view.last());
        view
    }

    /// Moves the list by `pixels` (positive: down to later pages).
    pub fn scroll(&mut self, pixels: i32) {
        self.scrolled = (self.view().first + pixels).clamp(0, self.view().last());
    }

    /// Scrolls so that the selected page is visible.
    pub fn follow(&mut self) {
        let Some((_, top)) = self.places().nth(self.selected) else {
            return;
        };
        let first = self.view().first;
        if top - EDGE < first {
            self.scrolled = top - EDGE;
        } else if top + ROW + EDGE > first + self.height {
            self.scrolled = top + ROW + EDGE - self.height;
        }
    }

    /// Places of all pages on the window.
    fn rows(&self) -> impl Iterator<Item = (&'a str, Rect)> {
        let hidden = self.view().first;
        let place = |y| Rect::new(8, y, WIDTH - 16 - scroll::WIDTH / 2, ROW - 2);
        self.places()
            .map(move |(page, y)| (page, place(y - hidden)))
    }

    /// Page at a point.
    pub fn hit(&self, x: i32, y: i32) -> Option<usize> {
        self.rows().position(|row| row.1.contains(x, y))
    }

    /// `held`: the bar of [`Self::view`] is being dragged.
    pub fn draw(&self, canvas: &mut Canvas, held: bool) {
        canvas.fill(Rect::new(0, 0, WIDTH, self.height), PANEL);
        let clear = theme::aurora();
        if clear {
            glass::shine(canvas, Rect::new(0, 0, WIDTH, self.height), 0, 130);
        }
        canvas.fill(Rect::new(WIDTH - 1, 0, 1, self.height), BORDER);
        let whole = canvas.clip();
        canvas.set_clip(Rect::new(0, 0, WIDTH - 1, self.height));
        for (i, (page, row)) in self.rows().enumerate() {
            if i == self.selected {
                if clear {
                    glass::tile(canvas, row, 7, (ACCENT, 120));
                } else {
                    canvas.rounded(row, 7, ACCENT_DIM, 255);
                }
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
        self.view().draw(canvas, held);
        canvas.set_clip(whole);
    }
}
