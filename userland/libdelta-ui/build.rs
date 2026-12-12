//! Draws the fonts from `src/glyphs.txt` and the icons from `src/icons.txt`.

#[path = "build_font.rs"]
mod font;
#[path = "build_icons.rs"]
mod icons;

use std::path::Path;
use std::{env, fs};

use font::{Size, distance};

const SIZES: [Size; 8] = [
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
        name: "LOGO",
        capitals: 36.0,
        small_letters: 25.5,
        pen: 3.8,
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

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build_font.rs");
    println!("cargo:rerun-if-changed=src/glyphs.txt");
    let source = fs::read_to_string("src/glyphs.txt").expect("glyphs.txt");
    let code = font::generate(&source, &SIZES);
    let target = Path::new(&env::var("OUT_DIR").expect("set by Cargo")).join("font.rs");
    fs::write(target, code).expect("OUT_DIR is writable");
    icons::build();
}
