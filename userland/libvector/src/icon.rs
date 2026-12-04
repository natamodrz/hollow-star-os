//! Draws icons from the text that describes them (`libdelta-ui/src/icons.txt`).

use crate::{Mask, ONE, Pen, Picture, Point, Transform};

/// Side length of all icons.
pub const GRID: i32 = 48;
const MAX_POINTS: usize = 64;

/// Names of all icons.
pub fn names(text: &str) -> impl Iterator<Item = &str> {
    let headers = text.lines().filter_map(|line| line.strip_prefix("icon "));
    headers.filter_map(|header| header.split(' ').next())
}

/// Draws an icon. `cells` must have as many places as the picture, all of them 0.
pub fn draw(
    text: &str,
    name: &str,
    picture: &mut Picture,
    cells: &mut [u32],
    transform: Transform,
) {
    let mut lines = text.lines().skip_while(|line| {
        let header = line.strip_prefix("icon ");
        header.is_none_or(|header| header.split(' ').next() != Some(name))
    });
    lines.next();
    let mut mask = Mask::new(cells, picture.width);
    for line in lines.take_while(|line| line.starts_with(' ')) {
        let _ = layer(line, picture, &mut mask, transform);
    }
}

/// Reads a number like `8.44`.
fn number(text: &str) -> Option<i32> {
    let (whole, part) = text.split_once('.').unwrap_or((text, ""));
    let mut value = whole.parse::<i32>().ok()?.checked_mul(ONE)?;
    let mut unit = 10;
    let mut rest = 0;
    for digit in part.bytes().take(4) {
        rest = rest * 10 + i32::from(digit.checked_sub(b'0')?);
        unit *= 10;
    }
    let rest = (rest * ONE * 10 + unit / 2) / unit;
    value += if whole.starts_with('-') { -rest } else { rest };
    Some(value)
}

fn layer(line: &str, picture: &mut Picture, mask: &mut Mask, transform: Transform) -> Option<()> {
    let mut words = line.split_ascii_whitespace();
    let kind = words.next()?;
    let mut color = || u32::from_str_radix(words.next()?, 16).ok();
    let colors = [color()?, color()?];
    let mut numbers = [0; 2 * MAX_POINTS + 1];
    let (mut count, mut opacity) = (0, 100);
    for word in words {
        match word.strip_suffix('%') {
            Some(percent) => opacity = percent.parse::<u32>().ok()?.min(100),
            None => {
                *numbers.get_mut(count)? = number(word)?;
                count += 1;
            }
        }
    }
    // Numbers before the points.
    let first = match kind {
        "line" => 1,
        "fade" => 2,
        _ => 0,
    };
    let mut points = [Point::default(); MAX_POINTS];
    let pairs = numbers.get(first..count)?.as_chunks().0;
    for (point, [x, y]) in points.iter_mut().zip(pairs) {
        *point = Point::new(*x, *y);
    }
    let points = &points[..pairs.len().min(MAX_POINTS)];

    let mut pen = Pen { mask, transform };
    let vertical = |from: i32, to: i32| [Point::new(0, from), Point::new(0, to)];
    let ends = match kind {
        "rect" => {
            let [corner, size] = [*points.first()?, *points.get(1)?];
            pen.rectangle(corner, size, numbers[4]);
            vertical(corner.y, corner.y + size.y)
        }
        "circle" => {
            let (center, radius) = (*points.first()?, numbers[2]);
            pen.circle(center, radius);
            vertical(center.y - radius, center.y + radius)
        }
        "line" => {
            pen.line(points, numbers[0]);
            vertical(0, GRID * ONE)
        }
        "poly" => {
            pen.polygon(points);
            let y = || points.iter().map(|point| point.y);
            vertical(y().min()?, y().max()?)
        }
        "fade" => {
            pen.polygon(points);
            [numbers[0] / 2, numbers[1] / 2].map(|half| Point::new(half, half))
        }
        _ => return None,
    };
    let ends = ends.map(|end| transform.point(end));
    let fade = Fade::new(ends, colors);
    let opacity = opacity * 256 / 100;
    mask.finish(|x, y, coverage| {
        if let Some(pixel) = picture.pixels.get_mut(y * picture.width + x) {
            let coverage = u32::from(coverage) * opacity / 255;
            *pixel = mix(*pixel, fade.at(x, y), coverage);
        }
    });
    Some(())
}

/// Colors that change along a line.
struct Fade {
    colors: [u32; 2],
    start: i64,
    /// Change for each pixel to the right and down, with 2^24 as the whole way.
    steps: [i64; 2],
}

impl Fade {
    fn new([from, to]: [Point; 2], colors: [u32; 2]) -> Self {
        let way = to - from;
        let product = |a: i32, b: i32| i64::from(a) * i64::from(b);
        let square = (product(way.x, way.x) + product(way.y, way.y)).max(1);
        let steps = [way.x, way.y].map(|v| (i64::from(v) << 24) * i64::from(ONE) / square);
        let middle = ONE / 2;
        let start = steps[0] * i64::from(middle - from.x) + steps[1] * i64::from(middle - from.y);
        Self {
            colors,
            start: start / i64::from(ONE),
            steps,
        }
    }

    fn at(&self, x: usize, y: usize) -> u32 {
        if self.colors[0] == self.colors[1] {
            return self.colors[0];
        }
        let part = self.start + self.steps[0] * x as i64 + self.steps[1] * y as i64;
        mix(
            self.colors[0],
            self.colors[1],
            (part >> 16).clamp(0, 256) as u32,
        )
    }
}

/// `part` is how much of the second color there is, of 256.
fn mix(from: u32, to: u32, part: u32) -> u32 {
    let rest = 256 - part;
    let red_blue = ((from & 0xFF_00FF) * rest + (to & 0xFF_00FF) * part + 0x80_0080) >> 8;
    let green = ((from & 0xFF00) * rest + (to & 0xFF00) * part + 0x8000) >> 8;
    (red_blue & 0xFF_00FF) | (green & 0xFF00)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ICONS: &str = include_str!("../../libdelta-ui/src/icons.txt");

    #[test]
    fn reads_numbers() {
        assert_eq!(number("8.5"), Some(8 * ONE + 128));
        assert_eq!(number("12.25"), Some(12 * ONE + 64));
        assert_eq!(number("-0.5"), Some(-128));
        assert_eq!(number("x"), None);
    }

    #[test]
    fn all_layers_can_be_drawn() {
        let (mut pixels, mut cells) = (vec![0; 96 * 96], vec![0; 96 * 96]);
        let mut picture = Picture {
            pixels: &mut pixels,
            width: 96,
        };
        let transform = Transform::scaled(2 << 16, Point::default());
        assert!(names(ICONS).count() > 20);
        let mut mask = Mask::new(&mut cells, 96);
        for line in ICONS.lines().filter(|line| line.starts_with(' ')) {
            assert!(
                layer(line, &mut picture, &mut mask, transform).is_some(),
                "{line}"
            );
        }
    }

    /// `ICON=notes SIZE=256 OUT=notes.ppm cargo test -p libvector -- --ignored`
    #[test]
    #[ignore = "writes a picture"]
    fn writes_a_picture() {
        let get = |name| std::env::var(name).expect(name);
        let size: usize = get("SIZE").parse().expect("a number");
        let (mut pixels, mut cells) = (vec![0x13_1926; size * size], vec![0; size * size]);
        let mut picture = Picture {
            pixels: &mut pixels,
            width: size,
        };
        let transform = Transform::scaled(((size as i32) << 16) / GRID, Point::default());
        draw(ICONS, &get("ICON"), &mut picture, &mut cells, transform);
        let mut out = format!("P6 {size} {size} 255\n").into_bytes();
        out.extend(
            pixels
                .iter()
                .flat_map(|p| p.to_be_bytes().into_iter().skip(1)),
        );
        std::fs::write(get("OUT"), out).expect("a file");
    }
}
