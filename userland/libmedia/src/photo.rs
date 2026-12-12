//! JPEG pictures in full quality, also those that get sharper while they load, and resizing.

use crate::bits::Bits;
use crate::jpeg::{Codes, value};

/// Widest and highest picture.
const MOST: usize = 16_384;
/// Places of the numbers of a block in the order of the file.
const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];
/// Cosines of sixteenths of half a circle, times 2048 and divided by 2.
const COSINES: [i32; 9] = [1024, 1004, 946, 851, 724, 569, 392, 200, 0];

/// One color, or the brightness.
#[derive(Debug, Clone, Copy, Default)]
struct Plane {
    id: u8,
    across: usize,
    down: usize,
    quantizer: usize,
    /// Blocks in a row and in a column, with those that fill up the last unit.
    columns: usize,
    rows: usize,
    /// Those that belong to the picture.
    used: [usize; 2],
    /// Number of its first block.
    start: usize,
}

/// What the beginning of a file tells.
#[derive(Debug, Clone, Copy)]
pub struct Photo {
    /// Size as it is saved. [`Self::turned`] says how it is shown.
    width: usize,
    height: usize,
    planes: [Plane; 3],
    count: usize,
    across: usize,
    down: usize,
    progressive: bool,
    /// How the camera was held, `1..=8`.
    orientation: u8,
    /// Red, green and blue instead of brightness and colors.
    rgb: bool,
}

fn word(data: &[u8], at: usize) -> Option<usize> {
    Some(u16::from_be_bytes(*data.get(at..)?.first_chunk()?).into())
}

/// Marker, content, and where the next part starts.
fn part(data: &[u8], mut at: usize) -> Option<(u8, &[u8], usize)> {
    if *data.get(at)? != 0xFF {
        return None;
    }
    while *data.get(at + 1)? == 0xFF {
        at += 1;
    }
    let end = at + 2 + word(data, at + 2)?;
    Some((data[at + 1], data.get(at + 4..end)?, end))
}

/// Orientation in the notes of the camera.
fn orientation(notes: &[u8]) -> Option<u8> {
    let notes = notes.strip_prefix(b"Exif\0\0")?;
    let little = notes.starts_with(b"II");
    let word = |at: usize| {
        let bytes = *notes.get(at..)?.first_chunk()?;
        Some(usize::from(match little {
            true => u16::from_le_bytes(bytes),
            false => u16::from_be_bytes(bytes),
        }))
    };
    let list = match little {
        true => word(4)? | word(6)? << 16,
        false => word(4)? << 16 | word(6)?,
    };
    let mut entries = (0..word(list)?).map(|i| list + 2 + 12 * i);
    let entry = entries.find(|entry| word(*entry) == Some(0x0112))?;
    let value = word(entry + 8)?;
    (1..=8).contains(&value).then_some(value as u8)
}

impl Photo {
    /// `None` if this is not a picture that can be read.
    pub fn read(data: &[u8]) -> Option<Self> {
        if data.get(..2)? != [0xFF, 0xD8] {
            return None;
        }
        let (mut at, mut turn) = (2, 1);
        loop {
            let (marker, content, next) = part(data, at)?;
            match marker {
                0xE1 => turn = orientation(content).unwrap_or(turn),
                0xC0..=0xC2 => return Self::frame(content, marker == 0xC2, turn),
                // Kinds that are hardly used, or a picture without a size.
                0xC3 | 0xC5..=0xC7 | 0xC9..=0xCF | 0xDA | 0xD9 => return None,
                _ => {}
            }
            at = next;
        }
    }

    fn frame(content: &[u8], progressive: bool, orientation: u8) -> Option<Self> {
        let (height, width) = (word(content, 1)?, word(content, 3)?);
        let count = usize::from(*content.get(5)?);
        let sizes = (1..=MOST).contains(&width) && (1..=MOST).contains(&height);
        if content[0] != 8 || !sizes || !matches!(count, 1 | 3) {
            return None;
        }
        let mut planes = [Plane::default(); 3];
        for (i, plane) in planes[..count].iter_mut().enumerate() {
            let [id, size, quantizer] = *content.get(6 + 3 * i..)?.first_chunk()?;
            (plane.id, plane.quantizer) = (id, usize::from(quantizer & 3));
            (plane.across, plane.down) = (usize::from(size >> 4), usize::from(size & 15));
            if !(1..=4).contains(&plane.across) || !(1..=4).contains(&plane.down) {
                return None;
            }
        }
        if count == 1 {
            (planes[0].across, planes[0].down) = (1, 1);
        }
        let across = planes.iter().map(|plane| plane.across).max()?;
        let down = planes.iter().map(|plane| plane.down).max()?;
        let mut start = 0;
        for plane in &mut planes[..count] {
            plane.columns = width.div_ceil(8 * across) * plane.across;
            plane.rows = height.div_ceil(8 * down) * plane.down;
            plane.used = [
                (width * plane.across).div_ceil(8 * across),
                (height * plane.down).div_ceil(8 * down),
            ];
            plane.start = start;
            start += plane.columns * plane.rows;
        }
        Some(Self {
            width,
            height,
            planes,
            count,
            across,
            down,
            progressive,
            orientation,
            rgb: count == 3 && planes.map(|plane| plane.id) == *b"RGB",
        })
    }

    /// How many numbers [`Self::decode`] needs.
    pub fn numbers(&self) -> usize {
        let blocks = self.planes.iter().map(|plane| plane.columns * plane.rows);
        64 * blocks.sum::<usize>()
    }

    /// Whether width and height change places when it is shown.
    fn turned(&self) -> bool {
        self.orientation > 4
    }

    /// Width and height of the result in `1 / divisor` (1, 2, 4 or 8) of the size.
    pub fn size(&self, divisor: usize) -> (usize, usize) {
        let size = (self.width.div_ceil(divisor), self.height.div_ceil(divisor));
        if self.turned() {
            (size.1, size.0)
        } else {
            size
        }
    }

    /// Largest divisor whose result is at least `width` points wide and `height` points high.
    pub fn divisor(&self, width: usize, height: usize) -> usize {
        let fits = |divisor: &usize| {
            let size = self.size(*divisor);
            size.0 >= width && size.1 >= height
        };
        [8, 4, 2].into_iter().find(fits).unwrap_or(1)
    }

    /// Writes the points as `0x00RRGGBB`. `numbers` are [`Self::numbers`] zeros, and `scratch` has
    /// room for the file. Where the file is damaged, the rest stays as it is.
    pub fn decode(
        &self,
        data: &[u8],
        divisor: usize,
        numbers: &mut [i16],
        scratch: &mut [u8],
        out: &mut [u32],
    ) -> Option<()> {
        let numbers = numbers.get_mut(..self.numbers())?.as_chunks_mut::<64>().0;
        let quantizers = self.read_scans(data, numbers, scratch)?;
        for plane in &self.planes[..self.count] {
            let blocks = &mut numbers[plane.start..][..plane.columns * plane.rows];
            let quantizer = &quantizers[plane.quantizer];
            for block in blocks {
                restore(block, quantizer, self.side(plane, divisor).0);
            }
        }
        self.paint(numbers, divisor, out)
    }

    fn read_scans(
        &self,
        data: &[u8],
        numbers: &mut [[i16; 64]],
        scratch: &mut [u8],
    ) -> Option<[[u16; 64]; 4]> {
        let mut quantizers = [[1; 64]; 4];
        let mut tables = [Codes::NONE; 8];
        let (mut at, mut restart, mut scans) = (2, 0, 0);
        while let Some((marker, content, next)) = part(data, at) {
            at = next;
            match marker {
                0xDB => {
                    let mut rest = content;
                    while let Some((kind, values)) = rest.split_first() {
                        let wide = usize::from(kind >> 4 != 0);
                        let values = values.get(..64 << wide)?;
                        let quantizer = quantizers.get_mut(usize::from(kind & 15))?;
                        for (i, place) in ZIGZAG.iter().enumerate() {
                            quantizer[usize::from(*place)] = match wide {
                                0 => values[i].into(),
                                _ => word(values, 2 * i)? as u16,
                            };
                        }
                        rest = &rest[1 + (64 << wide)..];
                    }
                }
                0xC4 => {
                    let mut rest = content;
                    while let Some((kind, values)) = rest.split_first() {
                        let place = usize::from(kind >> 4 & 1) * 4 + usize::from(kind & 3);
                        let (codes, size) = Codes::parse(values)?;
                        tables[place] = codes;
                        rest = &values[size..];
                    }
                }
                0xDD => restart = word(content, 0)?,
                0xDA => {
                    let mut scan = Scan::new(self, content, &tables)?;
                    scans += 1;
                    at = scan.read(data, at, restart, numbers, scratch);
                }
                0xD9 => break,
                _ => {}
            }
        }
        (scans > 0).then_some(quantizers)
    }

    /// Points of a block in a row, and whether the plane has the size of the result. Where colors are
    /// saved in half the size, smaller pictures still get all of them.
    fn side(&self, plane: &Plane, divisor: usize) -> (usize, bool) {
        let side = 8 / divisor;
        let size = [self.across, self.down];
        if divisor > 1 && size == [2 * plane.across, 2 * plane.down] {
            return (2 * side, true);
        }
        (side, size == [plane.across, plane.down])
    }

    /// Puts the planes together. Each block has its points in its first rows and columns.
    fn paint(&self, numbers: &[[i16; 64]], divisor: usize, out: &mut [u32]) -> Option<()> {
        let sides = self.planes.map(|plane| match plane.across {
            0 => (1, true),
            _ => self.side(&plane, divisor),
        });
        let (width, height) = (self.width.div_ceil(divisor), self.height.div_ceil(divisor));
        let out = out.get_mut(..width * height)?;
        let point = |i: usize, x: usize, y: usize| {
            let (plane, side) = (&self.planes[i], sides[i].0);
            let block = plane.start + y / side * plane.columns + x / side;
            i32::from(numbers[block][y % side * 8 + x % side])
        };
        for y in 0..height {
            // Where a row of a smaller plane is, in 1/256 of a point.
            let place = |at: usize, parts: usize, of: usize, last: usize| {
                let at = ((2 * at + 1) * 128 * parts / of).saturating_sub(128);
                let first = (at / 256).min(last);
                (first, (first + 1).min(last), (at % 256) as i32)
            };
            let rows = self.planes.map(|plane| {
                let last = (height * plane.down).div_ceil(self.down).max(1) - 1;
                place(y, plane.down, self.down, last)
            });
            for x in 0..width {
                let values: [i32; 3] = core::array::from_fn(|i| {
                    if i >= self.count {
                        return 0;
                    }
                    let plane = &self.planes[i];
                    if sides[i].1 {
                        return point(i, x, y);
                    }
                    let last = (width * plane.across).div_ceil(self.across).max(1) - 1;
                    let (left, right, across) = place(x, plane.across, self.across, last);
                    let (above, below, down) = rows[i];
                    let mix = |y| point(i, left, y) * (256 - across) + point(i, right, y) * across;
                    (mix(above) * (256 - down) + mix(below) * down + 32_768) >> 16
                });
                let colors = match self.rgb {
                    true => values.map(|value| value + 128),
                    false => {
                        let [light, blue, red] = values;
                        let light = light + 128;
                        [
                            light + ((red * 359 + 128) >> 8),
                            light - ((blue * 88 + red * 183 + 128) >> 8),
                            light + ((blue * 454 + 128) >> 8),
                        ]
                    }
                };
                let [red, green, blue] = colors.map(|color| color.clamp(0, 255) as u32);
                let (right, below) = (width - 1 - x, height - 1 - y);
                let place = match self.orientation {
                    2 => y * width + right,
                    3 => below * width + right,
                    4 => below * width + x,
                    5 => x * height + y,
                    6 => x * height + below,
                    7 => right * height + below,
                    8 => right * height + y,
                    _ => y * width + x,
                };
                out[place] = red << 16 | green << 8 | blue;
            }
        }
        Some(())
    }
}

/// One way through the picture. Simple files have only one or three.
struct Scan<'a> {
    photo: &'a Photo,
    tables: &'a [Codes; 8],
    /// Numbers of the planes, and their tables.
    planes: [(usize, usize, usize); 3],
    count: usize,
    /// Which numbers of each block it has, and how many bits it leaves to others.
    first: usize,
    last: usize,
    refines: bool,
    shift: u8,
    previous: [i32; 3],
    /// Blocks that have nothing more.
    empty: u32,
}

impl<'a> Scan<'a> {
    fn new(photo: &'a Photo, content: &[u8], tables: &'a [Codes; 8]) -> Option<Self> {
        let count = usize::from(*content.first()?);
        let mut planes = [(0, 0, 0); 3];
        for (i, plane) in planes.get_mut(..count)?.iter_mut().enumerate() {
            let [id, codes] = *content.get(1 + 2 * i..)?.first_chunk()?;
            let known = photo.planes[..photo.count].iter();
            let number = known.into_iter().position(|plane| plane.id == id)?;
            *plane = (number, (codes >> 4 & 3).into(), 4 + usize::from(codes & 3));
        }
        let [first, last, bits] = *content.get(1 + 2 * count..)?.first_chunk()?;
        let (first, last, bits) = match photo.progressive {
            true => (usize::from(first), usize::from(last), bits),
            false => (0, 63, 0),
        };
        let one_kind = !photo.progressive || (first == 0) == (last == 0);
        if count == 0 || first > last || last > 63 || !one_kind || (first > 0 && count > 1) {
            return None;
        }
        Some(Self {
            photo,
            tables,
            planes,
            count,
            first,
            last,
            refines: bits >> 4 != 0,
            shift: bits & 15,
            previous: [0; 3],
            empty: 0,
        })
    }

    /// Returns where the next part of the file starts.
    fn read(
        &mut self,
        data: &[u8],
        mut at: usize,
        restart: usize,
        numbers: &mut [[i16; 64]],
        scratch: &mut [u8],
    ) -> usize {
        let photo = self.photo;
        let single = &photo.planes[self.planes[0].0];
        // A plane alone has no blocks outside of the picture.
        let [columns, rows] = match self.count {
            1 => single.used,
            _ => [
                photo.width.div_ceil(8 * photo.across),
                photo.height.div_ceil(8 * photo.down),
            ],
        };
        let (mut length, mut next) = unstuff(data, at, scratch);
        let mut bits = Bits::new(&scratch[..length]);
        let mut whole = true;
        for unit in 0..columns * rows {
            if restart > 0 && unit > 0 && unit % restart == 0 {
                if !matches!(data.get(next + 1), Some(0xD0..=0xD7)) {
                    break;
                }
                at = next + 2;
                (length, next) = unstuff(data, at, scratch);
                bits = Bits::new(&scratch[..length]);
                (self.previous, self.empty, whole) = ([0; 3], 0, true);
            }
            // Damage reaches only to the next restart.
            if !whole {
                continue;
            }
            let (x, y) = (unit % columns, unit / columns);
            for i in 0..self.count {
                let plane = &photo.planes[self.planes[i].0];
                let (across, down) = match self.count {
                    1 => (1, 1),
                    _ => (plane.across, plane.down),
                };
                for part in 0..across * down {
                    let (x, y) = (x * across + part % across, y * down + part / across);
                    let block = &mut numbers[plane.start + y * plane.columns + x];
                    whole &= self.block(&mut bits, i, block).is_some();
                }
            }
            whole &= !bits.is_past_end();
        }
        // Restarts that were not needed.
        while matches!(data.get(next + 1), Some(0xD0..=0xD7)) {
            next = unstuff(data, next + 2, scratch).1;
        }
        next
    }

    fn block(&mut self, bits: &mut Bits, plane: usize, block: &mut [i16; 64]) -> Option<()> {
        let (_, brightness, rest) = self.planes[plane];
        if self.first == 0 {
            if self.refines {
                block[0] |= i16::from(bits.flag()) << self.shift;
                return Some(());
            }
            let size = self.tables[brightness].read(bits)?;
            let sum = self.previous[plane].wrapping_add(value(bits, size));
            self.previous[plane] = sum;
            block[0] = (sum << self.shift) as i16;
        }
        if self.last == 0 {
            return Some(());
        }
        let codes = &self.tables[rest];
        if self.refines {
            return self.refine(bits, codes, block);
        }
        if self.empty > 0 {
            self.empty -= 1;
            return Some(());
        }
        let mut place = self.first.max(1);
        while place <= self.last {
            let symbol = codes.read(bits)?;
            let (zeros, size) = (symbol >> 4, symbol & 15);
            if size == 0 {
                if zeros == 15 {
                    place += 16;
                    continue;
                }
                self.empty = run(bits, zeros) - 1;
                break;
            }
            place += usize::from(zeros);
            let number = (value(bits, size) << self.shift) as i16;
            *block.get_mut(usize::from(*ZIGZAG.get(place)?))? = number;
            place += 1;
        }
        Some(())
    }

    /// Adds one more bit to numbers that are known, and finds new ones.
    fn refine(&mut self, bits: &mut Bits, codes: &Codes, block: &mut [i16; 64]) -> Option<()> {
        let one = 1_i16 << self.shift.min(13);
        let more = |bits: &mut Bits, number: &mut i16| {
            if bits.flag() && *number & one == 0 {
                *number += if *number < 0 { -one } else { one };
            }
        };
        let mut place = self.first;
        if self.empty == 0 {
            while place <= self.last {
                let symbol = codes.read(bits)?;
                let (mut zeros, size) = (symbol >> 4, symbol & 15);
                let mut new = 0;
                if size != 0 {
                    new = if bits.flag() { one } else { -one };
                } else if zeros < 15 {
                    self.empty = run(bits, zeros);
                    break;
                }
                while place <= self.last {
                    let number = &mut block[usize::from(ZIGZAG[place])];
                    place += 1;
                    if *number != 0 {
                        more(bits, number);
                    } else if zeros == 0 {
                        *number = new;
                        break;
                    } else {
                        zeros -= 1;
                    }
                }
            }
        }
        if self.empty > 0 {
            for place in place..=self.last {
                let number = &mut block[usize::from(ZIGZAG[place])];
                if *number != 0 {
                    more(bits, number);
                }
            }
            self.empty -= 1;
        }
        Some(())
    }
}

/// How many blocks end here, with this one.
fn run(bits: &mut Bits, size: u8) -> u32 {
    match size {
        0 => 1,
        size => (1 << size) + bits.read(size.into()),
    }
}

/// Copies the bits up to the next marker. Returns their length, and where the marker is.
fn unstuff(data: &[u8], mut at: usize, out: &mut [u8]) -> (usize, usize) {
    let mut len = 0;
    while let (Some(byte), Some(place)) = (data.get(at), out.get_mut(len)) {
        if *byte == 0xFF {
            match data.get(at + 1) {
                Some(0) => at += 1,
                Some(0xFF) => {
                    at += 1;
                    continue;
                }
                _ => break,
            }
        }
        (*place, at, len) = (*byte, at + 1, len + 1);
    }
    (len, at)
}

/// Makes `side` x `side` points (1, 2, 4 or 8) around 0 from the waves of a block.
fn restore(block: &mut [i16; 64], quantizer: &[u16; 64], side: usize) {
    // Wave `k` at point `n`, times 2048.
    let wave = |k: usize, n: usize| {
        if k == 0 {
            return 724;
        }
        let angle = (2 * n + 1) * k * (8 / side) % 32;
        let angle = angle.min(32 - angle);
        match angle {
            0..=8 => COSINES[angle],
            _ => -COSINES[16 - angle],
        }
    };
    let waves: [[i32; 8]; 8] = core::array::from_fn(|n| core::array::from_fn(|k| wave(k, n)));
    let limit = |number: i32, most: i32| number.clamp(-most, most);
    if block[1..].iter().all(|number| *number == 0) {
        let all = limit(i32::from(block[0]) * i32::from(quantizer[0]), 16_384);
        block.fill(((all + 4) >> 3).clamp(-512, 511) as i16);
        return;
    }
    let mut half = [[0; 8]; 8];
    for k in 0..side {
        let mut column = [0; 8];
        for (v, number) in column[..side].iter_mut().enumerate() {
            let place = v * 8 + k;
            *number = limit(
                i32::from(block[place]) * i32::from(quantizer[place]),
                16_384,
            );
        }
        if column == [0; 8] {
            continue;
        }
        for (row, waves) in half[..side].iter_mut().zip(&waves) {
            let sum: i32 = column.iter().zip(waves).map(|(a, b)| a * b).sum();
            row[k] = limit((sum + 128) >> 8, 32_767);
        }
    }
    for (y, row) in half[..side].iter().enumerate() {
        for x in 0..side {
            let sum: i32 = (0..side).map(|k| row[k] * waves[x][k]).sum();
            block[y * 8 + x] = ((sum + 8192) >> 14).clamp(-512, 511) as i16;
        }
    }
}

/// Fills `out`, which is `width` points wide, with the middle of a picture, smaller or larger and
/// always smooth.
pub fn fill(picture: &[u32], size: (usize, usize), out: &mut [u32], width: usize) {
    let height = out.len() / width.max(1);
    if width == 0 || height == 0 || size.0 == 0 || size.1 == 0 {
        return;
    }
    // Points of the picture for each new one, in 1/4096.
    let step = (size.0 * 4096 / width).min(size.1 * 4096 / height).max(1);
    let origin = [
        (size.0 * 4096).saturating_sub(step * width) / 2,
        (size.1 * 4096).saturating_sub(step * height) / 2,
    ];
    let reach = step.max(4096);
    // Points around a place, and how much of each is seen, up to 256.
    let parts = |i: usize, origin: usize, most: usize| {
        let middle = origin + i * step + step / 2;
        let from = middle as isize - reach as isize / 2;
        let to = from + reach as isize;
        (from.div_euclid(4096)..(to + 4095).div_euclid(4096)).map(move |place| {
            let seen = to.min(place * 4096 + 4096) - from.max(place * 4096);
            let place = place.clamp(0, most as isize - 1) as usize;
            (place, (seen * 256 / reach as isize) as u32)
        })
    };
    for (y, row) in out.chunks_exact_mut(width).enumerate() {
        for (x, pixel) in row.iter_mut().enumerate() {
            let mut sums = [32_768_u32; 3];
            let mut total = 0;
            for (from_y, high) in parts(y, origin[1], size.1) {
                let row = &picture[from_y * size.0..][..size.0];
                for (from_x, wide) in parts(x, origin[0], size.0) {
                    let weight = high * wide;
                    total += weight;
                    for (sum, shift) in sums.iter_mut().zip([0, 8, 16]) {
                        *sum += (row[from_x] >> shift & 255) * weight;
                    }
                }
            }
            let total = total.max(1);
            let color = |i: usize| (sums[i] / total).min(255) << (8 * i);
            *pixel = color(0) | color(1) | color(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::png;

    fn png(data: &[u8]) -> (Vec<u32>, (usize, usize)) {
        let info = png::Info::read(data).unwrap();
        let mut out = vec![0; info.width * info.height];
        png::decode(data, &info, &mut vec![0; info.scratch()], &mut out).unwrap();
        (out, (info.width, info.height))
    }

    fn photo(data: &[u8], divisor: usize) -> (Vec<u32>, (usize, usize)) {
        let photo = Photo::read(data).unwrap();
        let size = photo.size(divisor);
        let mut out = vec![0; size.0 * size.1];
        let mut numbers = vec![0; photo.numbers()];
        let mut scratch = vec![0; data.len()];
        photo
            .decode(data, divisor, &mut numbers, &mut scratch, &mut out)
            .unwrap();
        (out, size)
    }

    /// Average and largest difference of the colors.
    fn difference(a: &[u32], b: &[u32]) -> (f64, u32) {
        assert_eq!(a.len(), b.len());
        let colors = a.iter().zip(b).flat_map(|(a, b)| {
            [0, 8, 16].map(|shift| (a >> shift & 255).abs_diff(b >> shift & 255))
        });
        let (mut sum, mut most) = (0, 0);
        colors.for_each(|d| (sum, most) = (sum + u64::from(d), most.max(d)));
        (sum as f64 / (3 * a.len()) as f64, most)
    }

    #[test]
    fn photos_look_like_the_original() {
        let (original, size) = png(include_bytes!("test-photo.png"));
        for file in [
            &include_bytes!("test-photo.jpg")[..],
            include_bytes!("test-progressive.jpg"),
        ] {
            let (found, found_size) = photo(file, 1);
            assert_eq!(found_size, size);
            let (average, most) = difference(&original, &found);
            assert!(average < 2.5 && most < 70, "{average} {most}");
            // Smaller ones are the same picture.
            for divisor in [2, 4, 8] {
                let (small, small_size) = photo(file, divisor);
                // Without the last row and column, which reach over the edge.
                let places =
                    (0..small_size.1 - 1).flat_map(|y| (0..small_size.0 - 1).map(move |x| (x, y)));
                let expected = places.clone().map(|(x, y)| {
                    let points = (0..divisor * divisor).map(|i| {
                        let row = (y * divisor + i / divisor) * size.0;
                        original[row + x * divisor + i % divisor]
                    });
                    let sums = points.fold([0; 3], |sums, point| {
                        core::array::from_fn(|i| sums[i] + (point >> (8 * i) & 255))
                    });
                    let all = (divisor * divisor) as u32;
                    sums[0] / all | (sums[1] / all) << 8 | (sums[2] / all) << 16
                });
                let found = places.clone().map(|(x, y)| small[y * small_size.0 + x]);
                let [expected, found] = [expected.collect::<Vec<_>>(), found.collect()];
                let gray = |points: &[u32]| -> Vec<u32> {
                    let light =
                        |p: &u32| (p >> 16 & 255) * 77 + (p >> 8 & 255) * 150 + (p & 255) * 29;
                    points.iter().map(|p| light(p) >> 8).collect()
                };
                let (average, _) = difference(&expected, &found);
                let (_, most) = difference(&gray(&expected), &gray(&found));
                println!("{divisor}: {average} {most}");
                // Colors are saved in half the size, so only the brightness is exact.
                assert!(average < 5.0 && most < 12, "{divisor}: {average} {most}");
            }
        }
    }

    #[test]
    fn turned_photos_are_upright() {
        let mut file = include_bytes!("test-photo.jpg").to_vec();
        let notes = b"\xFF\xE1\0\x22Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
        file.splice(2..2, notes.iter().copied());
        let (upright, size) = photo(&file, 1);
        let (lying, (width, height)) = photo(include_bytes!("test-photo.jpg"), 1);
        assert_eq!(size, (height, width));
        for (x, y) in [(0, 0), (5, 3), (width - 1, height - 1)] {
            assert_eq!(upright[x * height + height - 1 - y], lying[y * width + x]);
        }
    }

    #[test]
    fn damaged_files_do_no_harm() {
        let file = include_bytes!("test-progressive.jpg");
        for end in (0..file.len()).step_by(97) {
            let mut part = file[..end].to_vec();
            if let Some(byte) = part.get_mut(end * 2 / 3) {
                *byte ^= 0x55;
            }
            let Some(photo) = Photo::read(&part) else {
                continue;
            };
            if photo.numbers() > 1 << 20 {
                continue;
            }
            let size = photo.size(1);
            let mut out = vec![0; size.0 * size.1];
            let mut scratch = vec![0; part.len()];
            photo.decode(
                &part,
                1,
                &mut vec![0; photo.numbers()],
                &mut scratch,
                &mut out,
            );
        }
    }

    #[test]
    fn filling_keeps_colors() {
        let picture = [0x00FF_FFFF; 30];
        let mut out = [0; 14];
        fill(&picture, (6, 5), &mut out, 7);
        assert_eq!(out, [0x00FF_FFFF; 14]);
        // A larger one has steps between black and white.
        let mut out = [0; 8];
        fill(&[0, 0x00FF_FFFF], (2, 1), &mut out[..8], 8);
        assert!(out.windows(2).all(|two| two[0] <= two[1]));
        assert!(out[4] & 255 > 100 && out[4] & 255 < 255);
    }
}
