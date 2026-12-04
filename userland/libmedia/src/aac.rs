//! Decoder for AAC-LC, the usual kind of AAC.

use crate::bits::Bits;
use crate::codes::{BOOKS, SCALE};
use crate::tables::{
    KAISER_LONG, KAISER_SHORT, POWERS, REFLECTIONS_3, REFLECTIONS_4, ROOTS, SINE_LONG, SINE_SHORT,
};
use crate::transform::{cosine, scale};

/// Samples of each channel in a frame.
pub const FRAME: usize = 1024;
/// Frequencies have this many bits behind the point.
const POINT: i32 = 2;
/// Loudest frequency that leaves room for the transform.
const LIMIT: i64 = 1 << 29;
const SHORT: usize = 128;

// Sections with a special meaning instead of a codebook.
const NO_VALUES: u8 = 0;
const NOISE: u8 = 13;
const OPPOSITE: u8 = 14;
const SAME: u8 = 15;

// Window sequences.
const START: u32 = 1;
const EIGHT_SHORT: u32 = 2;
const STOP: u32 = 3;

const MAX_ORDER: usize = 12;
const MAX_BANDS: usize = 51;
const BANDS_LONG_44: [u16; 50] = [
    0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40, 48, 56, 64, 72, 80, 88, 96, 108, 120, 132, 144, 160,
    176, 196, 216, 240, 264, 292, 320, 352, 384, 416, 448, 480, 512, 544, 576, 608, 640, 672, 704,
    736, 768, 800, 832, 864, 896, 928, 1024,
];
const BANDS_LONG_32: [u16; 52] = [
    0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40, 48, 56, 64, 72, 80, 88, 96, 108, 120, 132, 144, 160,
    176, 196, 216, 240, 264, 292, 320, 352, 384, 416, 448, 480, 512, 544, 576, 608, 640, 672, 704,
    736, 768, 800, 832, 864, 896, 928, 960, 992, 1024,
];
const BANDS_SHORT: [u16; 15] = [0, 4, 8, 12, 16, 20, 28, 36, 44, 56, 68, 80, 96, 112, 128];

#[derive(Debug, PartialEq, Eq)]
pub struct Unsupported;

type Result<T> = core::result::Result<T, Unsupported>;

/// What the header of a file says about the sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    pub rate: u32,
    pub channels: u8,
    /// Number of the rate in the standard.
    index: u8,
}

impl Config {
    /// Reads an `AudioSpecificConfig`.
    pub fn parse(data: &[u8]) -> Result<Self> {
        const RATES: [u32; 3] = [48000, 44100, 32000];
        const LOW_COMPLEXITY: u32 = 2;
        let mut bits = Bits::new(data);
        let kind = bits.read(5);
        let index = bits.read(4) as u8;
        let channels = bits.read(4) as u8;
        let short_frames = bits.flag();
        match RATES.get(usize::from(index).wrapping_sub(3)) {
            Some(rate) if kind == LOW_COMPLEXITY && matches!(channels, 1 | 2) && !short_frames => {
                Ok(Self {
                    rate: *rate,
                    channels,
                    index,
                })
            }
            _ => Err(Unsupported),
        }
    }

    fn bands(&self, short: bool) -> &'static [u16] {
        match (short, self.index) {
            (true, _) => &BANDS_SHORT,
            (false, 5) => &BANDS_LONG_32,
            (false, _) => &BANDS_LONG_44,
        }
    }

    /// Bands that noise shaping may change.
    fn shaped_bands(&self, short: bool) -> usize {
        match (short, self.index) {
            (true, _) => 14,
            (false, 3) => 40,
            (false, 4) => 42,
            (false, _) => 51,
        }
    }
}

/// How the frequencies of a channel are divided.
#[derive(Clone, Copy)]
struct Layout {
    sequence: u32,
    kaiser: bool,
    bands: usize,
    groups: usize,
    /// Windows in each group.
    sizes: [u8; 8],
}

impl Layout {
    const EMPTY: Self = Self {
        sequence: 0,
        kaiser: false,
        bands: 0,
        groups: 1,
        sizes: [1; 8],
    };

    fn parse(bits: &mut Bits) -> Result<Self> {
        let mut layout = Self::EMPTY;
        bits.skip(1);
        layout.sequence = bits.read(2);
        layout.kaiser = bits.flag();
        if layout.sequence == EIGHT_SHORT {
            layout.bands = bits.read(4) as usize;
            for _ in 1..8 {
                if bits.flag() {
                    layout.sizes[layout.groups - 1] += 1;
                } else {
                    layout.groups += 1;
                }
            }
        } else {
            layout.bands = bits.read(6) as usize;
            // Prediction belongs to another kind of AAC.
            if bits.flag() {
                return Err(Unsupported);
            }
        }
        Ok(layout)
    }

    fn is_short(&self) -> bool {
        self.sequence == EIGHT_SHORT
    }

    /// Calls `visit` with the number of each band and the places of its frequencies in each window.
    fn each_band(&self, config: &Config, mut visit: impl FnMut(usize, usize, usize, usize)) {
        let edges = config.bands(self.is_short());
        let mut window = 0;
        for group in 0..self.groups {
            for (band, edge) in edges.windows(2).take(self.bands).enumerate() {
                for i in 0..usize::from(self.sizes[group]) {
                    let start = (window + i) * SHORT;
                    let [from, to] = [edge[0], edge[1]].map(|edge| start + usize::from(edge));
                    visit(group * MAX_BANDS + band, i, from, to);
                }
            }
            window += usize::from(self.sizes[group]);
        }
    }
}

const ALL_BANDS: usize = 8 * MAX_BANDS;

struct Channel {
    layout: Layout,
    books: [u8; ALL_BANDS],
    /// Loudness of each band. For [`SAME`] and [`OPPOSITE`]: difference between the sides.
    factors: [i16; ALL_BANDS],
    shaping: Shaping,
    frequencies: [i32; FRAME],
    /// Second half of the previous frame.
    rest: [i32; FRAME],
    had_kaiser: bool,
}

impl Channel {
    const NEW: Self = Self {
        layout: Layout::EMPTY,
        books: [0; ALL_BANDS],
        factors: [0; ALL_BANDS],
        shaping: Shaping::NONE,
        frequencies: [0; FRAME],
        rest: [0; FRAME],
        had_kaiser: false,
    };

    /// Reads the part of a frame that belongs to this channel.
    fn read(
        &mut self,
        bits: &mut Bits,
        config: &Config,
        layout: Option<Layout>,
        seed: &mut u32,
    ) -> Result<()> {
        let loudness = bits.read(8) as i16;
        self.layout = match layout {
            Some(layout) => layout,
            None => Layout::parse(bits)?,
        };
        if self.layout.bands >= config.bands(self.layout.is_short()).len() {
            return Err(Unsupported);
        }
        self.read_books(bits)?;
        self.read_factors(bits, loudness)?;

        let mut pulses = [(0, 0); 4];
        if bits.flag() {
            if self.layout.is_short() {
                return Err(Unsupported);
            }
            let count = bits.read(2) as usize + 1;
            let band = bits.read(6) as usize;
            let edges = config.bands(false);
            let mut place = usize::from(*edges.get(band).ok_or(Unsupported)?);
            for pulse in &mut pulses[..count] {
                place += bits.read(5) as usize;
                *pulse = (place, bits.read(4) as i32);
            }
        }
        self.shaping = Shaping::NONE;
        if bits.flag() {
            self.shaping.read(bits, &self.layout)?;
        }
        if bits.flag() {
            return Err(Unsupported); // gain control
        }

        self.frequencies = [0; FRAME];
        let (books, frequencies) = (&self.books, &mut self.frequencies);
        self.layout.each_band(config, |band, _, from, to| {
            let book = books[band];
            if (1..=11).contains(&book) {
                read_band(bits, book, &mut frequencies[from..to]);
            }
        });
        for (place, height) in pulses {
            if let Some(value) = frequencies.get_mut(place).filter(|_| height > 0) {
                *value += if *value > 0 { height } else { -height };
            }
        }

        let factors = &self.factors;
        self.layout.each_band(config, |band, _, from, to| {
            let values = &mut frequencies[from..to];
            match books[band] {
                NOISE => noise(values, factors[band], seed),
                NO_VALUES | OPPOSITE | SAME => {}
                _ => amplify(values, factors[band]),
            }
        });
        if bits.is_past_end() {
            return Err(Unsupported);
        }
        Ok(())
    }

    fn read_books(&mut self, bits: &mut Bits) -> Result<()> {
        let length = if self.layout.is_short() { 3 } else { 5 };
        let longest = (1 << length) - 1;
        for group in 0..self.layout.groups {
            let mut band = 0;
            while band < self.layout.bands {
                let book = bits.read(4) as u8;
                let mut count = 0;
                loop {
                    let more = bits.read(length) as usize;
                    count += more;
                    if more != longest {
                        break;
                    }
                    if bits.is_past_end() {
                        return Err(Unsupported);
                    }
                }
                if book == 12 || count == 0 || band + count > self.layout.bands {
                    return Err(Unsupported);
                }
                self.books[group * MAX_BANDS + band..][..count].fill(book);
                band += count;
            }
        }
        Ok(())
    }

    fn read_factors(&mut self, bits: &mut Bits, loudness: i16) -> Result<()> {
        let mut factor = loudness;
        let mut side = 0;
        let mut noise = loudness - 90;
        let mut first_noise = true;
        for group in 0..self.layout.groups {
            for band in group * MAX_BANDS..group * MAX_BANDS + self.layout.bands {
                let mut change = || bits.symbol(&SCALE) as i16 - 60;
                self.factors[band] = match self.books[band] {
                    NO_VALUES => 0,
                    SAME | OPPOSITE => {
                        side += change();
                        side
                    }
                    NOISE if first_noise => {
                        first_noise = false;
                        noise += bits.read(9) as i16 - 256;
                        noise
                    }
                    NOISE => {
                        noise += change();
                        noise
                    }
                    _ => {
                        factor += change();
                        if !(0..256).contains(&factor) {
                            return Err(Unsupported);
                        }
                        factor
                    }
                };
            }
        }
        Ok(())
    }

    /// Gives noise the shape that the encoder wanted.
    fn shape(&mut self, config: &Config) {
        let short = self.layout.is_short();
        let edges = config.bands(short);
        let bands = self.layout.bands.min(config.shaped_bands(short));
        for (window, filters) in self.shaping.filters.iter().enumerate() {
            let mut top = edges.len() - 1;
            for filter in filters {
                let bottom = top.saturating_sub(filter.bands);
                let [from, to] = [bottom, top].map(|band| usize::from(edges[band.min(bands)]));
                top = bottom;
                if filter.order > 0 && from < to {
                    let values = &mut self.frequencies[window * SHORT..][from..to];
                    filter.run(values);
                }
            }
        }
    }

    /// Writes the samples of this channel to each `step`th place.
    fn play(&mut self, config: &Config, out: &mut [i16], step: usize) {
        self.shape(config);
        let mut mixed = [0; 2 * FRAME];
        let (old, new) = (self.had_kaiser, self.layout.kaiser);
        let sequence = self.layout.sequence;
        if sequence == EIGHT_SHORT {
            for (i, values) in self
                .frequencies
                .as_chunks_mut::<SHORT>()
                .0
                .iter_mut()
                .enumerate()
            {
                cosine(values);
                let first = short_window(if i == 0 { old } else { new });
                let place = &mut mixed[448 + i * SHORT..][..2 * SHORT];
                // Shorter transforms add up less.
                unfold(values, place, first, short_window(new), 3);
            }
        } else {
            cosine(&mut self.frequencies);
            let first = Slope::new(old, sequence == STOP);
            let last = Slope::new(new, sequence == START);
            let turns = [first, last].map(|slope| slope.window);
            // Steep slopes are short and lie in the middle of their half.
            if first.window.len() == FRAME && last.window.len() == FRAME {
                unfold(&self.frequencies, &mut mixed, turns[0], turns[1], 0);
            } else {
                unfold_steep(&self.frequencies, &mut mixed, turns[0], turns[1]);
            }
        }
        self.had_kaiser = new;

        const SHIFT: i32 = 10 + POINT;
        let places = out.iter_mut().step_by(step);
        for (i, place) in places.take(FRAME).enumerate() {
            let sum = mixed[i].saturating_add(self.rest[i]);
            let sample = sum.saturating_add(1 << (SHIFT - 1)) >> SHIFT;
            *place = sample.clamp(i16::MIN.into(), i16::MAX.into()) as i16;
        }
        self.rest.copy_from_slice(&mixed[FRAME..]);
    }
}

#[derive(Clone, Copy)]
struct Slope {
    window: &'static [i32],
}

impl Slope {
    fn new(kaiser: bool, steep: bool) -> Self {
        let window = match (steep, kaiser) {
            (true, _) => short_window(kaiser),
            (false, true) => &KAISER_LONG[..],
            (false, false) => &SINE_LONG[..],
        };
        Self { window }
    }
}

fn short_window(kaiser: bool) -> &'static [i32] {
    if kaiser { &KAISER_SHORT } else { &SINE_SHORT }
}

/// Value `n` of the samples that belong to the result of [`cosine`], which are twice as many.
fn unfolded(values: &[i32], n: usize) -> i32 {
    let (len, half) = (values.len(), values.len() / 2);
    if n < half {
        values[n + half]
    } else if n < 3 * half {
        values[len + half - 1 - n].wrapping_neg()
    } else {
        values[n - 3 * half].wrapping_neg()
    }
}

/// Adds samples that fade in and out.
fn unfold(values: &[i32], out: &mut [i32], first: &[i32], last: &[i32], shift: u32) {
    let len = values.len();
    let (start, end) = out.split_at_mut(len);
    for (n, place) in start.iter_mut().enumerate() {
        let value = scale(unfolded(values, n), first[n]) << shift;
        *place = place.wrapping_add(value);
    }
    for (n, place) in end.iter_mut().enumerate() {
        let value = scale(unfolded(values, len + n), last[len - 1 - n]) << shift;
        *place = place.wrapping_add(value);
    }
}

/// [`unfold`] for a long frame beside short ones.
fn unfold_steep(values: &[i32], out: &mut [i32], first: &[i32], last: &[i32]) {
    const ONE: i32 = 1 << 30;
    let weight = |window: &[i32], n: usize| {
        let skipped = (FRAME - window.len()) / 2;
        match n.checked_sub(skipped) {
            None => 0,
            Some(n) => window.get(n).copied().unwrap_or(ONE),
        }
    };
    for (n, place) in out.iter_mut().enumerate() {
        let weight = if n < FRAME {
            weight(first, n)
        } else {
            weight(last, 2 * FRAME - 1 - n)
        };
        *place = scale(unfolded(values, n), weight);
    }
}

fn read_band(bits: &mut Bits, book: u8, values: &mut [i32]) {
    let codes = BOOKS[usize::from(book) - 1];
    let signed = matches!(book, 1 | 2 | 5 | 6);
    // Each symbol stands for two or four values.
    let (count, base, offset) = match book {
        1 | 2 => (4, 3, 1),
        3 | 4 => (4, 3, 0),
        5 | 6 => (2, 9, 4),
        7 | 8 => (2, 8, 0),
        9 | 10 => (2, 13, 0),
        _ => (2, 17, 0),
    };
    for part in values.chunks_exact_mut(count) {
        let mut symbol = bits.symbol(codes) as i32;
        for value in part.iter_mut().rev() {
            *value = symbol % base - offset;
            symbol /= base;
        }
        if signed {
            continue;
        }
        for value in part.iter_mut().filter(|value| **value != 0) {
            if bits.flag() {
                *value = -*value;
            }
        }
        if book == 11 {
            for value in part.iter_mut().filter(|value| value.abs() == 16) {
                let more = (bits.peek().leading_ones()).min(8);
                bits.skip(more as usize + 1);
                let size = (1 << (more + 4)) + bits.read(more + 4) as i32;
                *value = size * value.signum();
            }
        }
    }
}

/// Product with 2^(`quarters` / 4), where `value` has `point` bits behind the point.
fn raise(value: i64, quarters: i32, point: i32) -> i32 {
    let product = value * i64::from(ROOTS[quarters.rem_euclid(4) as usize]);
    let shift = 30 + point - POINT - quarters.div_euclid(4);
    let result = match shift {
        64.. => 0,
        1.. => (product + (1 << (shift - 1).min(61))) >> shift.min(63),
        _ => product.signum() * LIMIT,
    };
    result.clamp(-LIMIT, LIMIT) as i32
}

fn amplify(values: &mut [i32], factor: i16) {
    for value in values.iter_mut().filter(|value| **value != 0) {
        let size = POWERS[value.unsigned_abs().min(8191) as usize];
        *value = raise(
            i64::from(value.signum()) * i64::from(size),
            i32::from(factor) - 100,
            13,
        );
    }
}

/// Fills a band with noise whose energy is 2^(`factor` / 2).
fn noise(values: &mut [i32], factor: i16, seed: &mut u32) {
    let mut energy = 0;
    for value in values.iter_mut() {
        *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *value = (*seed as i32) >> 16;
        energy += i64::from(*value) * i64::from(*value);
    }
    let length = energy.unsigned_abs().isqrt().max(1) as i64;
    for value in values {
        *value = raise((i64::from(*value) << 13) / length, factor.into(), 13);
    }
}

#[derive(Clone, Copy)]
struct Filter {
    bands: usize,
    order: usize,
    upwards: bool,
    /// Parts of 2^30.
    reflections: [i32; MAX_ORDER],
}

struct Shaping {
    filters: [[Filter; 3]; 8],
}

impl Shaping {
    const NONE: Self = Self {
        filters: [[Filter {
            bands: 0,
            order: 0,
            upwards: true,
            reflections: [0; MAX_ORDER],
        }; 3]; 8],
    };

    fn read(&mut self, bits: &mut Bits, layout: &Layout) -> Result<()> {
        let short = layout.is_short();
        let windows = if short { 8 } else { 1 };
        let (count_bits, band_bits, order_bits) = if short { (1, 4, 3) } else { (2, 6, 5) };
        for filters in &mut self.filters[..windows] {
            let count = bits.read(count_bits) as usize;
            let fine = count > 0 && bits.flag();
            for filter in &mut filters[..count] {
                filter.bands = bits.read(band_bits) as usize;
                filter.order = bits.read(order_bits) as usize;
                if filter.order == 0 {
                    continue;
                }
                if filter.order > MAX_ORDER {
                    return Err(Unsupported);
                }
                filter.upwards = !bits.flag();
                let short_values = bits.flag();
                let table: &[i32] = if fine { &REFLECTIONS_4 } else { &REFLECTIONS_3 };
                let size = table.len().ilog2() - u32::from(short_values);
                for value in &mut filter.reflections[..filter.order] {
                    // Numbers with a sign.
                    let number = (bits.read(size) << (32 - size)) as i32 >> (32 - size);
                    *value = table[(number + table.len() as i32 / 2) as usize];
                }
            }
        }
        Ok(())
    }
}

impl Filter {
    fn run(&self, values: &mut [i32]) {
        // Weights of the previous values in 1/2^20.
        let mut weights = [0_i64; MAX_ORDER];
        for (count, reflection) in self.reflections[..self.order].iter().enumerate() {
            let reflection = i64::from(*reflection);
            let before = weights;
            for i in 0..count {
                weights[i] += (reflection * before[count - 1 - i]) >> 30;
            }
            weights[count] = reflection >> 10;
        }
        let mut previous = [0_i64; MAX_ORDER];
        for i in 0..values.len() {
            let i = if self.upwards {
                i
            } else {
                values.len() - 1 - i
            };
            let order = self.order;
            let sum: i64 = (weights[..order].iter().zip(&previous))
                .map(|(weight, value)| (weight * value) >> 4)
                .sum();
            let value = (i64::from(values[i]) - (sum >> 16)).clamp(-LIMIT, LIMIT);
            values[i] = value as i32;
            previous.copy_within(..order - 1, 1);
            previous[0] = value;
        }
    }
}

pub struct Decoder {
    config: Config,
    channels: [Channel; 2],
    seed: u32,
}

impl Decoder {
    pub const fn new(config: Config) -> Self {
        Self {
            config,
            channels: [Channel::NEW; 2],
            seed: 1,
        }
    }

    /// Gets ready for another song or another place in the same one.
    pub fn restart(&mut self, config: Config) {
        self.config = config;
        self.seed = 1;
        for channel in &mut self.channels {
            channel.rest = [0; FRAME];
            channel.had_kaiser = false;
        }
    }

    /// Writes [`FRAME`] samples for each channel, which alternate.
    pub fn decode(&mut self, frame: &[u8], out: &mut [i16]) -> Result<()> {
        const SINGLE: u32 = 0;
        const PAIR: u32 = 1;
        const DATA: u32 = 4;
        const FILL: u32 = 6;
        const END: u32 = 7;
        let mut bits = Bits::new(frame);
        let [left, right] = &mut self.channels;
        let config = &self.config;
        let mut done = false;
        loop {
            match bits.read(3) {
                SINGLE if config.channels == 1 && !done => {
                    bits.skip(4);
                    left.read(&mut bits, config, None, &mut self.seed)?;
                    left.play(config, out, 1);
                    done = true;
                }
                PAIR if config.channels == 2 && !done => {
                    bits.skip(4);
                    read_pair(left, right, &mut bits, config, &mut self.seed)?;
                    left.play(config, out, 2);
                    right.play(config, &mut out[1..], 2);
                    done = true;
                }
                DATA => {
                    bits.skip(4);
                    let aligned = bits.flag();
                    let mut count = bits.read(8) as usize;
                    if count == 255 {
                        count += bits.read(8) as usize;
                    }
                    if aligned {
                        bits.align();
                    }
                    bits.skip(count * 8);
                }
                FILL => {
                    let mut count = bits.read(4) as usize;
                    if count == 15 {
                        count += bits.read(8) as usize;
                        count -= 1;
                    }
                    bits.skip(count * 8);
                }
                END if done => return Ok(()),
                _ => return Err(Unsupported),
            }
            if bits.is_past_end() {
                return if done { Ok(()) } else { Err(Unsupported) };
            }
        }
    }
}

fn read_pair(
    left: &mut Channel,
    right: &mut Channel,
    bits: &mut Bits,
    config: &Config,
    seed: &mut u32,
) -> Result<()> {
    let mut layout = None;
    // Bands that hold the sum and the difference of both sides.
    let mut mixed = [false; ALL_BANDS];
    if bits.flag() {
        let common = Layout::parse(bits)?;
        if common.bands >= config.bands(common.is_short()).len() {
            return Err(Unsupported);
        }
        let kind = bits.read(2);
        for group in 0..common.groups {
            for band in &mut mixed[group * MAX_BANDS..][..common.bands] {
                *band = kind == 2 || kind == 1 && bits.flag();
            }
        }
        layout = Some(common);
    }
    left.read(bits, config, layout, seed)?;
    right.read(bits, config, layout, seed)?;
    if layout.is_none() {
        return Ok(());
    }
    let (books, factors) = (&right.books, &right.factors);
    right.layout.each_band(config, |band, _, from, to| {
        let pair = left.frequencies[from..to]
            .iter_mut()
            .zip(&mut right.frequencies[from..to]);
        match books[band] {
            book @ (SAME | OPPOSITE) => {
                let negative = (book == OPPOSITE) != mixed[band];
                for (left, right) in pair {
                    let value = raise(i64::from(*left), -i32::from(factors[band]), POINT);
                    *right = if negative { -value } else { value };
                }
            }
            NOISE => {}
            _ if mixed[band] => {
                for (left, right) in pair {
                    (*left, *right) = (*left + *right, *left - *right);
                }
            }
            _ => {}
        }
    });
    Ok(())
}
