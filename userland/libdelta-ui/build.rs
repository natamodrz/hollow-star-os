//! Draws the fonts from `src/glyphs.txt` and the icons from `src/icons.txt`.

#[path = "build_icons.rs"]
mod icons;

use std::collections::HashMap;
use std::fmt::Write;
use std::path::Path;
use std::{env, fs};

const SMALL_LETTERS: f32 = 44.0;
const CAPITALS: f32 = 64.0;
/// Share of a quarter ellipse's radius between an end and its control point.
const ARC: f32 = 0.5523;

#[derive(Clone, Copy)]
struct Size {
    name: &'static str,
    capitals: f32,
    small_letters: f32,
    /// Thickness of the pen.
    pen: f32,
    /// Width of all characters in a monospace font.
    cell: Option<f32>,
}

const SIZES: [Size; 7] = [
    Size {
        name: "TEXT",
        capitals: 10.0,
        small_letters: 7.0,
        pen: 1.35,
        cell: None,
    },
    Size {
        name: "BOLD",
        capitals: 10.0,
        small_letters: 7.0,
        pen: 1.8,
        cell: None,
    },
    Size {
        name: "TITLE",
        capitals: 17.0,
        small_letters: 12.0,
        pen: 2.1,
        cell: None,
    },
    Size {
        name: "HEADING",
        capitals: 24.0,
        small_letters: 17.0,
        pen: 2.6,
        cell: None,
    },
    Size {
        name: "EMBLEM",
        capitals: 120.0,
        small_letters: 82.0,
        pen: 5.0,
        cell: None,
    },
    Size {
        name: "CLOCK",
        capitals: 54.0,
        small_letters: 37.0,
        pen: 5.0,
        cell: None,
    },
    Size {
        name: "MONO",
        capitals: 10.0,
        small_letters: 7.0,
        pen: 1.3,
        cell: Some(8.0),
    },
];

type Point = (f32, f32);

struct Outline {
    advance: f32,
    strokes: Vec<Vec<Point>>,
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/glyphs.txt");
    let source = fs::read_to_string("src/glyphs.txt").expect("glyphs.txt");
    let mut outlines = HashMap::new();
    for line in source.lines() {
        let (name, rest) = line.split_once(' ').unwrap_or((line, ""));
        if rest.is_empty() || (name == "#" && !rest.starts_with(char::is_numeric)) {
            continue;
        }
        let character = match name {
            "space" => ' ',
            _ if name.starts_with("mono:") => {
                name.chars().nth(5).and_then(mono_shape).expect("ASCII")
            }
            _ => name.chars().next().expect("a character"),
        };
        let outline = parse(rest, &outlines);
        outlines.insert(character, outline);
    }
    let mut characters: Vec<char> = outlines.keys().copied().collect();
    characters.sort_unstable();

    let mut code = String::new();
    for size in SIZES {
        let mut glyphs = String::new();
        let mut pixels = Vec::new();
        for &character in &characters {
            let needed = match size.name {
                "EMBLEM" => character == '★',
                "CLOCK" => matches!(character, '0'..=':'),
                // Names of accounts and of the system.
                "HEADING" => character.is_ascii_alphanumeric() || " -_.".contains(character),
                _ => !is_mono_shape(character),
            };
            if !needed {
                continue;
            }
            let mut outline = &outlines[&character];
            let mut advance = (outline.advance * size.capitals / CAPITALS).round();
            if let Some(cell) = size.cell {
                advance = cell;
                let own = mono_shape(character).and_then(|shape| outlines.get(&shape));
                outline = own.unwrap_or(outline);
            }
            let (left, top, width, data) = draw(outline, size);
            let offset = pixels.len();
            let height = data.len() / width.max(1);
            writeln!(
                glyphs,
                "Glyph {{ character: {character:?}, advance: {advance}, left: {left}, top: {top}, \
                 width: {width}, height: {height}, offset: {offset} }},"
            )
            .expect("writing to a string");
            pixels.extend(data);
        }
        writeln!(
            code,
            "pub static {}: Font = Font {{ capitals: {}, glyphs: &[{glyphs}], pixels: &{pixels:?} }};",
            size.name, size.capitals
        )
        .expect("writing to a string");
    }
    let target = Path::new(&env::var("OUT_DIR").expect("set by Cargo")).join("font.rs");
    fs::write(target, code).expect("OUT_DIR is writable");
    icons::build();
}

/// Place of a shape that only the monospace font uses, such as a wider `i`.
fn mono_shape(character: char) -> Option<char> {
    let code = u32::from(character);
    (code < 128)
        .then(|| char::from_u32(0xE000 + code))
        .flatten()
}

fn is_mono_shape(character: char) -> bool {
    ('\u{E000}'..='\u{E07F}').contains(&character)
}

fn parse(text: &str, known: &HashMap<char, Outline>) -> Outline {
    let mut words = text.split_whitespace();
    let advance = words.next().and_then(|w| w.parse().ok()).expect("advance");
    let mut strokes: Vec<Vec<Point>> = Vec::new();
    while let Some(command) = words.next() {
        if command == "=" {
            let base = words
                .next()
                .and_then(|w| w.chars().next())
                .expect("character");
            strokes.extend(known[&base].strokes.iter().cloned());
            continue;
        }
        let mut point = || {
            let mut number = || words.next().and_then(|w| w.parse().ok()).expect("number");
            (number(), number())
        };
        let end = point();
        if command == "M" || command == "D" {
            strokes.push(vec![end]);
            continue;
        }
        let stroke = strokes.last_mut().expect("a stroke starts with M");
        let start = *stroke.last().expect("strokes are not empty");
        let (dx, dy) = (end.0 - start.0, end.1 - start.1);
        let between = |x: f32, y: f32| (start.0 + dx * x, start.1 + dy * y);
        let (first, second, end) = match command {
            "L" => (start, end, end),
            "h" => (between(ARC, 0.0), between(1.0, 1.0 - ARC), end),
            "v" => (between(0.0, ARC), between(1.0 - ARC, 1.0), end),
            "Q" => {
                // `end` is the control point here.
                let to = point();
                let toward = |from: Point| {
                    let part = |a: f32, b: f32| a + (b - a) * 2.0 / 3.0;
                    (part(from.0, end.0), part(from.1, end.1))
                };
                (toward(start), toward(to), to)
            }
            _ => panic!("unknown command {command}"),
        };
        if command == "L" {
            stroke.push(end);
            continue;
        }
        for step in 1..=16 {
            let t = step as f32 / 16.0;
            let u = 1.0 - t;
            let at = |a: f32, b: f32, c: f32, d: f32| {
                u * u * u * a + 3.0 * u * u * t * b + 3.0 * u * t * t * c + t * t * t * d
            };
            stroke.push((
                at(start.0, first.0, second.0, end.0),
                at(start.1, first.1, second.1, end.1),
            ));
        }
    }
    Outline { advance, strokes }
}

/// Maps a coordinate so that each `(from, to)` is met, and stretches the space between them.
fn fit(value: f32, anchors: &[(f32, f32)], scale: f32) -> f32 {
    let (first, last) = (anchors[0], anchors[anchors.len() - 1]);
    if value <= first.0 {
        return first.1 + (value - first.0) * scale;
    }
    for pair in anchors.windows(2) {
        if value <= pair[1].0 {
            let part = (value - pair[0].0) / (pair[1].0 - pair[0].0);
            return pair[0].1 + (pair[1].1 - pair[0].1) * part;
        }
    }
    last.1 + (value - last.0) * scale
}

/// Returns the left and top edge relative to the pen position on the baseline, the width, and the
/// coverage of each pixel.
fn draw(outline: &Outline, size: Size) -> (i32, i32, usize, Vec<u8>) {
    let scale = size.capitals / CAPITALS;
    let radius = size.pen / 2.0;
    // In a monospace font, wide characters become narrower and all are centered.
    let (across, shift) = match size.cell {
        Some(cell) => {
            let x = || outline.strokes.iter().flatten().map(|p| p.0);
            let (low, high) = (x().fold(f32::MAX, f32::min), x().fold(f32::MIN, f32::max));
            let across = scale.min((cell - size.pen - 0.6) / (high - low).max(1.0));
            (across, (cell - (low + high) * across) / 2.0)
        }
        None => (scale, 0.0),
    };
    let vertical = [
        (0.0, radius),
        (SMALL_LETTERS, size.small_letters - radius),
        (CAPITALS, size.capitals - radius),
    ];
    // Upright lines start exactly at a pixel, which keeps small text sharp.
    let mut horizontal = Vec::new();
    for pair in outline.strokes.iter().flat_map(|s| s.windows(2)) {
        if pair[0].0 == pair[1].0 && (pair[0].1 - pair[1].1).abs() > 10.0 {
            horizontal.push(pair[0].0);
        }
    }
    horizontal.sort_by(f32::total_cmp);
    horizontal.dedup();
    let mut horizontal: Vec<Point> = horizontal
        .into_iter()
        .map(|x| (x, (x * across + shift - radius).round() + radius))
        .collect();
    if horizontal.is_empty() {
        horizontal.push((0.0, shift));
    }

    let strokes: Vec<Vec<Point>> = outline
        .strokes
        .iter()
        .map(|stroke| {
            let place = |&(x, y): &Point| (fit(x, &horizontal, across), fit(y, &vertical, scale));
            stroke.iter().map(place).collect()
        })
        .collect();
    let points = || strokes.iter().flatten();
    if points().next().is_none() {
        return (0, 0, 0, Vec::new());
    }
    let edge = |values: &mut dyn Iterator<Item = f32>| {
        let (low, high) = values.fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)));
        (
            (low - radius - 0.5).floor() as i32,
            (high + radius + 0.5).ceil() as i32,
        )
    };
    let (left, right) = edge(&mut points().map(|p| p.0));
    let (bottom, top) = edge(&mut points().map(|p| p.1));

    let mut pixels = Vec::new();
    for y in (bottom..top).rev() {
        for x in left..right {
            let center = (x as f32 + 0.5, y as f32 + 0.5);
            let distance = strokes
                .iter()
                .map(|stroke| {
                    // Dots are a little larger than lines.
                    if stroke.len() == 1 {
                        return length(center, stroke[0]) - size.pen * 0.12;
                    }
                    let lines = stroke.windows(2).map(|s| distance(center, s[0], s[1]));
                    lines.fold(f32::MAX, f32::min)
                })
                .fold(f32::MAX, f32::min);
            let coverage = (radius + 0.5 - distance).clamp(0.0, size.pen.min(1.0));
            pixels.push((coverage * 255.0) as u8);
        }
    }
    (left, top, (right - left) as usize, pixels)
}

fn length(a: Point, b: Point) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// Distance between a point and the line from `a` to `b`.
fn distance(point: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let squared = dx * dx + dy * dy;
    if squared == 0.0 {
        return length(point, a);
    }
    let along = ((point.0 - a.0) * dx + (point.1 - a.1) * dy) / squared;
    let along = along.clamp(0.0, 1.0);
    length(point, (a.0 + dx * along, a.1 + dy * along))
}
