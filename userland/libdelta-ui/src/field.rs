//! A box in which one line of text is typed, like an address.

use delta_abi::KeyCode;

use crate::{ACCENT, BORDER, Canvas, MUTED, PANEL, PANEL_ALT, Rect, TEXT, Text, font};

/// Height of a field.
pub const HEIGHT: i32 = 32;

/// Its text has at most `N` bytes.
#[derive(Clone, Copy, Default)]
pub struct Field<const N: usize = 96> {
    pub text: Text<N>,
    /// Characters that may be typed; `None` = all that can be seen.
    pub only: Option<&'static str>,
    /// Shows a dot for each character, for passwords.
    pub secret: bool,
}

impl<const N: usize> Field<N> {
    pub fn new(text: &str, only: Option<&'static str>) -> Self {
        Self {
            text: Text::from(text),
            only,
            secret: false,
        }
    }

    /// Takes a key. Returns whether the text changed.
    pub fn key(&mut self, key: KeyCode, character: char) -> bool {
        match key {
            KeyCode::Backspace => {
                self.text.pop();
                true
            }
            KeyCode::Char
                if !character.is_control()
                    && self.only.is_none_or(|only| only.contains(character)) =>
            {
                self.text.push(character)
            }
            _ => false,
        }
    }

    /// Draws the box, with `hint` in grey while it is empty.
    pub fn draw(&self, canvas: &mut Canvas, place: Rect, active: bool, hint: &str) {
        canvas.rounded(place, 8, if active { PANEL_ALT } else { PANEL }, 255);
        canvas.outline(place, 8, if active { ACCENT } else { BORDER });
        let room = place.w - 24;
        let mut stars = Text::<96>::default();
        let text = if self.secret {
            for _ in self.text.chars().take(32) {
                stars.push('•');
            }
            &*stars
        } else {
            &*self.text
        };
        // The end of a long text stays in sight.
        let mut start = 0;
        while font::TEXT.width(&text[start..]) > room {
            start += text[start..].chars().next().map_or(1, char::len_utf8);
        }
        let y = place.y + (place.h - font::TEXT.capitals) / 2;
        let end = if self.text.is_empty() && !hint.is_empty() {
            canvas.text(&font::TEXT, place.x + 10, y, hint, MUTED);
            place.x + 8
        } else {
            canvas.text(&font::TEXT, place.x + 10, y, &text[start..], TEXT)
        };
        if active {
            canvas.fill(Rect::new(end + 2, place.y + 8, 2, place.h - 16), ACCENT);
        }
    }
}
