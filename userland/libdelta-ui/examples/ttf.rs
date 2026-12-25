//! Writes the monospace font as TrueType, for programs from Linux: `ttf <regular.ttf> <bold.ttf>`
//!
//! `src/glyphs.txt` has the lines of a pen. TrueType wants the edge of the ink, which is found by
//! walking around the places at half a pen's distance from the lines.

#[allow(dead_code)]
#[path = "../build_font.rs"]
mod font;

use std::collections::HashMap;
use std::fs;

use font::{Point, Size};

const FAMILY: &str = "Hollow Star Mono";
/// Units of the font for a pixel of the console font, which has rows of 17 pixels.
const UNITS: f32 = 100.0;
const EM: i32 = 1700;
const ABOVE: i32 = 1300;
const BELOW: i32 = 400;
const WIDTH: i32 = 800;
/// Steps for a pixel when the edge is looked for.
const STEPS: i32 = 12;

struct Glyph {
    code: u16,
    contours: Vec<Vec<(i32, i32)>>,
}

fn main() {
    let mut paths = std::env::args().skip(1);
    let mut path = || paths.next().expect("usage: ttf <regular.ttf> <bold.ttf>");
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/src/glyphs.txt");
    let outlines = font::read(&fs::read_to_string(source).expect("glyphs.txt"));
    for (style, pen) in [("Regular", 1.3), ("Bold", 1.9)] {
        let size = Size {
            name: "MONO",
            capitals: 10.0,
            small_letters: 7.0,
            pen,
            cell: Some(8.0),
        };
        let mut codes: Vec<char> = outlines.keys().copied().collect();
        codes.retain(|c| !font::is_mono_shape(*c));
        codes.sort_unstable();
        let glyph = |c: char| Glyph {
            code: u16::try_from(u32::from(c)).expect("a character of 16 bits"),
            contours: contours(&font::place(font::mono_outline(&outlines, c), size), pen),
        };
        // The first one stands for characters that are missing.
        let mut glyphs = vec![glyph('?')];
        glyphs.extend(codes.into_iter().map(glyph));
        fs::write(path(), file(&glyphs, style)).expect("the file");
    }
}

/// The edges of the ink, with the ink on the right side.
fn contours(strokes: &[Vec<Point>], pen: f32) -> Vec<Vec<(i32, i32)>> {
    if strokes.is_empty() {
        return Vec::new();
    }
    let (left, right) = (-2 * STEPS, 10 * STEPS);
    let (bottom, top) = (-6 * STEPS, 15 * STEPS);
    let step = |value: i32| value as f32 / STEPS as f32;
    let columns = (right - left + 1) as usize;
    let mut ink = Vec::new();
    for y in bottom..=top {
        ink.extend((left..=right).map(|x| {
            // Never exactly 0, so that each corner is inside or outside.
            let depth = pen / 2.0 - font::from_pen((step(x), step(y)), strokes, pen);
            if depth == 0.0 { 1e-6 } else { depth }
        }));
    }
    let at = |x: i32, y: i32| ink[(y - bottom) as usize * columns + (x - left) as usize];

    // Lines through the squares of the grid. A side of a square has a name: its lower left corner
    // and whether it is upright.
    type Side = (i32, i32, bool);
    let mut next: HashMap<Side, Side> = HashMap::new();
    for y in bottom..top {
        for x in left..right {
            let corners = [at(x, y), at(x + 1, y), at(x + 1, y + 1), at(x, y + 1)];
            let sides = [
                (x, y, false),
                (x + 1, y, true),
                (x, y + 1, false),
                (x, y, true),
            ];
            // Counterclockwise around the square: where the ink ends, and where it begins.
            let ends = |i: usize| corners[i] > 0.0 && corners[(i + 1) % 4] < 0.0;
            let begins = |i: usize| corners[i] < 0.0 && corners[(i + 1) % 4] > 0.0;
            for i in (0..4).filter(|i| begins(*i)) {
                let end = (1..4).map(|k| (i + k) % 4).find(|k| ends(*k));
                next.insert(sides[end.expect("ink has an end")], sides[i]);
            }
        }
    }
    let place = |(x, y, upright): Side| {
        let (to_x, to_y) = if upright { (x, y + 1) } else { (x + 1, y) };
        let (a, b) = (at(x, y), at(to_x, to_y));
        let part = a / (a - b);
        let between = |from: i32, to: i32| (step(from) + part * (step(to) - step(from))) * UNITS;
        (between(x, to_x), between(y, to_y))
    };
    let mut found = Vec::new();
    while let Some(start) = next.keys().min().copied() {
        let mut points = Vec::new();
        let mut side = start;
        while let Some(to) = next.remove(&side) {
            points.push(place(side));
            side = to;
        }
        let mut points: Vec<_> = simple(&points)
            .into_iter()
            .map(|(x, y)| (x.round() as i32, y.round() as i32))
            .collect();
        points.dedup();
        if points.len() > 2 {
            found.push(points);
        }
    }
    found
}

/// The same closed line with fewer points, at most a unit away.
fn simple(points: &[Point]) -> Vec<Point> {
    fn part(points: &[Point], out: &mut Vec<Point>) {
        let (first, last) = (points[0], points[points.len() - 1]);
        let away = |i: usize| font::distance(points[i], first, last);
        let inner = 1..points.len() - 1;
        match inner.max_by(|a, b| away(*a).total_cmp(&away(*b))) {
            Some(i) if away(i) > 0.8 => {
                part(&points[..=i], out);
                part(&points[i..], out);
            }
            _ => out.push(first),
        }
    }
    let half = points.len() / 2;
    let mut out = Vec::new();
    part(&points[..=half], &mut out);
    let mut rest = points[half..].to_vec();
    rest.push(points[0]);
    part(&rest, &mut out);
    out
}

/// Numbers in a file of TrueType have the high byte first.
#[derive(Default)]
struct Data(Vec<u8>);

impl Data {
    fn words(&mut self, values: &[i32]) -> &mut Self {
        for value in values {
            self.0.extend(&value.to_be_bytes()[2..]);
        }
        self
    }

    fn long(&mut self, value: u32) -> &mut Self {
        self.0.extend(value.to_be_bytes());
        self
    }
}

fn file(glyphs: &[Glyph], style: &str) -> Vec<u8> {
    let bold = i32::from(style == "Bold");
    let count = glyphs.len() as i32;
    let points = || glyphs.iter().flat_map(|g| g.contours.iter().flatten());
    let low = |v: &mut dyn Iterator<Item = i32>| v.min().unwrap_or(0);
    let high = |v: &mut dyn Iterator<Item = i32>| v.max().unwrap_or(0);
    let bounds = [
        low(&mut points().map(|p| p.0)),
        low(&mut points().map(|p| p.1)),
        high(&mut points().map(|p| p.0)),
        high(&mut points().map(|p| p.1)),
    ];

    let (mut glyf, mut loca, mut hmtx) = (Data::default(), Data::default(), Data::default());
    for glyph in glyphs {
        loca.long(glyf.0.len() as u32);
        let inside = || glyph.contours.iter().flatten();
        let left = low(&mut inside().map(|p| p.0));
        hmtx.words(&[WIDTH, left]);
        if glyph.contours.is_empty() {
            continue;
        }
        glyf.words(&[glyph.contours.len() as i32, left]);
        glyf.words(&[
            low(&mut inside().map(|p| p.1)),
            high(&mut inside().map(|p| p.0)),
            high(&mut inside().map(|p| p.1)),
        ]);
        let mut last = -1;
        for contour in &glyph.contours {
            last += contour.len() as i32;
            glyf.words(&[last]);
        }
        glyf.words(&[0]);
        // Each point is on the line, and has two words for its place.
        glyf.0.extend(inside().map(|_| 1));
        let mut from = 0;
        for x in inside().map(|p| p.0) {
            glyf.words(&[x - from]);
            from = x;
        }
        from = 0;
        for y in inside().map(|p| p.1) {
            glyf.words(&[y - from]);
            from = y;
        }
        glyf.0.resize(glyf.0.len().next_multiple_of(4), 0);
    }
    loca.long(glyf.0.len() as u32);

    // One segment for each character, and the end that every map has.
    let codes = || glyphs.iter().enumerate().skip(1);
    let segments = count;
    let power = 1 << segments.ilog2();
    let mut cmap = Data::default();
    cmap.words(&[0, 1, 3, 1]).long(12);
    cmap.words(&[4, 16 + segments * 8, 0, segments * 2]);
    cmap.words(&[power * 2, power.ilog2() as i32, (segments - power) * 2]);
    let all = |of: &dyn Fn(i32, i32) -> i32, end: i32| -> Vec<i32> {
        let each = codes().map(|(i, g)| of(i as i32, i32::from(g.code)));
        each.chain([end]).collect()
    };
    cmap.words(&all(&|_, code| code, 0xFFFF)).words(&[0]);
    cmap.words(&all(&|_, code| code, 0xFFFF));
    cmap.words(&all(&|index, code| index - code, 1));
    cmap.words(&all(&|_, _| 0, 0));

    let mut head = Data::default();
    head.long(0x0001_0000).long(0x0001_0000).long(0);
    head.long(0x5F0F_3CF5).words(&[0b1011, EM]);
    // Made and changed: 2026, in seconds from 1904.
    for _ in 0..2 {
        head.long(0).long(3_849_984_000);
    }
    head.words(&bounds).words(&[bold, 8, 2, 1, 0]);

    let mut hhea = Data::default();
    hhea.long(0x0001_0000).words(&[ABOVE, -BELOW, 0, WIDTH]);
    hhea.words(&[bounds[0], WIDTH - bounds[2], bounds[2], 1, 0, 0]);
    hhea.words(&[0, 0, 0, 0, 0, count]);

    let most = |of: &dyn Fn(&Glyph) -> usize| glyphs.iter().map(of).max().unwrap_or(0) as i32;
    let mut maxp = Data::default();
    maxp.long(0x0001_0000).words(&[
        count,
        most(&|g| g.contours.iter().map(Vec::len).sum()),
        most(&|g| g.contours.len()),
    ]);
    maxp.words(&[0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0]);

    let mut os2 = Data::default();
    os2.words(&[4, WIDTH, 400 + 300 * bold, 5, 0]);
    os2.words(&[1100, 1100, 0, 240, 1100, 1100, 0, 800, 100, 400, 0]);
    // Panose: a sans serif font where all characters have one width.
    os2.0
        .extend([2, 11, 5 + 3 * bold as u8, 9, 2, 2, 3, 2, 2, 4]);
    // Latin with its additions.
    os2.long(0b111).long(0).long(0).long(0);
    os2.0.extend(b"HSOS");
    let last = glyphs.iter().map(|g| i32::from(g.code)).max();
    os2.words(&[if bold == 1 { 0x20 } else { 0x40 }, 32, last.unwrap_or(0)]);
    os2.words(&[ABOVE, -BELOW, 0, ABOVE, BELOW]);
    os2.long(0b11).long(0).words(&[700, 1000, 0, 32, 1]);

    let full = format!("{FAMILY} {style}");
    let texts = [
        "Copyright Hollow Star OS, GPL-3.0-or-later".to_string(),
        FAMILY.to_string(),
        style.to_string(),
        full.clone(),
        full.clone(),
        "Version 1.0".to_string(),
        full.replace(' ', "").replace(style, &format!("-{style}")),
    ];
    let (mut name, mut letters) = (Data::default(), Data::default());
    name.words(&[0, texts.len() as i32, 6 + 12 * texts.len() as i32]);
    for (number, text) in (0..).zip(&texts) {
        let length = text.len() as i32 * 2;
        name.words(&[3, 1, 0x409, number, length, letters.0.len() as i32]);
        letters.words(&text.bytes().map(i32::from).collect::<Vec<_>>());
    }
    name.0.append(&mut letters.0);

    let mut post = Data::default();
    post.long(0x0003_0000).long(0).words(&[-200, 100]).long(1);
    post.long(0).long(0).long(0).long(0);

    let tables = [
        (b"OS/2", os2),
        (b"cmap", cmap),
        (b"glyf", glyf),
        (b"head", head),
        (b"hhea", hhea),
        (b"hmtx", hmtx),
        (b"loca", loca),
        (b"maxp", maxp),
        (b"name", name),
        (b"post", post),
    ];
    let number = tables.len() as i32;
    let mut start = Data::default();
    start.long(0x0001_0000);
    start.words(&[number, 128, 3, number * 16 - 128]);
    let mut body = Vec::new();
    let begin = start.0.len() + 16 * tables.len();
    let mut head_at = 0;
    for (tag, mut table) in tables {
        let length = table.0.len();
        table.0.resize(length.next_multiple_of(4), 0);
        if tag == b"head" {
            head_at = begin + body.len();
        }
        start.0.extend(tag);
        start.long(sum(&table.0));
        start.long((begin + body.len()) as u32).long(length as u32);
        body.append(&mut table.0);
    }
    let mut file = start.0;
    file.append(&mut body);
    let rest = 0xB1B0_AFBA_u32.wrapping_sub(sum(&file));
    file[head_at + 8..head_at + 12].copy_from_slice(&rest.to_be_bytes());
    file
}

fn sum(data: &[u8]) -> u32 {
    let words = data
        .chunks(4)
        .map(|w| u32::from_be_bytes(w.try_into().expect("whole words")));
    words.fold(0, u32::wrapping_add)
}
