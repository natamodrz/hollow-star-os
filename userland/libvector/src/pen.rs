//! Outlines of shapes.

use crate::{Mask, ONE, Point};

/// Places a drawing in a picture: size, rotation and position.
#[derive(Clone, Copy)]
pub struct Transform {
    /// Where the directions of x and y go, with 65536 as 1.
    x: [i32; 2],
    y: [i32; 2],
    place: Point,
}

impl Transform {
    /// `scale` and `sine` and `cosine` of the angle have 65536 as 1. `center` of the drawing gets to
    /// `place`.
    pub fn new(scale: i32, (sine, cosine): (i32, i32), center: Point, place: Point) -> Self {
        let part = |v: i32| ((i64::from(v) * i64::from(scale)) >> 16) as i32;
        let (sine, cosine) = (part(sine), part(cosine));
        let mut new = Self {
            x: [cosine, sine],
            y: [-sine, cosine],
            place: Point::default(),
        };
        new.place = place - new.direction(center);
        new
    }

    pub fn scaled(scale: i32, place: Point) -> Self {
        Self::new(scale, (0, 65_536), Point::default(), place)
    }

    fn direction(&self, Point { x, y }: Point) -> Point {
        let along = |i: usize| {
            let sum = i64::from(x) * i64::from(self.x[i]) + i64::from(y) * i64::from(self.y[i]);
            ((sum + 32_768) >> 16) as i32
        };
        Point::new(along(0), along(1))
    }

    pub fn point(&self, point: Point) -> Point {
        self.direction(point) + self.place
    }
}

/// Adds shapes to a [`Mask`].
pub struct Pen<'a, 'b> {
    pub mask: &'a mut Mask<'b>,
    pub transform: Transform,
}

impl Pen<'_, '_> {
    /// Straight lines between points, which are closed.
    pub fn polygon(&mut self, points: &[Point]) {
        let Some(last) = points.last() else { return };
        let mut from = self.transform.point(*last);
        for point in points {
            let to = self.transform.point(*point);
            self.mask.line(from, to);
            from = to;
        }
    }

    /// `radius` is that of the corners.
    pub fn rectangle(&mut self, corner: Point, size: Point, radius: i32) {
        let radius = radius.clamp(0, size.x.min(size.y) / 2);
        let across = self.transform.direction(Point::new(radius, 0));
        let down = self.transform.direction(Point::new(0, radius));
        let (right, bottom) = (size.x - radius, size.y - radius);
        // Center of each corner and the direction in which its arc starts.
        let corners = [
            (Point::new(radius, radius), -across),
            (Point::new(right, radius), -down),
            (Point::new(right, bottom), across),
            (Point::new(radius, bottom), down),
        ];
        let corners = corners.map(|(place, start)| (self.transform.point(corner + place), start));
        for i in 0..4 {
            let ((place, start), (next, end)) = (corners[i], corners[(i + 1) % 4]);
            self.arc(place, start, end);
            self.mask.line(place + end, next + end);
        }
    }

    pub fn circle(&mut self, center: Point, radius: i32) {
        let corner = center - Point::new(radius, radius);
        self.rectangle(corner, Point::new(2 * radius, 2 * radius), radius);
    }

    /// Line with round ends and corners. One point makes a dot.
    pub fn line(&mut self, points: &[Point], width: i32) {
        let radius = self.transform.direction(Point::new(width, 0)).length() / 2;
        let (Some(first), Some(last)) = (points.first(), points.last()) else {
            return;
        };
        if points.iter().all(|point| point == first) {
            return self.circle(*first, width / 2);
        }
        let start = self.side(points.iter(), radius);
        let end = self.side(points.iter().rev(), radius);
        self.end(self.transform.point(*last), start.1, end.0, radius);
        self.end(self.transform.point(*first), end.1, start.0, radius);
    }

    /// Draws the left side of a line. Returns from where it is seen first and last.
    fn side<'p>(&mut self, points: impl Iterator<Item = &'p Point>, radius: i32) -> (Point, Point) {
        let transform = self.transform;
        let mut points = points.map(|point| transform.point(*point));
        let mut from = points.next().unwrap_or_default();
        // Direction, and the way to the left side.
        let mut before: Option<(Point, Point)> = None;
        let mut first = Point::default();
        for to in points {
            let way = to - from;
            if way == Point::default() {
                continue;
            }
            let left = Point::new(way.y, -way.x).with_length(radius);
            match before {
                None => first = left,
                Some((old, old_left)) => {
                    let turn =
                        i64::from(old.x) * i64::from(way.y) - i64::from(old.y) * i64::from(way.x);
                    let back =
                        i64::from(old.x) * i64::from(way.x) + i64::from(old.y) * i64::from(way.y);
                    if turn < 0 || (turn == 0 && back > 0) {
                        // The left side is the inner one.
                        self.mask.line(from + old_left, from);
                        self.mask.line(from, from + left);
                    } else if back < 0 {
                        let middle =
                            (old.with_length(radius) - way.with_length(radius)).with_length(radius);
                        self.arc(from, old_left, middle);
                        self.arc(from, middle, left);
                    } else {
                        self.arc(from, old_left, left);
                    }
                }
            }
            self.mask.line(from + left, to + left);
            before = Some((way, left));
            from = to;
        }
        (first, before.map_or(first, |before| before.1))
    }

    /// Half a circle.
    fn end(&mut self, center: Point, from: Point, to: Point, radius: i32) {
        let middle = Point::new(-from.y, from.x).with_length(radius);
        self.arc(center, from, middle);
        self.arc(center, middle, to);
    }

    /// Part of a circle, at most a quarter or a little more.
    fn arc(&mut self, center: Point, from: Point, to: Point) {
        let radius = from.length();
        let steps = 1 + (radius / ONE + 1).ilog2().div_ceil(2);
        self.bend(center, from, to, radius, steps);
    }

    fn bend(&mut self, center: Point, from: Point, to: Point, radius: i32, steps: u32) {
        if steps == 0 || radius == 0 {
            return self.mask.line(center + from, center + to);
        }
        let middle = (from + to).with_length(radius);
        self.bend(center, from, middle, radius, steps - 1);
        self.bend(center, middle, to, radius, steps - 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Covered area in pixels.
    fn area(scale: i32, angle: (i32, i32), draw: impl Fn(&mut Pen)) -> f64 {
        let mut cells = vec![0; 200 * 200];
        let mut mask = Mask::new(&mut cells, 200);
        let center = Point::new(50 * ONE, 50 * ONE);
        let place = Point::new(100 * ONE, 100 * ONE);
        let transform = Transform::new(scale, angle, center, place);
        draw(&mut Pen {
            mask: &mut mask,
            transform,
        });
        let mut sum = 0;
        mask.finish(|_, _, coverage| sum += u32::from(coverage));
        f64::from(sum) / 255.0
    }

    fn near(value: f64, expected: f64) {
        assert!((value / expected - 1.0).abs() < 0.01, "{value} {expected}");
    }

    const fn at(x: i32, y: i32) -> Point {
        Point::new(x * ONE, y * ONE)
    }

    #[test]
    fn shapes_have_the_right_area() {
        let pi = core::f64::consts::PI;
        // 0, 30 and 135 degrees.
        for angle in [(0, 65_536), (32_768, 56_756), (46_341, -46_341)] {
            for (scale, size) in [(65_536, 1.0), (98_304, 2.25), (32_768, 0.25)] {
                let check = |expected: f64, draw: &dyn Fn(&mut Pen)| {
                    near(area(scale, angle, draw), expected * size);
                };
                check(400.0 * pi, &|pen| pen.circle(at(50, 50), 20 * ONE));
                check(1200.0 - (4.0 - pi) * 25.0, &|pen| {
                    pen.rectangle(at(30, 35), at(40, 30), 5 * ONE);
                });
                check(450.0, &|pen| {
                    pen.polygon(&[at(30, 30), at(60, 30), at(30, 60)])
                });
                check(300.0 + 25.0 * pi, &|pen| {
                    pen.line(&[at(35, 50), at(65, 50)], 10 * ONE);
                });
                // The corner is round outside, and the inner one is only counted once.
                for end in [at(65, 80), at(65, 20)] {
                    check(600.0 + 25.0 * pi + 25.0 * pi / 4.0 - 25.0, &|pen| {
                        pen.line(&[at(35, 50), at(65, 50), end], 10 * ONE);
                    });
                }
                // There and back again. Its soft edges are counted twice.
                let double = area(scale, angle, |pen| {
                    pen.line(&[at(35, 50), at(65, 50), at(35, 50)], 10 * ONE);
                });
                let single = (300.0 + 25.0 * pi) * size;
                assert!(
                    (single * 0.99..single * 1.25).contains(&double),
                    "{double} {single}"
                );
            }
        }
    }
}
