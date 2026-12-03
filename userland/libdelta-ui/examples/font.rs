//! Writes a picture with all fonts: `font <file.ppm>`

use std::fs;

use libdelta_ui::{ACCENT, BG, Canvas, MUTED, Rect, TEXT, font};

fn main() {
    let path = std::env::args().nth(1).expect("usage: font <file.ppm>");
    let mut pixels = vec![BG; 620 * 330];
    let mut canvas = Canvas::new(&mut pixels, 620);
    let lines = [
        "The quick brown fox jumps over the lazy dog. 0123456789",
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz",
        "Zażółć gęślą jaźń. ZAŻÓŁĆ GĘŚLĄ JAŹŃ.  ★ ▣ ⓘ ⏻ ▤ → ← ↑ ↓ • … × °",
        "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~  Memory: 412 MiB free",
    ];
    let mut y = 10;
    for (font, color) in [
        (&font::TEXT, TEXT),
        (&font::BOLD, MUTED),
        (&font::TITLE, TEXT),
    ] {
        for line in lines {
            canvas.text(font, 10, y, line, color);
            y += font.capitals * 2;
        }
    }
    canvas.rounded(Rect::new(500, 10, 110, 60), 8, ACCENT, 255);
    let mut data = b"P6 620 330 255\n".to_vec();
    data.extend(pixels.iter().flat_map(|p| p.to_be_bytes()[1..].to_vec()));
    fs::write(path, data).expect("the picture can be written");
}
