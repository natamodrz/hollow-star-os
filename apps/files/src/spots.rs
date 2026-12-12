//! Places of the desktop icons that the user has moved, and whether they stay on a grid.

use core::fmt::Write;

use libdelta::fs;
use libdelta_ui::Text;

const FILE: &str = "/user/config/desktop-icons";
const MOST: usize = 150;

pub struct Spots {
    names: [Text<60>; MOST],
    places: [(i32, i32); MOST],
    count: usize,
    /// Moved icons snap to the cells of the grid.
    pub grid: bool,
}

impl Spots {
    /// Lines `grid=1` and `<x> <y> <name>`.
    pub fn load() -> Self {
        let mut spots = Self {
            names: [Text::default(); MOST],
            places: [(0, 0); MOST],
            count: 0,
            grid: true,
        };
        let file = fs::read(FILE);
        let text = file
            .as_deref()
            .map_or("", |f| core::str::from_utf8(f).unwrap_or(""));
        for line in text.lines() {
            if let Some(value) = line.strip_prefix("grid=") {
                spots.grid = value != "0";
                continue;
            }
            let mut parts = line.splitn(3, ' ');
            let mut number = || parts.next().and_then(|n| n.parse().ok());
            if let (Some(x), Some(y)) = (number(), number())
                && let Some(name) = parts.next()
            {
                spots.set(name, (x, y));
            }
        }
        spots
    }

    pub fn save(&self) {
        let mut text: Text<{ MOST * 80 }> = Text::default();
        let _ = writeln!(text, "grid={}", u8::from(self.grid));
        for (name, (x, y)) in self.names.iter().zip(self.places).take(self.count) {
            let _ = writeln!(text, "{x} {y} {}", &**name);
        }
        let _ = fs::make_dir("/user/config");
        let _ = fs::write(FILE, text.as_bytes());
    }

    pub fn get(&self, name: &str) -> Option<(i32, i32)> {
        let found = self.names[..self.count].iter().position(|n| &**n == name);
        found.map(|i| self.places[i])
    }

    /// The oldest place is forgotten when there is no room.
    pub fn set(&mut self, name: &str, place: (i32, i32)) {
        let i = match self.names[..self.count].iter().position(|n| &**n == name) {
            Some(i) => i,
            None if self.count < MOST => {
                self.count += 1;
                self.count - 1
            }
            None => {
                self.names.rotate_left(1);
                self.places.rotate_left(1);
                MOST - 1
            }
        };
        (self.names[i], self.places[i]) = (Text::from(name), place);
    }

    /// All icons go back into their columns.
    pub fn clear(&mut self) {
        self.count = 0;
    }

    /// Keeps the place of a file that gets another name.
    pub fn rename(&mut self, old: &str, new: &str) {
        if let Some(place) = self.get(old) {
            self.retain(|name| name != old);
            self.set(new, place);
        }
    }

    /// Forgets the places of the names that `keep` refuses.
    pub fn retain(&mut self, keep: impl Fn(&str) -> bool) {
        let mut count = 0;
        for i in 0..self.count {
            if keep(&self.names[i]) {
                (self.names[count], self.places[count]) = (self.names[i], self.places[i]);
                count += 1;
            }
        }
        self.count = count;
    }
}
