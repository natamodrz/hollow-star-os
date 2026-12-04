//! Shows what keyboard, mouse and touchpad send.

use core::fmt::Write;

use libdelta_ui::client::Event;
use libdelta_ui::i18n::tr;
use libdelta_ui::{ACCENT, ACCENT_AMBER, Canvas, MUTED, Rect, TEXT, Text, font};

use crate::{Labels, Page};

#[derive(Default)]
pub struct Input {
    key: Text<40>,
    pointer: Text<60>,
    wheel: i32,
    /// Last places of the pointer, and which one is replaced next.
    trail: [(i32, i32); 32],
    next: usize,
}

impl Page for Input {
    fn buttons(&self) -> Labels {
        [""; 4]
    }

    fn press(&mut self, _button: usize) {}

    fn wait_ms(&self) -> u32 {
        1000
    }

    fn draw(&mut self, canvas: &mut Canvas, area: Rect) {
        for (x, y) in self.trail.iter().filter(|place| **place != (0, 0)) {
            canvas.rounded(Rect::new(x - 3, y - 3, 7, 7), 3, ACCENT, 160);
        }
        let mut wheel = Text::<20>::default();
        let _ = write!(wheel, "{}", self.wheel);
        let rows = [
            (tr("Key", "Klawisz"), &*self.key),
            (tr("Pointer", "Wskaźnik"), &*self.pointer),
            (tr("Wheel", "Kółko"), &*wheel),
        ];
        for (y, (label, value)) in (area.y - 30..).step_by(26).zip(rows) {
            canvas.text(&font::TEXT, area.x, y, label, MUTED);
            canvas.text(&font::BOLD, area.x + 90, y, value, TEXT);
        }
        let hint = tr(
            "Press keys, move the pointer, click and scroll here.",
            "Naciskaj klawisze, ruszaj wskaźnikiem, klikaj i przewijaj tutaj.",
        );
        let y = area.y + area.h - 20;
        canvas.text(&font::TEXT, area.x, y, hint, ACCENT_AMBER);
    }

    fn event(&mut self, event: &Event) {
        let mut text = Text::default();
        let (x, y) = match event {
            Event::Key(code, character) => {
                self.key = Text::default();
                let _ = write!(self.key, "{code:?} {character:?}");
                return;
            }
            Event::Scroll(steps) => {
                self.wheel += i32::from(*steps);
                return;
            }
            Event::Hover { x, y } => {
                let _ = write!(text, "{x}, {y}");
                (*x, *y)
            }
            Event::Click { x, y, buttons } => {
                let _ = write!(text, "{x}, {y}: {} {buttons}", tr("pressed", "wciśnięty"));
                (*x, *y)
            }
            Event::Drag { x, y, buttons } => {
                let _ = write!(text, "{x}, {y}: {} {buttons}", tr("held", "trzymany"));
                (*x, *y)
            }
            Event::Release { x, y, buttons } => {
                let _ = write!(text, "{x}, {y}: {} {buttons}", tr("released", "puszczony"));
                (*x, *y)
            }
            _ => return,
        };
        self.pointer = text;
        self.trail[self.next] = (x, y);
        self.next = (self.next + 1) % self.trail.len();
    }
}
