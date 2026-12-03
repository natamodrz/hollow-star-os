//! Draws the icons. Every shape knows its distance to a pixel, which gives smooth edges.

use std::fmt::Write;
use std::path::PathBuf;
use std::{env, fs};

/// Width and height of the grid that `icons.txt` uses.
const GRID: f32 = 48.0;

type Color = [f32; 3];

enum Shape {
    /// Center, half size and corner radius.
    Rect([f32; 5]),
    /// Center and radius.
    Circle([f32; 3]),
    /// Points and thickness.
    Line(Vec<[f32; 2]>, f32),
    Polygon(Vec<[f32; 2]>),
}

struct Layer {
    shape: Shape,
    opacity: f32,
    /// At the top and at the bottom of the shape.
    colors: [Color; 2],
    top: f32,
    height: f32,
    /// The colors change towards the lower right corner, by `x + y` instead of `y`.
    diagonal: bool,
}

pub fn build() {
    println!("cargo:rerun-if-changed=build_icons.rs");
    println!("cargo:rerun-if-changed=src/icons.txt");
    let source = fs::read_to_string("src/icons.txt").expect("icons.txt");
    let out = PathBuf::from(env::var("OUT_DIR").expect("set by Cargo"));
    let mut code = String::new();
    let mut small = String::new();
    let mut lines = source.lines().peekable();
    while let Some(line) = lines.next() {
        let Some(header) = line.strip_prefix("icon ") else {
            continue;
        };
        let mut words = header.split_whitespace();
        let name = words.next().expect("a name");
        let mut layers = Vec::new();
        while let Some(line) = lines.next_if(|line| line.starts_with(' ')) {
            layers.push(parse(line));
        }
        let mut sizes = String::new();
        for size in words {
            let side: usize = size.parse().expect("a size");
            let file = out.join(format!("icon-{name}-{side}"));
            fs::write(&file, draw(&layers, side)).expect("OUT_DIR is writable");
            let picture = format!("({side}, include_bytes!({file:?})), ");
            if side == 24 {
                writeln!(small, "    ({name:?}, Icon {{ sizes: &[{picture}] }}),")
                    .expect("writing to a string");
            }
            sizes.push_str(&picture);
        }
        let name = name.to_uppercase();
        writeln!(
            code,
            "pub static {name}: Icon = Icon {{ sizes: &[{sizes}] }};"
        )
        .expect("writing to a string");
    }
    writeln!(code, "static SMALL: &[(&str, Icon)] = &[\n{small}];").expect("writing to a string");
    fs::write(out.join("icons.rs"), code).expect("OUT_DIR is writable");
}

fn parse(line: &str) -> Layer {
    let mut words = line.split_whitespace();
    let kind = words.next().expect("a shape");
    let mut color = || {
        let text = words.next().expect("a color");
        let value = u32::from_str_radix(text, 16).expect("a color");
        [16, 8, 0].map(|shift| (value >> shift & 0xFF) as f32)
    };
    let colors = [color(), color()];
    let mut numbers: Vec<f32> = Vec::new();
    let mut opacity = 1.0;
    for word in words {
        match word.strip_suffix('%') {
            Some(percent) => opacity = percent.parse::<f32>().expect("a number") / 100.0,
            None => numbers.push(word.parse().expect("a number")),
        }
    }
    let points = |numbers: &[f32]| -> Vec<[f32; 2]> { numbers.as_chunks().0.to_vec() };
    let (shape, top, height) = match kind {
        "rect" => {
            let [x, y, w, h, r] = numbers[..] else {
                panic!("rect needs x y width height radius");
            };
            let shape = [x + w / 2.0, y + h / 2.0, w / 2.0, h / 2.0, r];
            (Shape::Rect(shape), y, h)
        }
        "circle" => {
            let [x, y, r] = numbers[..] else {
                panic!("circle needs x y radius");
            };
            (Shape::Circle([x, y, r]), y - r, 2.0 * r)
        }
        "line" => (Shape::Line(points(&numbers[1..]), numbers[0]), 0.0, GRID),
        "poly" => {
            let points = points(&numbers);
            let y = || points.iter().map(|p| p[1]);
            let (top, bottom) = (y().fold(GRID, f32::min), y().fold(0.0, f32::max));
            (Shape::Polygon(points), top, bottom - top)
        }
        "fade" => {
            let points = points(&numbers[2..]);
            (Shape::Polygon(points), numbers[0], numbers[1] - numbers[0])
        }
        _ => panic!("unknown shape {kind}"),
    };
    Layer {
        shape,
        opacity,
        colors,
        top,
        height,
        diagonal: kind == "fade",
    }
}

fn draw(layers: &[Layer], side: usize) -> Vec<u8> {
    let unit = GRID / side as f32;
    let mut out = Vec::new();
    for i in 0..side * side {
        let x = ((i % side) as f32 + 0.5) * unit;
        let y = ((i / side) as f32 + 0.5) * unit;
        let (mut color, mut total) = ([0.0; 3], 0.0);
        for layer in layers {
            let inside = (0.5 - layer.shape.distance([x, y]) / unit).clamp(0.0, 1.0);
            let alpha = inside * layer.opacity;
            let along = if layer.diagonal { x + y } else { y };
            let part = ((along - layer.top) / layer.height).clamp(0.0, 1.0);
            let below = total * (1.0 - alpha);
            total = alpha + below;
            if total > 0.0 {
                for (i, value) in color.iter_mut().enumerate() {
                    let [from, to] = layer.colors.map(|c| c[i]);
                    let own = from + (to - from) * part;
                    *value = (own * alpha + *value * below) / total;
                }
            }
        }
        out.extend(color.map(|value: f32| value.round() as u8));
        out.push((total * 255.0).round() as u8);
    }
    out
}

impl Shape {
    /// Negative inside.
    fn distance(&self, [x, y]: [f32; 2]) -> f32 {
        match self {
            Self::Rect([cx, cy, half_w, half_h, r]) => {
                let (dx, dy) = ((x - cx).abs() - half_w + r, (y - cy).abs() - half_h + r);
                dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r
            }
            Self::Circle([cx, cy, r]) => (x - cx).hypot(y - cy) - r,
            Self::Line(points, pen) => edge(points, [x, y]) - pen / 2.0,
            Self::Polygon(points) => {
                let mut closed = points.clone();
                closed.push(points[0]);
                let crosses = |pair: &&[[f32; 2]]| {
                    let [[x0, y0], [x1, y1]] = [pair[0], pair[1]];
                    (y0 > y) != (y1 > y) && x < x0 + (y - y0) * (x1 - x0) / (y1 - y0)
                };
                let inside = closed.windows(2).filter(crosses).count() % 2 == 1;
                let distance = edge(&closed, [x, y]);
                if inside { -distance } else { distance }
            }
        }
    }
}

fn edge(points: &[[f32; 2]], point: [f32; 2]) -> f32 {
    let pairs = points.windows(2);
    let lines = pairs.map(|p| super::distance(point.into(), p[0].into(), p[1].into()));
    lines.fold(f32::MAX, f32::min)
}
