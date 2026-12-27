//! Reads and writes PNG pictures.

/// What the beginning of a file tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Info {
    pub width: usize,
    pub height: usize,
    depth: usize,
    /// Numbers per point.
    channels: usize,
    palette: bool,
}

const START: &[u8] = b"\x89PNG\r\n\x1A\n";
/// First length of each code, and how many more bits follow.
const LENGTHS: [(u16, u8); 29] = [
    (3, 0),
    (4, 0),
    (5, 0),
    (6, 0),
    (7, 0),
    (8, 0),
    (9, 0),
    (10, 0),
    (11, 1),
    (13, 1),
    (15, 1),
    (17, 1),
    (19, 2),
    (23, 2),
    (27, 2),
    (31, 2),
    (35, 3),
    (43, 3),
    (51, 3),
    (59, 3),
    (67, 4),
    (83, 4),
    (99, 4),
    (115, 4),
    (131, 5),
    (163, 5),
    (195, 5),
    (227, 5),
    (258, 0),
];
const END: u16 = 256;

fn number(data: &[u8], at: usize) -> Option<usize> {
    let bytes = data.get(at..at + 4)?;
    let number = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    usize::try_from(number).ok()
}

/// Content of the next part of a file, and where the one after it starts.
fn part(data: &[u8], at: usize) -> Option<(&[u8], &[u8], usize)> {
    let end = at.checked_add(8)?.checked_add(number(data, at)?)?;
    Some((data.get(at + 4..at + 8)?, data.get(at + 8..end)?, end + 4))
}

impl Info {
    /// `None` if this is not a picture that can be read.
    pub fn read(data: &[u8]) -> Option<Self> {
        let (name, header, _) = part(data, START.len())?;
        if !data.starts_with(START) || name != b"IHDR" {
            return None;
        }
        let (width, height) = (number(header, 0)?, number(header, 4)?);
        let &[depth, kind, 0, 0, interlaced] = header.get(8..13)? else {
            return None;
        };
        let channels = match kind {
            0 | 3 => 1,
            2 => 3,
            4 => 2,
            6 => 4,
            _ => return None,
        };
        let sizes = (1..=1 << 15).contains(&width) && (1..=1 << 15).contains(&height);
        (sizes && matches!(depth, 1 | 2 | 4 | 8 | 16) && interlaced == 0).then_some(Self {
            width,
            height,
            depth: depth.into(),
            channels,
            palette: kind == 3,
        })
    }

    fn row(&self) -> usize {
        (self.width * self.channels * self.depth).div_ceil(8)
    }

    /// Memory that [`decode`] needs.
    pub fn scratch(&self) -> usize {
        (self.row() + 1) * self.height
    }
}

/// Reads the bits of all parts with the picture.
struct Bits<'a> {
    data: &'a [u8],
    next: usize,
    rest: &'a [u8],
    window: u32,
    count: u32,
}

impl Bits<'_> {
    fn byte(&mut self) -> Option<u8> {
        while self.rest.is_empty() {
            let (name, content, next) = part(self.data, self.next)?;
            self.next = next;
            if name == b"IDAT" {
                self.rest = content;
            }
        }
        let (first, rest) = self.rest.split_first()?;
        self.rest = rest;
        Some(*first)
    }

    /// At most 16 bits.
    fn read(&mut self, count: u32) -> Option<u32> {
        while self.count < count {
            self.window |= u32::from(self.byte()?) << self.count;
            self.count += 8;
        }
        let value = self.window & ((1 << count) - 1);
        self.window >>= count;
        self.count -= count;
        Some(value)
    }

    fn symbol(&mut self, codes: &Codes) -> Option<u16> {
        let (mut code, mut first, mut index) = (0, 0, 0);
        for count in &codes.counts[1..] {
            let count = usize::from(*count);
            code |= self.read(1)? as usize;
            if code < first + count {
                return codes.symbols.get(index + code - first).copied();
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

struct Codes {
    /// How many codes have each length.
    counts: [u16; 16],
    symbols: [u16; 288],
}

impl Codes {
    fn new(lengths: &[u8]) -> Self {
        let mut codes = Self {
            counts: [0; 16],
            symbols: [0; 288],
        };
        for length in lengths {
            codes.counts[usize::from(*length)] += 1;
        }
        codes.counts[0] = 0;
        let mut place = 0;
        for length in 1..16 {
            for (symbol, _) in lengths.iter().enumerate().filter(|l| *l.1 == length) {
                codes.symbols[place] = symbol as u16;
                place += 1;
            }
        }
        codes
    }
}

/// Codes for letters and lengths, and for distances.
fn read_codes(bits: &mut Bits) -> Option<(Codes, Codes)> {
    const ORDER: [usize; 19] = [
        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
    ];
    let letters = bits.read(5)? as usize + 257;
    let distances = bits.read(5)? as usize + 1;
    let count = bits.read(4)? as usize + 4;
    let mut lengths = [0; 19];
    for place in &ORDER[..count] {
        lengths[*place] = bits.read(3)? as u8;
    }
    let codes = Codes::new(&lengths);
    let mut lengths = [0; 288 + 32];
    let mut at = 0;
    while at < letters + distances {
        let (value, times) = match bits.symbol(&codes)? {
            16 => (*lengths.get(at.checked_sub(1)?)?, 3 + bits.read(2)?),
            17 => (0, 3 + bits.read(3)?),
            18 => (0, 11 + bits.read(7)?),
            length => (length as u8, 1),
        };
        lengths.get_mut(at..at + times as usize)?.fill(value);
        at += times as usize;
    }
    let distances = lengths.get(letters..letters + distances)?;
    Some((
        Codes::new(lengths.get(..letters.min(288))?),
        Codes::new(distances),
    ))
}

fn inflate(bits: &mut Bits, out: &mut [u8]) -> Option<()> {
    let mut at = 0;
    loop {
        let last = bits.read(1)? == 1;
        let codes = match bits.read(2)? {
            0 => {
                (bits.window, bits.count) = (0, 0);
                let length = bits.read(16)? as usize;
                bits.read(16)?;
                for place in out.get_mut(at..at + length)? {
                    *place = bits.byte()?;
                }
                at += length;
                None
            }
            1 => {
                let mut lengths = [8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                Some((Codes::new(&lengths), Codes::new(&[5; 30])))
            }
            2 => Some(read_codes(bits)?),
            _ => return None,
        };
        while let Some((letters, distances)) = &codes {
            let symbol = bits.symbol(letters)?;
            if symbol == END {
                break;
            }
            if symbol < END {
                *out.get_mut(at)? = symbol as u8;
                at += 1;
                continue;
            }
            let (length, more) = *LENGTHS.get(usize::from(symbol - END - 1))?;
            let length = usize::from(length) + bits.read(more.into())? as usize;
            let distance = match u32::from(bits.symbol(distances)?) {
                code @ 0..4 => code as usize + 1,
                code => {
                    let more = code / 2 - 1;
                    ((2 + code % 2) << more) as usize + 1 + bits.read(more)? as usize
                }
            };
            let from = at.checked_sub(distance)?;
            if at + length > out.len() {
                return None;
            }
            for i in 0..length {
                out[at + i] = out[from + i];
            }
            at += length;
        }
        if last {
            return (at == out.len()).then_some(());
        }
    }
}

/// Adds what the rows leave out because it can be guessed from the points before.
fn complete(rows: &mut [u8], row: usize, step: usize) -> Option<()> {
    for y in 0..rows.len() / (row + 1) {
        let (above, here) = rows.split_at_mut(y * (row + 1));
        let above = above.get(above.len().wrapping_sub(row)..).unwrap_or(&[]);
        let (kind, here) = here[..=row].split_first_mut()?;
        for x in 0..row {
            let left = if x >= step { here[x - step] } else { 0 };
            let up = above.get(x).copied().unwrap_or(0);
            let guess = match kind {
                0 => 0,
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                4 => {
                    let corner = if x >= step { above.get(x - step) } else { None };
                    let corner = corner.copied().unwrap_or(0);
                    let [a, b, c] = [left, up, corner].map(i32::from);
                    let [to_a, to_b, to_c] = [a, b, c].map(|v| (a + b - c - v).abs());
                    if to_a <= to_b && to_a <= to_c {
                        left
                    } else if to_b <= to_c {
                        up
                    } else {
                        corner
                    }
                }
                _ => return None,
            };
            here[x] = here[x].wrapping_add(guess);
        }
    }
    Some(())
}

/// Writes the points of a picture as `0x00RRGGBB`, on white where it is transparent. `scratch` has
/// the length of [`Info::scratch`], which must not be larger.
pub fn decode(data: &[u8], info: &Info, scratch: &mut [u8], out: &mut [u32]) -> Option<()> {
    decode_with(data, info, scratch, out, |[r, g, b, alpha]| {
        let alpha = u32::from(alpha);
        let mix = |v: u8| (u32::from(v) * alpha + 255 * (255 - alpha) + 127) / 255;
        mix(r) << 16 | mix(g) << 8 | mix(b)
    })
}

/// Like [`decode`], as `0xAARRGGBB`. The colors are not multiplied by their alpha.
pub fn decode_clear(data: &[u8], info: &Info, scratch: &mut [u8], out: &mut [u32]) -> Option<()> {
    let point = |[r, g, b, alpha]: [u8; 4]| u32::from_be_bytes([alpha, r, g, b]);
    decode_with(data, info, scratch, out, point)
}

/// `point` makes a pixel of red, green, blue and alpha.
fn decode_with(
    data: &[u8],
    info: &Info,
    scratch: &mut [u8],
    out: &mut [u32],
    point: impl Fn([u8; 4]) -> u32,
) -> Option<()> {
    let mut palette = [[0, 0, 0, 255]; 256];
    let mut at = START.len();
    while let Some((name, content, next)) = part(data, at) {
        let colors = palette.iter_mut();
        match name {
            b"PLTE" => colors
                .zip(content.as_chunks::<3>().0)
                .for_each(|(color, new)| color[..3].copy_from_slice(new)),
            b"tRNS" if info.palette => colors.zip(content).for_each(|(color, new)| color[3] = *new),
            b"IDAT" => break,
            _ => {}
        }
        at = next;
    }
    let mut bits = Bits {
        data,
        next: at,
        rest: &[],
        window: 0,
        count: 0,
    };
    // Only one way of packing exists.
    bits.read(16)?;
    let scratch = scratch.get_mut(..info.scratch())?;
    inflate(&mut bits, scratch)?;
    let row = info.row();
    complete(scratch, row, (info.channels * info.depth).div_ceil(8))?;

    let rows = scratch.chunks_exact(row + 1);
    for (line, row) in out.chunks_exact_mut(info.width).zip(rows) {
        let value = |index: usize| match info.depth {
            8 => row[1 + index],
            16 => row[1 + index * 2],
            depth => {
                let first = index * depth;
                let byte = row[1 + first / 8];
                byte >> (8 - depth - first % 8) & ((1 << depth) - 1)
            }
        };
        // Makes 255 of the largest value.
        let gray = |index| match info.depth {
            1 => value(index) * 255,
            2 => value(index) * 85,
            4 => value(index) * 17,
            _ => value(index),
        };
        for (x, pixel) in line.iter_mut().enumerate() {
            let at = x * info.channels;
            *pixel = point(match info.channels {
                1 if info.palette => palette[usize::from(value(at))],
                1 => [gray(at), gray(at), gray(at), 255],
                2 => [gray(at), gray(at), gray(at), gray(at + 1)],
                3 => [gray(at), gray(at + 1), gray(at + 2), 255],
                _ => [gray(at), gray(at + 1), gray(at + 2), gray(at + 3)],
            });
        }
    }
    Some(())
}

const SUMS: [u32; 256] = {
    let mut sums = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut sum = i as u32;
        let mut bit = 0;
        while bit < 8 {
            sum = if sum & 1 != 0 {
                0xEDB8_8320 ^ sum >> 1
            } else {
                sum >> 1
            };
            bit += 1;
        }
        sums[i] = sum;
        i += 1;
    }
    sums
};

/// Writes a file. Bytes that do not fit are only counted.
struct Writer<'a> {
    out: &'a mut [u8],
    at: usize,
    window: u32,
    count: u32,
    /// Last byte, and how often it came again.
    last: Option<u8>,
    again: usize,
    sum: [u32; 2],
}

impl Writer<'_> {
    fn bytes(&mut self, bytes: &[u8]) {
        for byte in bytes {
            if let Some(place) = self.out.get_mut(self.at) {
                *place = *byte;
            }
            self.at += 1;
        }
    }

    fn bits(&mut self, value: u32, count: u32) {
        self.window |= value << self.count;
        self.count += count;
        while self.count >= 8 {
            self.bytes(&[self.window as u8]);
            self.window >>= 8;
            self.count -= 8;
        }
    }

    fn symbol(&mut self, symbol: u16) {
        let symbol = u32::from(symbol);
        let (code, length) = match symbol {
            0..144 => (0x30 + symbol, 8),
            144..256 => (0x190 + symbol - 144, 9),
            256..280 => (symbol - 256, 7),
            _ => (0xC0 + symbol - 280, 8),
        };
        self.bits(code.reverse_bits() >> (32 - length), length);
    }

    /// Adds a byte of the picture.
    fn pack(&mut self, byte: u8) {
        self.sum[0] = (self.sum[0] + u32::from(byte)) % 65_521;
        self.sum[1] = (self.sum[1] + self.sum[0]) % 65_521;
        if self.last == Some(byte) && self.again < 258 {
            self.again += 1;
            return;
        }
        self.repeat();
        self.symbol(byte.into());
        self.last = Some(byte);
    }

    fn repeat(&mut self) {
        let times = core::mem::take(&mut self.again);
        if let Some(byte) = self.last.filter(|_| times < 3) {
            (0..times).for_each(|_| self.symbol(byte.into()));
        } else if times > 0 {
            let code = LENGTHS.partition_point(|length| usize::from(length.0) <= times) - 1;
            let (first, more) = LENGTHS[code];
            self.symbol(END + 1 + code as u16);
            self.bits(times as u32 - u32::from(first), more.into());
            // The byte before.
            self.bits(0, 5);
        }
    }

    fn part(&mut self, name: &[u8; 4], write: impl FnOnce(&mut Self)) {
        let start = self.at;
        self.bytes(&[0; 4]);
        self.bytes(name);
        write(self);
        let length = (self.at - start - 8) as u32;
        let mut sum = u32::MAX;
        if let Some(content) = self.out.get_mut(start..self.at) {
            content[..4].copy_from_slice(&length.to_be_bytes());
            for byte in &content[4..] {
                sum = SUMS[usize::from(sum as u8 ^ byte)] ^ sum >> 8;
            }
        }
        self.bytes(&(!sum).to_be_bytes());
    }
}

/// Room that [`encode`] needs at most.
pub const fn largest(width: usize, height: usize) -> usize {
    (width * 3 + 1) * height / 8 * 9 + 256
}

/// Writes a file and returns its length.
pub fn encode(pixels: &[u32], width: usize, out: &mut [u8]) -> Option<usize> {
    let height = pixels.len() / width.max(1);
    let mut writer = Writer {
        out,
        at: 0,
        window: 0,
        count: 0,
        last: None,
        again: 0,
        sum: [1, 0],
    };
    writer.bytes(START);
    writer.part(b"IHDR", |writer| {
        writer.bytes(&(width as u32).to_be_bytes());
        writer.bytes(&(height as u32).to_be_bytes());
        writer.bytes(&[8, 2, 0, 0, 0]);
    });
    writer.part(b"IDAT", |writer| {
        writer.bytes(&[0x78, 0x01]);
        // One block with the codes that everybody knows.
        writer.bits(0b011, 3);
        for (y, row) in pixels.chunks_exact(width).enumerate() {
            // Only the difference to the row above.
            writer.pack(2);
            for (x, pixel) in row.iter().enumerate() {
                let above = if y > 0 {
                    pixels[(y - 1) * width + x]
                } else {
                    0
                };
                for shift in [16, 8, 0] {
                    writer.pack(((pixel >> shift) as u8).wrapping_sub((above >> shift) as u8));
                }
            }
        }
        writer.repeat();
        writer.symbol(END);
        writer.bits(0, (8 - writer.count) % 8);
        let [low, high] = writer.sum;
        writer.bytes(&(high << 16 | low).to_be_bytes());
    });
    writer.part(b"IEND", |_| {});
    (writer.at <= writer.out.len()).then_some(writer.at)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(file: &[u8]) -> Option<(usize, Vec<u32>)> {
        let info = Info::read(file)?;
        let mut pixels = vec![0; info.width * info.height];
        decode(file, &info, &mut vec![0; info.scratch()], &mut pixels)?;
        Some((info.width, pixels))
    }

    #[test]
    fn reads_what_it_writes() {
        let noise = |i: u32| i.wrapping_mul(0x9E37_79B1) >> 8;
        for pixels in [
            vec![0x00FF_FFFF; 700 * 40],
            (0..700 * 40).map(noise).collect::<Vec<_>>(),
            (0..700 * 40).map(|i| i / 900 * 0x0001_0203).collect(),
        ] {
            let mut file = vec![0; largest(700, 40)];
            let length = encode(&pixels, 700, &mut file).unwrap();
            assert_eq!(read(&file[..length]).unwrap(), (700, pixels));
            assert_eq!(read(&file[..length - 30]), None);
        }
        assert_eq!(encode(&[0; 100], 10, &mut [0; 50]), None);
    }

    /// Made with another program: 40 x 30 points, see the formula.
    #[test]
    fn reads_other_files() {
        let color = |x: u32, y: u32| [x * 6, y * 8, (x * y) % 256];
        for file in [
            &include_bytes!("test-rgba.png")[..],
            include_bytes!("test-palette.png"),
        ] {
            let (width, pixels) = read(file).unwrap();
            assert_eq!((width, pixels.len()), (40, 1200));
            for (i, pixel) in pixels.iter().enumerate() {
                let (x, y) = (i as u32 % 40, i as u32 / 40);
                let [r, g, b] = color(x, y);
                let palette = [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0x00FF_FFFF];
                let expected = if file.len() < 400 {
                    palette[((x / 5 + y / 5) % 4) as usize]
                } else {
                    r << 16 | g << 8 | b
                };
                assert_eq!(*pixel, expected, "{x} {y}");
            }
        }
    }
}
