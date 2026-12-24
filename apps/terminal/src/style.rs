//! Colors of the text, and characters that are lines and corners.

use libdelta_ui::{Canvas, Rect};

const BOLD: u32 = 1 << 21;
const UNDERLINE: u32 = 1 << 22;
const INVERSE: u32 = 1 << 23;
const DIM: u32 = 1 << 24;
/// Has a color of its own, or a background.
const COLORED: u32 = 1 << 25;
const FILLED: u32 = 1 << 26;
const CHARACTER: u32 = BOLD - 1;

/// How new characters look. Zero is plain text.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Style {
    flags: u32,
    /// Numbers of the 256 colors of xterm.
    color: u8,
    behind: u8,
}

/// One character on the screen. Zero is a place that nobody has used.
#[derive(Clone, Copy, Default)]
pub struct Cell {
    /// The character and the flags of its style.
    text: u32,
    color: u8,
    behind: u8,
}

/// Colors 0 to 15, which fit to the dark window.
const NAMED: [u32; 16] = [
    0x0024_2C3D,
    0x00E0_5561,
    0x007F_C06E,
    0x00E5_B454,
    0x005A_9CF0,
    0x00C0_7AE0,
    0x004F_BFC8,
    0x00C8_D0DC,
    0x0066_7085,
    0x00FF_7B86,
    0x00A2_DE8F,
    0x00FF_D166,
    0x0086_BBFF,
    0x00DC_9CF8,
    0x007E_E0E6,
    0x00FF_FFFF,
];

/// Steps of red, green and blue in colors 16 to 231.
const STEPS: [u32; 6] = [0, 95, 135, 175, 215, 255];

fn color(number: u8) -> u32 {
    let n = u32::from(number);
    match n {
        0..16 => NAMED[usize::from(number)],
        16..232 => {
            let step = |n: u32| STEPS[(n % 6) as usize];
            step((n - 16) / 36) << 16 | step((n - 16) / 6) << 8 | step(n - 16)
        }
        _ => (8 + (n - 232) * 10) * 0x0001_0101,
    }
}

/// The number of the color that is closest to this one.
fn closest(red: u16, green: u16, blue: u16) -> u8 {
    let [r, g, b] = [red, green, blue].map(|part| u32::from(part.min(255)));
    if r.abs_diff(g) < 8 && g.abs_diff(b) < 8 {
        return match r {
            0..4 => 16,
            247.. => 231,
            _ => (232 + (r.max(8) - 8) / 10).min(255) as u8,
        };
    }
    let step = |part: u32| {
        let steps = STEPS.iter().enumerate();
        let best = steps.min_by_key(|(_, step)| step.abs_diff(part));
        best.map_or(0, |(i, _)| i as u8)
    };
    16 + 36 * step(r) + 6 * step(g) + step(b)
}

impl Style {
    /// `ESC [ numbers m`.
    pub fn change(&mut self, numbers: &[u16]) {
        let mut rest = numbers;
        while let [number, others @ ..] = rest {
            rest = others;
            match number {
                0 => *self = Self::default(),
                1 => self.flags |= BOLD,
                2 => self.flags |= DIM,
                4 => self.flags |= UNDERLINE,
                7 => self.flags |= INVERSE,
                21 | 22 => self.flags &= !(BOLD | DIM),
                24 => self.flags &= !UNDERLINE,
                27 => self.flags &= !INVERSE,
                30..=37 => self.set_color((number - 30) as u8),
                90..=97 => self.set_color((number - 90 + 8) as u8),
                39 => self.flags &= !COLORED,
                40..=47 => self.set_behind((number - 40) as u8),
                100..=107 => self.set_behind((number - 100 + 8) as u8),
                49 => self.flags &= !FILLED,
                38 | 48 => {
                    let chosen = match *others {
                        [5, n, ref left @ ..] => {
                            rest = left;
                            n.min(255) as u8
                        }
                        [2, r, g, b, ref left @ ..] => {
                            rest = left;
                            closest(r, g, b)
                        }
                        _ => return,
                    };
                    match number {
                        38 => self.set_color(chosen),
                        _ => self.set_behind(chosen),
                    }
                }
                _ => {}
            }
        }
    }

    fn set_color(&mut self, number: u8) {
        self.flags |= COLORED;
        self.color = number;
    }

    fn set_behind(&mut self, number: u8) {
        self.flags |= FILLED;
        self.behind = number;
    }
}

impl Cell {
    pub fn new(character: char, style: Style) -> Self {
        Self {
            text: character as u32 | style.flags,
            color: style.color,
            behind: style.behind,
        }
    }

    /// What erasing leaves: only the background.
    pub fn empty(style: Style) -> Self {
        Self {
            text: style.flags & FILLED,
            color: 0,
            behind: style.behind,
        }
    }

    pub fn character(self) -> char {
        match char::from_u32(self.text & CHARACTER) {
            None | Some('\0') => ' ',
            Some(character) => character,
        }
    }

    pub fn is_unused(self) -> bool {
        self.text & CHARACTER == 0
    }

    pub fn is_bold(self) -> bool {
        self.text & BOLD != 0
    }

    pub fn is_underlined(self) -> bool {
        self.text & UNDERLINE != 0
    }

    /// Color of the character and of what is behind it.
    pub fn colors(self, plain: u32, plain_behind: u32) -> (u32, u32) {
        let has = |flag| self.text & flag != 0;
        let mut front = match self.color {
            _ if !has(COLORED) => plain,
            // Bold text is brighter.
            n @ 0..8 if has(BOLD) => color(n + 8),
            n => color(n),
        };
        let mut behind = match has(FILLED) {
            true => color(self.behind),
            false => plain_behind,
        };
        if has(INVERSE) {
            (front, behind) = (behind, front);
        }
        if has(DIM) {
            // Half way to the background.
            front = ((front & 0x00FE_FEFE) >> 1) + ((behind & 0x00FE_FEFE) >> 1);
        }
        (front, behind)
    }
}

/// What a character means after `ESC ( 0`.
pub fn line_character(character: char) -> char {
    match character {
        'j' => '┘',
        'k' => '┐',
        'l' => '┌',
        'm' => '└',
        'n' => '┼',
        'q' => '─',
        't' => '├',
        'u' => '┤',
        'v' => '┴',
        'w' => '┬',
        'x' => '│',
        'a' => '▒',
        '~' => '•',
        '`' => '*',
        _ => character,
    }
}

/// Draws lines, corners and blocks, which reach the edges so that they meet. `false` for other
/// characters.
pub fn draw_line(canvas: &mut Canvas, area: Rect, character: char, color: u32) -> bool {
    let Rect { x, y, w, h } = area;
    let (middle_x, middle_y) = (x + w / 2 - 1, y + h / 2);
    // Up, right, down and left.
    let sides: [bool; 4] = match character {
        '─' | '━' | '═' | '╌' | '┄' => [false, true, false, true],
        '│' | '┃' | '║' | '╎' | '┆' => [true, false, true, false],
        '┌' | '┏' | '╔' | '╭' => [false, true, true, false],
        '┐' | '┓' | '╗' | '╮' => [false, false, true, true],
        '└' | '┗' | '╚' | '╰' => [true, true, false, false],
        '┘' | '┛' | '╝' | '╯' => [true, false, false, true],
        '├' | '┣' | '╠' => [true, true, true, false],
        '┤' | '┫' | '╣' => [true, false, true, true],
        '┬' | '┳' | '╦' => [false, true, true, true],
        '┴' | '┻' | '╩' => [true, true, false, true],
        '┼' | '╋' | '╬' => [true; 4],
        '█' => {
            canvas.fill(area, color);
            return true;
        }
        '▀' => {
            canvas.fill(Rect::new(x, y, w, h / 2), color);
            return true;
        }
        // Eighths from below, and from the left.
        '▁'..='▇' => {
            let part = h * (character as i32 - '▁' as i32 + 1) / 8;
            canvas.fill(Rect::new(x, y + h - part, w, part), color);
            return true;
        }
        '▉'..='▏' => {
            let part = w * ('▏' as i32 - character as i32 + 1) / 8;
            canvas.fill(Rect::new(x, y, part.max(1), h), color);
            return true;
        }
        '▐' => {
            canvas.fill(Rect::new(x + w / 2, y, w - w / 2, h), color);
            return true;
        }
        '░' | '▒' | '▓' => {
            let every = match character {
                '░' => 4,
                '▒' => 2,
                _ => 1,
            };
            for row in 0..h {
                for column in (row % 2 * every / 2..w).step_by(every as usize) {
                    if every > 1 || (row + column) % 3 > 0 {
                        canvas.fill(Rect::new(x + column, y + row, 1, 1), color);
                    }
                }
            }
            return true;
        }
        '▲' | '△' | '▼' | '▽' => {
            // A triangle as wide as the cell, in the middle of its height.
            let rows = w / 2;
            for row in 0..rows {
                let half = if matches!(character, '▲' | '△') {
                    row
                } else {
                    rows - 1 - row
                };
                let top = middle_y - rows / 2 + row;
                canvas.fill(Rect::new(middle_x - half, top, 2 * half + 1, 1), color);
            }
            return true;
        }
        _ => return false,
    };
    let parts = [
        Rect::new(middle_x, y, 1, middle_y - y + 1),
        Rect::new(middle_x, middle_y, x + w - middle_x, 1),
        Rect::new(middle_x, middle_y, 1, y + h - middle_y),
        Rect::new(x, middle_y, middle_x - x + 1, 1),
    ];
    for (part, _) in parts.into_iter().zip(sides).filter(|(_, side)| *side) {
        canvas.fill(part, color);
    }
    true
}
