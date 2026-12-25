//! Writes the monospace font in the BDF format, for programs of X11: `bdf <file.bdf>`

use std::fmt::Write;
use std::fs;

use libdelta_ui::font;

/// Rows above and below the baseline, and the width of a character.
const ABOVE: i32 = 13;
const BELOW: i32 = 4;
const WIDTH: i32 = 8;
/// Fonts of X have no gray: a pixel is set from this coverage on.
const SET: u8 = 112;

fn main() {
    let path = std::env::args().nth(1).expect("usage: bdf <file.bdf>");
    let characters = (' '..'\u{FFFF}').filter_map(|c| {
        let glyph = font::MONO.glyph(c)?;
        // Others only look like this one.
        let own = c == '?' || !std::ptr::eq(glyph, font::MONO.glyph('?')?);
        let similar = (u32::from(c) > 126).then(|| {
            (' '..='~').any(|a| font::MONO.glyph(a).is_some_and(|g| std::ptr::eq(g, glyph)))
        });
        (own && similar != Some(true)).then_some((c, glyph))
    });
    let characters: Vec<_> = characters.collect();
    let height = ABOVE + BELOW;
    let points = height * 10 * 72 / 96;
    let name = format!(
        "-hollowstar-mono-medium-r-normal--{height}-{points}-96-96-c-{}-iso10646-1",
        WIDTH * 10
    );
    let mut text = format!(
        "STARTFONT 2.1\nFONT {name}\nSIZE {height} 96 96\n\
         FONTBOUNDINGBOX {WIDTH} {height} 0 -{BELOW}\nSTARTPROPERTIES 4\n\
         FONT_ASCENT {ABOVE}\nFONT_DESCENT {BELOW}\nDEFAULT_CHAR 63\n\
         COPYRIGHT \"GPL-3.0-or-later, Hollow Star OS\"\nENDPROPERTIES\nCHARS {}\n",
        characters.len()
    );
    for (c, glyph) in characters {
        let code = u32::from(c);
        write!(
            text,
            "STARTCHAR U+{code:04X}\nENCODING {code}\nSWIDTH 500 0\nDWIDTH {WIDTH} 0\n\
             BBX {WIDTH} {height} 0 -{BELOW}\nBITMAP\n"
        )
        .expect("writing to a string");
        let pixels = font::MONO.pixels(glyph);
        for y in 0..height {
            let row = y - ABOVE + glyph.top;
            let mut bits = 0;
            for x in 0..WIDTH {
                let column = x - glyph.left;
                let inside = (0..glyph.width as i32).contains(&column)
                    && (0..glyph.height as i32).contains(&row);
                if inside && pixels[row as usize * glyph.width + column as usize] >= SET {
                    bits |= 0x80 >> x;
                }
            }
            writeln!(text, "{bits:02X}").expect("writing to a string");
        }
        text.push_str("ENDCHAR\n");
    }
    text.push_str("ENDFONT\n");
    fs::write(&path, text).expect("the file");
    println!("{name}");
}
