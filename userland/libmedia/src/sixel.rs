//! Pictures that programs draw in a terminal (`ESC P … q data ESC \`). Each character from `?` to
//! `~` paints a column of six pixels.

/// Largest picture. Rows in memory are always this wide.
pub const WIDTH: usize = 1600;
pub const HEIGHT: usize = 1200;
/// A painted pixel has this too; `0` = nothing there.
const PAINTED: u32 = 0xFF00_0000;

/// The first colors of a VT340, in percent.
const FIRST: [[u32; 3]; 16] = [
    [0, 0, 0],
    [20, 20, 80],
    [80, 13, 13],
    [20, 80, 20],
    [80, 20, 80],
    [20, 80, 80],
    [80, 80, 20],
    [53, 53, 53],
    [26, 26, 26],
    [33, 33, 60],
    [60, 26, 26],
    [33, 60, 33],
    [60, 33, 60],
    [33, 60, 60],
    [60, 60, 33],
    [80, 80, 80],
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Command {
    None,
    /// `! count`
    Repeat,
    /// `# color ; kind ; x ; y ; z`
    Color,
    /// `" …`, the size of the picture, which is not needed.
    Raster,
}

pub struct Sixel {
    colors: [u32; 256],
    color: usize,
    x: usize,
    /// Top of the present row of six pixels.
    y: usize,
    command: Command,
    numbers: [u32; 5],
    count: usize,
    repeat: usize,
    size: [usize; 2],
}

impl Default for Sixel {
    fn default() -> Self {
        let mut colors = [PAINTED; 256];
        for (color, parts) in colors.iter_mut().zip(FIRST) {
            *color = from_percent(parts);
        }
        Self {
            colors,
            color: 0,
            x: 0,
            y: 0,
            command: Command::None,
            numbers: [0; 5],
            count: 0,
            repeat: 1,
            size: [0; 2],
        }
    }
}

impl Sixel {
    /// Width and height of what was painted.
    pub fn size(&self) -> [usize; 2] {
        self.size
    }

    /// Takes one character. `pixels` has [`WIDTH`] × [`HEIGHT`] places, all `0` at the start.
    pub fn feed(&mut self, byte: u8, pixels: &mut [u32]) {
        if self.command != Command::None {
            match byte {
                b'0'..=b'9' => {
                    let i = self.count.min(self.numbers.len() - 1);
                    let number = &mut self.numbers[i];
                    *number = (*number * 10 + u32::from(byte - b'0')).min(100_000);
                    return;
                }
                b';' => {
                    self.count = (self.count + 1).min(self.numbers.len());
                    return;
                }
                _ => self.finish(),
            }
        }
        match byte {
            b'!' => self.begin(Command::Repeat),
            b'#' => self.begin(Command::Color),
            b'"' => self.begin(Command::Raster),
            b'$' => self.x = 0,
            b'-' => {
                self.x = 0;
                self.y = (self.y + 6).min(HEIGHT);
            }
            b'?'..=b'~' => self.paint(byte - b'?', pixels),
            _ => {}
        }
    }

    fn begin(&mut self, command: Command) {
        self.command = command;
        self.numbers = [0; 5];
        self.count = 0;
    }

    fn finish(&mut self) {
        let [first, kind, a, b, c] = self.numbers;
        match core::mem::replace(&mut self.command, Command::None) {
            Command::Repeat => self.repeat = (first as usize).max(1),
            Command::Color => {
                self.color = first as usize % self.colors.len();
                match kind {
                    1 if self.count >= 4 => self.colors[self.color] = from_hue([a, b, c]),
                    2 if self.count >= 4 => self.colors[self.color] = from_percent([a, b, c]),
                    _ => {}
                }
            }
            Command::Raster | Command::None => {}
        }
    }

    fn paint(&mut self, bits: u8, pixels: &mut [u32]) {
        let start = self.x.min(WIDTH);
        let end = (start + core::mem::replace(&mut self.repeat, 1)).min(WIDTH);
        self.x = end;
        if bits == 0 || start == end {
            return;
        }
        for bit in (0..6).filter(|bit| bits & 1 << bit != 0) {
            let y = self.y + bit;
            if y >= HEIGHT {
                break;
            }
            if let Some(row) = pixels.get_mut(y * WIDTH + start..y * WIDTH + end) {
                row.fill(self.colors[self.color]);
                self.size = [self.size[0].max(end), self.size[1].max(y + 1)];
            }
        }
    }
}

fn from_percent(parts: [u32; 3]) -> u32 {
    parts.iter().fold(PAINTED >> 24, |color, part| {
        (color << 8) | ((part.min(&100) * 255 + 50) / 100)
    })
}

/// Hue (0 = blue, 120 = red, 240 = green), lightness and saturation in percent.
fn from_hue([hue, light, saturation]: [u32; 3]) -> u32 {
    let hue = (hue as i32 + 240) % 360;
    let (light, saturation) = (light.min(100) as i32, saturation.min(100) as i32);
    // In 1/100 percent.
    let chroma = (100 - (2 * light - 100).abs()) * saturation;
    let second = chroma * (60 - (hue % 120 - 60).abs()) / 60;
    let least = light * 100 - chroma / 2;
    let parts = match hue / 60 {
        0 => [chroma, second, 0],
        1 => [second, chroma, 0],
        2 => [0, chroma, second],
        3 => [0, second, chroma],
        4 => [second, 0, chroma],
        _ => [chroma, 0, second],
    };
    from_percent(parts.map(|part| ((part + least).max(0) / 100) as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(data: &[u8]) -> (Sixel, Vec<u32>) {
        let mut pixels = vec![0; WIDTH * HEIGHT];
        let mut sixel = Sixel::default();
        for byte in data {
            sixel.feed(*byte, &mut pixels);
        }
        (sixel, pixels)
    }

    #[test]
    fn paints_colors_rows_and_repeats() {
        // Red for three columns, then blue over the lowest pixels, and one green pixel below.
        let data = b"\"1;1;3;7#1;2;100;0;0!3~$#2;1;0;50;100__-#3;1;240;50;100@";
        let (sixel, pixels) = picture(data);
        assert_eq!(sixel.size(), [3, 7]);
        let at = |x: usize, y: usize| pixels[y * WIDTH + x];
        assert_eq!(at(0, 0), 0xFFFF_0000);
        assert_eq!(at(2, 5), 0xFFFF_0000);
        assert_eq!(at(1, 5), 0xFF00_00FF);
        assert_eq!(at(0, 6), 0xFF00_FF00);
        assert_eq!(at(1, 6), 0);
    }

    #[test]
    fn stays_inside_with_wrong_data() {
        let mut data = Vec::from(&b"#999;2;900;900;900!99999999~"[..]);
        data.extend([b'-'; 400]);
        data.extend(b"!5~#;;;;;;;;;1~\"~");
        let (sixel, _) = picture(&data);
        assert_eq!(sixel.size(), [WIDTH, 6]);
    }
}
