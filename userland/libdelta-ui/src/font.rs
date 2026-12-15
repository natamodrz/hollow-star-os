//! Proportional and monospace fonts, drawn by `build.rs`.

use crate::Text;

pub struct Font {
    /// Height of capital letters.
    pub capitals: i32,
    glyphs: &'static [Glyph],
    pixels: &'static [u8],
}

pub struct Glyph {
    character: char,
    pub advance: i32,
    /// Position of the top left pixel, relative to the start of the character on the baseline.
    pub left: i32,
    pub top: i32,
    pub width: usize,
    pub height: usize,
    offset: usize,
}

impl Font {
    /// Unknown characters look like `?`, typographic ones like those on the keyboard, and letters
    /// of other languages like those without an accent.
    pub fn glyph(&self, character: char) -> Option<&'static Glyph> {
        let find = |c: char| {
            let found = self.glyphs.binary_search_by_key(&c, |g| g.character);
            found.ok().map(|i| &self.glyphs[i])
        };
        let simple = match character {
            '‘' | '’' | '‚' => '\'',
            '“' | '”' | '„' => '"',
            '‐'..='―' => '-',
            '\u{A0}' => ' ',
            'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'Ā' | 'Ă' => 'A',
            'Ç' | 'Ĉ' | 'Ċ' | 'Č' => 'C',
            'Ð' | 'Ď' | 'Đ' => 'D',
            'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ĕ' | 'Ė' | 'Ě' => 'E',
            'Ĝ' | 'Ğ' | 'Ġ' | 'Ģ' => 'G',
            'Ĥ' => 'H',
            'Ì' | 'Í' | 'Î' | 'Ï' | 'Ĩ' | 'Ī' | 'Ĭ' | 'Į' | 'İ' => 'I',
            'Ĵ' => 'J',
            'Ķ' => 'K',
            'Ĺ' | 'Ļ' | 'Ľ' => 'L',
            'Ñ' | 'Ņ' | 'Ň' => 'N',
            'Ò' | 'Ô' | 'Õ' | 'Ö' | 'Ø' | 'Ō' | 'Ŏ' | 'Ő' => 'O',
            'Ŕ' | 'Ŗ' | 'Ř' => 'R',
            'Ŝ' | 'Ş' | 'Š' => 'S',
            'Ţ' | 'Ť' => 'T',
            'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ũ' | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų' => 'U',
            'Ŵ' => 'W',
            'Ý' | 'Ŷ' | 'Ÿ' => 'Y',
            'Ž' => 'Z',
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' => 'a',
            'ç' | 'ĉ' | 'ċ' | 'č' => 'c',
            'ð' | 'ď' | 'đ' => 'd',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ě' => 'e',
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
            'ĥ' => 'h',
            'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' => 'i',
            'ĵ' => 'j',
            'ķ' => 'k',
            'ĺ' | 'ļ' | 'ľ' => 'l',
            'ñ' | 'ņ' | 'ň' => 'n',
            'ò' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' => 'o',
            'ŕ' | 'ŗ' | 'ř' => 'r',
            'ß' | 'ŝ' | 'ş' | 'š' => 's',
            'ţ' | 'ť' => 't',
            'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
            'ŵ' => 'w',
            'ý' | 'ÿ' | 'ŷ' => 'y',
            'ž' => 'z',
            _ => '?',
        };
        find(character).or_else(|| find(simple))
    }

    /// Coverage of the glyph's pixels, row by row.
    pub fn pixels(&self, glyph: &Glyph) -> &'static [u8] {
        &self.pixels[glyph.offset..][..glyph.width * glyph.height]
    }

    pub fn width(&self, text: &str) -> i32 {
        let advance = |c| self.glyph(c).map_or(0, |glyph| glyph.advance);
        text.chars().map(advance).sum()
    }

    /// Leaves out the end of a text that is too wide.
    pub fn shorten(&self, text: &str, width: i32) -> Text<60> {
        let mut short = Text::from(text);
        if self.width(text) > width {
            while !short.is_empty() && self.width(&short) + self.width("…") > width {
                short.pop();
            }
            short.push('…');
        }
        short
    }
}

include!(concat!(env!("OUT_DIR"), "/font.rs"));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_needed_characters_exist() {
        let polish = "ąćęłńóśźżĄĆĘŁŃÓŚŹŻ";
        let special = "€£¥¢©®™°±×÷≠≤≥½¼¾²³µ§¶•…–—„”“‘’«»‹›←→↑↓✓¿¡ß≈∞√πΩΔ∑‰¹⁰·¬†‡№♪äöüÄÖÜéèêëáàâçíîïñôúùûýčšžřěůø";
        for font in [&TEXT, &BOLD, &TITLE, &MONO] {
            for c in (' '..='~').chain(polish.chars()).chain(special.chars()) {
                let glyph = font.glyph(c).expect("a glyph");
                assert_eq!(glyph.character, c);
                assert!(glyph.advance > 0);
                assert!(
                    c == ' ' || font.pixels(glyph).iter().any(|p| *p > 100),
                    "{c}"
                );
            }
        }
        for (accent, plain) in ['å', 'Å', 'ő', 'ű'].into_iter().zip("aAou".chars()) {
            let glyph = TEXT.glyph(accent).expect("a glyph");
            assert_eq!(glyph.character, plain);
        }
        assert_eq!(MONO.width("iW."), 24);
        assert_eq!(MONO.width("€—½ß"), 32);
        assert_eq!(TEXT.width("ab"), TEXT.width("a") + TEXT.width("b"));
    }
}
