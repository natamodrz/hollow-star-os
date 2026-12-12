//! Small versions of JPEG pictures.
//!
//! Cameras and music shops save blocks of 8x8 points. This reads only the part of each block that
//! makes up 2x2 points, or one point for large pictures.

use crate::bits::Bits;

/// Widest and highest result.
pub const MAX_SIDE: usize = 512;

#[derive(Clone, Copy)]
pub(crate) struct Codes {
    /// For each length: first code behind those of this length (left-aligned), and the distance
    /// from a code to its place in `symbols`.
    ends: [u32; 17],
    offsets: [i32; 17],
    symbols: [u8; 256],
}

impl Codes {
    pub(crate) const NONE: Self = Self {
        ends: [0; 17],
        offsets: [0; 17],
        symbols: [0; 256],
    };

    pub(crate) fn parse(data: &[u8]) -> Option<(Self, usize)> {
        let counts = data.get(..16)?;
        let total = counts.iter().map(|count| usize::from(*count)).sum();
        let mut codes = Self::NONE;
        let symbols = data.get(16..16 + total)?;
        codes.symbols.get_mut(..total)?.copy_from_slice(symbols);
        let (mut code, mut place) = (0_u32, 0);
        for length in 1..=16 {
            let count = u32::from(counts[length - 1]);
            codes.offsets[length] = place - code as i32;
            code += count;
            place += count as i32;
            codes.ends[length] = code << (16 - length);
            code <<= 1;
        }
        Some((codes, 16 + total))
    }

    pub(crate) fn read(&self, bits: &mut Bits) -> Option<u8> {
        let window = bits.peek() >> 16;
        let length = (1..=16).find(|length| window < self.ends[*length])?;
        bits.skip(length);
        let place = (window >> (16 - length)) as i32 + self.offsets[length];
        self.symbols.get(place as usize).copied()
    }
}

/// Number of `size` bits, where the lower half of all values is negative.
pub(crate) fn value(bits: &mut Bits, size: u8) -> i32 {
    if size == 0 {
        return 0;
    }
    let size = u32::from(size.min(16));
    let value = bits.read(size) as i32;
    if value < 1 << (size - 1) {
        value - (1 << size) + 1
    } else {
        value
    }
}

#[derive(Clone, Copy, Default)]
struct Component {
    id: u8,
    across: usize,
    down: usize,
    quantizer: usize,
    dc: usize,
    ac: usize,
    previous: i32,
}

/// Draws a smaller picture of at most [`MAX_SIDE`] x [`MAX_SIDE`] points and returns its size.
/// `scratch` must have room for the compressed picture.
pub fn decode(data: &[u8], scratch: &mut [u8], out: &mut [u32]) -> Option<(usize, usize)> {
    let mut quantizers = [[0_i32; 3]; 4];
    let mut tables = [Codes::NONE; 8];
    let mut components = [Component::default(); 3];
    let (mut count, mut width, mut height, mut restart) = (0, 0, 0, 0);
    if data.get(..2)? != [0xFF, 0xD8] {
        return None;
    }
    let mut at = 2;
    loop {
        let marker = *data.get(at + 1)?;
        let word = |at: usize| {
            Some(usize::from(u16::from_be_bytes(
                *data.get(at..)?.first_chunk()?,
            )))
        };
        let end = at + 2 + word(at + 2)?;
        let part = data.get(at + 4..end)?;
        match marker {
            0xDB => {
                let mut rest = part;
                while let Some((kind, values)) = rest.split_first() {
                    // The first three values in zigzag order belong to the lowest frequencies.
                    let wide = kind >> 4 != 0;
                    let size = if wide { 128 } else { 64 };
                    let values = values.get(..size)?;
                    let quantizer = quantizers.get_mut(usize::from(kind & 15))?;
                    for (i, place) in quantizer.iter_mut().enumerate() {
                        *place = match wide {
                            true => i32::from(values[2 * i]) << 8 | i32::from(values[2 * i + 1]),
                            false => values[i].into(),
                        };
                    }
                    rest = &rest[1 + size..];
                }
            }
            0xC4 => {
                let mut rest = part;
                while let Some((kind, values)) = rest.split_first() {
                    let place = usize::from(kind >> 4 & 1) * 4 + usize::from(kind & 3);
                    let (codes, size) = Codes::parse(values)?;
                    tables[place] = codes;
                    rest = &values[size..];
                }
            }
            0xC0 | 0xC1 => {
                (height, width) = (word(at + 5)?, word(at + 7)?);
                count = usize::from(*part.get(5)?);
                if !matches!(count, 1 | 3) || width == 0 || height == 0 {
                    return None;
                }
                for (i, component) in components[..count].iter_mut().enumerate() {
                    let [id, size, quantizer] = *part.get(6 + 3 * i..)?.first_chunk()?;
                    component.id = id;
                    component.across = usize::from(size >> 4);
                    component.down = usize::from(size & 15);
                    component.quantizer = usize::from(quantizer & 3);
                    if !matches!(size >> 4, 1 | 2) || !matches!(size & 15, 1 | 2) {
                        return None;
                    }
                }
                if count == 1 {
                    (components[0].across, components[0].down) = (1, 1);
                }
            }
            // Other kinds, for example those that get sharper while they load.
            0xC2..=0xCF => return None,
            0xDD => restart = word(at + 4)?,
            0xDA => {
                if usize::from(*part.first()?) != count || count == 0 {
                    return None;
                }
                for i in 0..count {
                    let [id, codes] = *part.get(1 + 2 * i..)?.first_chunk()?;
                    let component = components[..count].iter_mut().find(|c| c.id == id)?;
                    component.dc = usize::from(codes >> 4 & 3);
                    component.ac = 4 + usize::from(codes & 3);
                }
                at = end;
                break;
            }
            _ => {}
        }
        at = end;
    }

    // Two points for each block, or one.
    let points = match width.max(height) {
        0..=2048 => 2,
        2049..=4096 => 1,
        _ => return None,
    };
    let (small_width, small_height) = ((width * points).div_ceil(8), (height * points).div_ceil(8));
    let out = out.get_mut(..small_width * small_height)?;
    let across = components.iter().map(|c| c.across).max()?;
    let down = components.iter().map(|c| c.down).max()?;
    let unit = [across, down].map(|blocks| blocks * points);
    let columns = width.div_ceil(across * 8);
    let rows = height.div_ceil(down * 8);

    let mut data = data.get(at..)?;
    let mut length = unstuff(&mut data, scratch)?;
    let mut bits = Bits::new(&scratch[..length]);
    for number in 0..columns * rows {
        if restart > 0 && number > 0 && number % restart == 0 {
            length = unstuff(&mut data, scratch)?;
            bits = Bits::new(&scratch[..length]);
            components.iter_mut().for_each(|c| c.previous = 0);
        }
        let mut colors = [[[0_i32; 4]; 4]; 3];
        for (component, color) in components[..count].iter_mut().zip(&mut colors) {
            for block in 0..component.across * component.down {
                let (x, y) = (block % component.across, block / component.across);
                let quantizer = &quantizers[component.quantizer];
                let found = read_block(&mut bits, component, &tables, quantizer)?;
                if points == 1 {
                    color[y][x] = found[0] / 8;
                    continue;
                }
                let [all, right, below] = found;
                for (i, signs) in [(1, 1), (-1, 1), (1, -1), (-1, -1)].into_iter().enumerate() {
                    let sum = all + (signs.0 * right + signs.1 * below) * 9 / 10;
                    color[2 * y + i / 2][2 * x + i % 2] = sum / 8;
                }
            }
        }
        if bits.is_past_end() {
            return None;
        }
        let (left, top) = (number % columns * unit[0], number / columns * unit[1]);
        for y in top..(top + unit[1]).min(small_height) {
            for x in left..(left + unit[0]).min(small_width) {
                let [light, blue, red] = core::array::from_fn(|i| {
                    let component = &components[i.min(count - 1)];
                    let row = &colors[i][(y - top) * component.down / down];
                    row[(x - left) * component.across / across]
                });
                let light = light + 128;
                let red_part = light + ((red * 359) >> 8);
                let green_part = light - ((blue * 88 + red * 183) >> 8);
                let blue_part = light + ((blue * 454) >> 8);
                let [r, g, b] =
                    [red_part, green_part, blue_part].map(|part| part.clamp(0, 255) as u32);
                out[y * small_width + x] = r << 16 | g << 8 | b;
            }
        }
    }
    Some((small_width, small_height))
}

/// Copies the bits up to the next marker. Returns their length.
fn unstuff(data: &mut &[u8], out: &mut [u8]) -> Option<usize> {
    let (mut at, mut len) = (0, 0);
    while let Some(byte) = data.get(at) {
        at += 1;
        if *byte == 0xFF {
            let next = data.get(at).copied().unwrap_or(0xD9);
            at += 1;
            if next == 0xFF {
                at -= 1;
                continue;
            }
            if next != 0 {
                break;
            }
        }
        *out.get_mut(len)? = *byte;
        len += 1;
    }
    *data = data.get(at..).unwrap_or(&[]);
    Some(len)
}

/// Brightness of a block and how it changes to the right and down.
fn read_block(
    bits: &mut Bits,
    component: &mut Component,
    tables: &[Codes; 8],
    quantizer: &[i32; 3],
) -> Option<[i32; 3]> {
    let size = tables[component.dc].read(bits)?;
    component.previous = component.previous.wrapping_add(value(bits, size));
    let mut found = [component.previous, 0, 0];
    let mut place = 1;
    while place < 64 {
        let symbol = tables[component.ac].read(bits)?;
        let (zeros, size) = (usize::from(symbol >> 4), symbol & 15);
        if size == 0 {
            if zeros < 15 {
                break;
            }
            place += 16;
            continue;
        }
        place += zeros;
        let value = value(bits, size);
        if let Some(found) = found.get_mut(place) {
            *found = value;
        }
        place += 1;
    }
    Some(core::array::from_fn(|i| {
        found[i].clamp(-32768, 32767) * quantizer[i].min(2048)
    }))
}

/// Makes a smooth square picture of `size` x `size` points from the middle of a larger one.
pub fn shrink(picture: &[u32], (width, height): (usize, usize), out: &mut [u32], size: usize) {
    let side = width.min(height);
    let origin = [(width - side) / 2, (height - side) / 2];
    // All places are in 1/256 of a point.
    let step = side * 256 / size;
    let parts = |i: usize| {
        let (from, to) = (i * step, ((i + 1) * step).max(i * step + 1));
        (from / 256..to.div_ceil(256)).map(move |place| {
            let start = from.max(place * 256);
            (place, (to.min(place * 256 + 256) - start) as u32)
        })
    };
    for (i, pixel) in out[..size * size].iter_mut().enumerate() {
        let mut sums = [0_u32; 4];
        for (y, high) in parts(i / size) {
            let row = &picture[(y + origin[1]) * width + origin[0]..];
            for (x, wide) in parts(i % size) {
                // At most 2^16 for each point.
                let weight = (high * wide).div_ceil(16);
                for (sum, shift) in sums.iter_mut().zip([0, 8, 16]) {
                    *sum += (row[x.min(side - 1)] >> shift & 255) * weight;
                }
                sums[3] += weight;
            }
        }
        let total = sums[3].max(1);
        *pixel = (0..3).map(|c| (sums[c] / total) << (8 * c)).sum();
    }
}
