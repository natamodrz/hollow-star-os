//! Bars that show and choose the visible part of something long.

use crate::{BORDER, Canvas, MUTED, Rect};

pub const WIDTH: i32 = 12;
const SHORTEST: i32 = 28;

/// What is visible, in any unit.
#[derive(Clone, Copy)]
pub struct View {
    /// Place of the bar.
    pub area: Rect,
    pub total: i32,
    pub visible: i32,
    pub first: i32,
}

impl View {
    /// Largest possible `first`.
    pub fn last(&self) -> i32 {
        (self.total - self.visible).max(0)
    }

    /// The part that can be dragged. There is none if everything is visible.
    fn thumb(&self) -> Option<Rect> {
        let Rect { x, y, w, h } = self.area;
        let last = self.last();
        let size = (h * self.visible / self.total.max(1)).max(SHORTEST);
        let way = (h - size) * self.first.clamp(0, last) / last.max(1);
        (last > 0 && size < h).then_some(Rect::new(x + 3, y + way, w - 6, size))
    }

    pub fn draw(&self, canvas: &mut Canvas, held: bool) {
        if let Some(thumb) = self.thumb() {
            let color = if held { MUTED } else { BORDER };
            canvas.rounded(thumb, thumb.w / 2, color, 255);
        }
    }
}

#[derive(Default)]
pub struct ScrollBar {
    /// Where the thumb is held, from its top.
    held: Option<i32>,
}

impl ScrollBar {
    pub fn held(&self) -> bool {
        self.held.is_some()
    }

    pub fn release(&mut self) {
        self.held = None;
    }

    /// Starts to drag if the point is on the bar. Returns the new `first`.
    pub fn press(&mut self, view: &View, x: i32, y: i32) -> Option<i32> {
        let thumb = view.thumb().filter(|_| view.area.contains(x, y));
        self.held = thumb.map(|thumb| match y - thumb.y {
            inside if (0..thumb.h).contains(&inside) => inside,
            _ => thumb.h / 2,
        });
        self.drag(view, y)
    }

    /// Returns the new `first` if the bar is held.
    pub fn drag(&self, view: &View, y: i32) -> Option<i32> {
        let (held, thumb) = (self.held?, view.thumb()?);
        let way = view.area.h - thumb.h;
        let moved = (y - held - view.area.y).clamp(0, way);
        Some((moved * view.last() + way / 2) / way)
    }

    /// Returns the new `first` if the event was for the bar.
    #[cfg(target_os = "none")]
    pub fn react(&mut self, event: &crate::client::Event, view: &View) -> Option<i32> {
        use crate::client::Event;
        match *event {
            Event::Click { x, y, .. } => self.press(view, x, y),
            Event::Drag { y, .. } => self.drag(view, y),
            Event::Release { .. } => {
                self.release();
                None
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drags_to_both_ends() {
        let mut view = View {
            area: Rect::new(100, 10, WIDTH, 200),
            total: 50,
            visible: 10,
            first: 0,
        };
        let mut bar = ScrollBar::default();
        assert_eq!(bar.drag(&view, 100), None);
        assert_eq!(bar.press(&view, 50, 15), None);
        // Taking the thumb does not move it.
        assert_eq!(bar.press(&view, 105, 15), Some(0));
        assert_eq!(bar.drag(&view, 1000), Some(40));
        assert_eq!(bar.drag(&view, -1000), Some(0));
        view.total = 10;
        assert_eq!(bar.press(&view, 105, 15), None);
    }
}
