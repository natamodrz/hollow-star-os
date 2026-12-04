//! Smooth color icons, drawn by `build.rs` from `icons.txt`.

/// Red, green, blue and coverage.
pub type Pixel = [u8; 4];

pub struct Icon {
    /// Square pictures: side length and pixels, row by row.
    sizes: &'static [(i32, &'static [u8])],
}

impl Icon {
    /// Empty if the icon does not have this size.
    pub fn pixels(&self, size: i32) -> &'static [Pixel] {
        let found = self.sizes.iter().find(|s| s.0 == size);
        found.map_or(&[], |s| s.1.as_chunks().0)
    }

    /// Side length and pixels of the largest picture.
    pub fn largest(&self) -> (i32, &'static [Pixel]) {
        let largest = self.sizes.iter().max_by_key(|s| s.0);
        largest.map_or((0, &[]), |s| (s.0, s.1.as_chunks().0))
    }
}

/// Icon of 24 pixels by its name in `icons.txt`.
pub fn small(name: &str) -> Option<&'static Icon> {
    let found = SMALL.iter().find(|icon| icon.0 == name);
    found.map(|icon| &icon.1)
}

include!(concat!(env!("OUT_DIR"), "/icons.rs"));
