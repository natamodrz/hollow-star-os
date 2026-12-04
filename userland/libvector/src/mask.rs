//! Finds out how much of each pixel is inside an outline.

use crate::{ONE, Point};

/// Each cell holds how much the covered area changes from the pixel before. A full pixel is
/// `ONE * ONE`.
pub struct Mask<'a> {
    cells: &'a mut [u32],
    width: usize,
    height: usize,
    /// Rows with an outline.
    top: usize,
    bottom: usize,
}

impl<'a> Mask<'a> {
    /// `cells` must be 0 and is 0 again after [`Self::finish`].
    pub fn new(cells: &'a mut [u32], width: usize) -> Self {
        let height = cells.len() / width.max(1);
        Self {
            cells,
            width,
            height,
            top: height,
            bottom: 0,
        }
    }

    /// Adds a part of an outline. All lines together must be closed.
    pub fn line(&mut self, from: Point, to: Point) {
        let (a, b, down) = if from.y < to.y {
            (from, to, 1)
        } else {
            (to, from, -1)
        };
        let end = b.y.min(self.height as i32 * ONE);
        let mut y = a.y.max(0);
        if y >= end {
            return;
        }
        let slope = (i64::from(b.x) - i64::from(a.x)) * 65_536 / i64::from(b.y - a.y);
        let at = |y: i32| a.x + ((slope * i64::from(y - a.y)) >> 16) as i32;
        self.top = self.top.min((y / ONE) as usize);
        self.bottom = self.bottom.max(((end - 1) / ONE) as usize + 1);
        let mut x = at(y);
        while y < end {
            let row = y / ONE;
            let next = end.min((row + 1) * ONE);
            let next_x = at(next);
            self.part(
                row as usize,
                x.min(next_x),
                x.max(next_x),
                (next - y) * down,
            );
            (x, y) = (next_x, next);
        }
    }

    /// Adds a line inside a row. It goes from `left` to `right` and is `height` high.
    fn part(&mut self, row: usize, left: i32, right: i32, height: i32) {
        let start = row * self.width;
        let cells = &mut self.cells[start..start + self.width];
        let mut add = |x: i32, part: i32, height: i32| {
            if let Some(cell) = cells.get_mut(x as usize) {
                *cell = cell.wrapping_add_signed(height * (ONE - part));
            }
            if let Some(cell) = cells.get_mut(x as usize + 1) {
                *cell = cell.wrapping_add_signed(height * part);
            }
        };
        let edge = self.width as i32 * ONE;
        if left >= edge {
            return;
        }
        if right <= 0 {
            return add(0, 0, height);
        }
        if left / ONE == right / ONE && left >= 0 {
            return add(left / ONE, (left % ONE + right % ONE) / 2, height);
        }
        let way = i64::from(right) - i64::from(left);
        let height_at = |x: i32| {
            let along = i64::from(x) - i64::from(left);
            match i32::try_from(along * i64::from(height)) {
                Ok(product) if way <= i64::from(i32::MAX) => product / way as i32,
                _ => (along * i64::from(height) / way) as i32,
            }
        };
        let mut x = left;
        let mut done = 0;
        if x < 0 {
            // All that is left of the picture counts for its first pixel.
            (x, done) = (0, height_at(0));
            add(0, 0, done);
        }
        while x < right.min(edge) {
            let next = right.min((x / ONE + 1) * ONE);
            let total = height_at(next);
            add(x / ONE, (x % ONE + next - x / ONE * ONE) / 2, total - done);
            (x, done) = (next, total);
        }
    }

    /// Calls `paint` with x, y and the coverage of every pixel inside.
    pub fn finish(&mut self, mut paint: impl FnMut(usize, usize, u8)) {
        for y in self.top..self.bottom {
            let mut sum = 0_i32;
            let row = &mut self.cells[y * self.width..(y + 1) * self.width];
            for (x, cell) in row.iter_mut().enumerate() {
                if *cell != 0 {
                    sum = sum.wrapping_add(cell.cast_signed());
                    *cell = 0;
                }
                let coverage = (sum.unsigned_abs() >> 8).min(255);
                if coverage > 0 {
                    paint(x, y, coverage as u8);
                }
            }
        }
        (self.top, self.bottom) = (self.height, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(points: &[(i32, i32)], width: usize, height: usize) -> Vec<u8> {
        let mut cells = vec![0; width * height];
        let mut mask = Mask::new(&mut cells, width);
        for (i, from) in points.iter().enumerate() {
            let to = points[(i + 1) % points.len()];
            mask.line(Point::new(from.0, from.1), Point::new(to.0, to.1));
        }
        let mut out = vec![0; width * height];
        mask.finish(|x, y, coverage| out[y * width + x] = coverage);
        assert!(cells.iter().all(|cell| *cell == 0));
        out
    }

    #[test]
    fn fills_parts_of_pixels() {
        // From 0.5 to 2.0 and from 1.0 to 2.25.
        let out = fill(&[(128, 256), (512, 256), (512, 576), (128, 576)], 4, 3);
        assert_eq!(out, [0, 0, 0, 0, 128, 255, 0, 0, 32, 64, 0, 0]);
    }

    #[test]
    fn cuts_off_what_is_outside() {
        let far = 1 << 24;
        let all = fill(&[(-far, -far), (far, -far), (far, far), (-far, far)], 5, 5);
        assert_eq!(all, [255; 25]);
        // A slanted edge that crosses the left side.
        let out = fill(&[(-512, 0), (512, 0), (512, 256), (-512, 256)], 3, 1);
        assert_eq!(out, [255, 255, 0]);
        let half = fill(&[(-512, 256), (512, 0), (512, 256)], 2, 1);
        assert!(
            half[0].abs_diff(159) < 3 && half[1].abs_diff(223) < 3,
            "{half:?}"
        );
    }
}
