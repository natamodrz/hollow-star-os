//! LZMA inside LZMA2, as xz uses it.

use core::ops::DerefMut;

use crate::input::Input;
use crate::window::Window;
use crate::{Error, Result, Source};

/// How likely a bit is 0, of 2048.
type Chance = u16;
const EVEN: Chance = 1024;
/// Kinds of what came last. Up to 6 it was a single byte.
const STATES: usize = 12;
const LAST_BYTE_STATE: usize = 6;
/// Lower bits of the place that chances may depend on.
const PLACES: usize = 16;
const SHORTEST: usize = 2;
/// Chances for a byte, and the most that `lc` and `lp` select from them.
const BYTE: usize = 0x300;
const MOST_BYTES: usize = 16;

/// Reads bits with their chances from a part of the file.
struct Range {
    range: u32,
    code: u32,
    /// Bytes of the part that are left.
    left: usize,
}

impl Range {
    #[inline]
    fn fill<S: Source>(&mut self, input: &mut Input<S>) -> Result<()> {
        if self.range < 1 << 24 {
            self.left = self.left.checked_sub(1).ok_or(Error::Damaged)?;
            self.range <<= 8;
            self.code = self.code << 8 | u32::from(input.byte()?);
        }
        Ok(())
    }

    #[inline]
    fn bit<S: Source>(&mut self, input: &mut Input<S>, chance: &mut Chance) -> Result<usize> {
        self.fill(input)?;
        let limit = (self.range >> 11) * u32::from(*chance);
        if self.code < limit {
            self.range = limit;
            *chance += (2048 - *chance) >> 5;
            Ok(0)
        } else {
            self.range -= limit;
            self.code -= limit;
            *chance -= *chance >> 5;
            Ok(1)
        }
    }

    /// Bits that are as often 0 as 1.
    fn plain<S: Source>(&mut self, input: &mut Input<S>, count: usize) -> Result<usize> {
        let mut value = 0;
        for _ in 0..count {
            self.fill(input)?;
            self.range >>= 1;
            let bit = self.code >= self.range;
            if bit {
                self.code -= self.range;
            }
            value = value << 1 | usize::from(bit);
        }
        Ok(value)
    }

    /// `chances.len()` is 2 to the number of bits.
    #[inline]
    fn number<S: Source>(&mut self, input: &mut Input<S>, chances: &mut [Chance]) -> Result<usize> {
        let mut place = 1;
        while place < chances.len() {
            place = place << 1 | self.bit(input, &mut chances[place])?;
        }
        Ok(place - chances.len())
    }

    /// A number whose lowest bit comes first. `chances` begins with the one for place 1.
    fn reversed<S: Source>(
        &mut self,
        input: &mut Input<S>,
        chances: &mut [Chance],
        count: usize,
    ) -> Result<usize> {
        let (mut place, mut value) = (1, 0);
        for i in 0..count {
            let bit = self.bit(input, &mut chances[place - 1])?;
            place = place << 1 | bit;
            value |= bit << i;
        }
        Ok(value)
    }
}

#[derive(Clone, Copy)]
struct Lengths {
    longer: [Chance; 2],
    low: [[Chance; 8]; PLACES],
    middle: [[Chance; 8]; PLACES],
    high: [Chance; 256],
}

impl Lengths {
    const NEW: Self = Self {
        longer: [EVEN; 2],
        low: [[EVEN; 8]; PLACES],
        middle: [[EVEN; 8]; PLACES],
        high: [EVEN; 256],
    };

    fn read<S: Source>(
        &mut self,
        range: &mut Range,
        input: &mut Input<S>,
        place: usize,
    ) -> Result<usize> {
        if range.bit(input, &mut self.longer[0])? == 0 {
            return Ok(SHORTEST + range.number(input, &mut self.low[place])?);
        }
        if range.bit(input, &mut self.longer[1])? == 0 {
            return Ok(SHORTEST + 8 + range.number(input, &mut self.middle[place])?);
        }
        Ok(SHORTEST + 16 + range.number(input, &mut self.high)?)
    }
}

struct Chances {
    is_match: [[Chance; PLACES]; STATES],
    /// The distance is one of the last four...
    is_old: [Chance; STATES],
    /// ...and not the last, the one before it, and that before it.
    is_older: [[Chance; STATES]; 3],
    /// More than one byte from the last distance.
    is_long: [[Chance; PLACES]; STATES],
    lengths: Lengths,
    old_lengths: Lengths,
    /// By the length: the upper bits of a distance and how many follow.
    slots: [[Chance; 64]; 4],
    lower: [Chance; 114],
    lowest: [Chance; 15],
    bytes: [[Chance; BYTE]; MOST_BYTES],
}

impl Chances {
    const NEW: Self = Self {
        is_match: [[EVEN; PLACES]; STATES],
        is_old: [EVEN; STATES],
        is_older: [[EVEN; STATES]; 3],
        is_long: [[EVEN; PLACES]; STATES],
        lengths: Lengths::NEW,
        old_lengths: Lengths::NEW,
        slots: [[EVEN; 64]; 4],
        lower: [EVEN; 114],
        lowest: [EVEN; 15],
        bytes: [[EVEN; BYTE]; MOST_BYTES],
    };
}

pub struct Lzma {
    range: Range,
    /// Bits of the byte before that select chances, and masks for the place.
    before_bits: u32,
    byte_mask: u32,
    match_mask: u32,
    state: usize,
    /// The last four distances, minus 1.
    distances: [usize; 4],
    chances: Chances,
    /// Unpacked bytes of the part that are left.
    left: usize,
}

impl Lzma {
    pub fn new() -> Self {
        Self {
            range: Range {
                range: 0,
                code: 0,
                left: 0,
            },
            before_bits: 0,
            byte_mask: 0,
            match_mask: 0,
            state: 0,
            distances: [0; 4],
            chances: Chances::NEW,
            left: 0,
        }
    }

    /// `lc + 9 * (lp + 5 * pb)`.
    pub fn set_properties(&mut self, byte: u8) -> Result<()> {
        let (lc, rest) = (u32::from(byte % 9), byte / 9);
        let (lp, pb) = (u32::from(rest % 5), u32::from(rest / 5));
        if pb > 4 || lc + lp > 4 {
            return Err(Error::Damaged);
        }
        self.before_bits = lc;
        self.byte_mask = (1 << lp) - 1;
        self.match_mask = (1 << pb) - 1;
        Ok(())
    }

    pub fn reset(&mut self) {
        self.state = 0;
        self.distances = [0; 4];
        self.chances = Chances::NEW;
    }

    /// Begins a part with `packed` bytes in the file that make `len` bytes.
    pub fn start<S: Source>(
        &mut self,
        input: &mut Input<S>,
        packed: usize,
        len: usize,
    ) -> Result<()> {
        let [0, code @ ..] = input.bytes::<5>()? else {
            return Err(Error::Damaged);
        };
        self.range = Range {
            range: u32::MAX,
            code: u32::from_be_bytes(code),
            left: packed.checked_sub(5).ok_or(Error::Damaged)?,
        };
        self.left = len;
        Ok(())
    }

    /// Unpacks until enough waits in the window. Returns whether the part has ended.
    pub fn fill<S: Source, M: DerefMut<Target = [u8]>>(
        &mut self,
        input: &mut Input<S>,
        window: &mut Window<M>,
    ) -> Result<bool> {
        while self.left > 0 {
            if window.is_full() {
                return Ok(false);
            }
            let place = (window.place() & self.match_mask) as usize;
            let is_match = &mut self.chances.is_match[self.state][place];
            if self.range.bit(input, is_match)? == 0 {
                let byte = self.byte(input, window)?;
                window.put(byte);
                self.left -= 1;
                continue;
            }
            let len = self.length(input, place)?;
            self.left = self.left.checked_sub(len).ok_or(Error::Damaged)?;
            window.repeat(self.distances[0], len)?;
        }
        self.range.fill(input)?;
        match (self.range.left, self.range.code) {
            (0, 0) => Ok(true),
            _ => Err(Error::Damaged),
        }
    }

    #[inline]
    fn byte<S: Source, M: DerefMut<Target = [u8]>>(
        &mut self,
        input: &mut Input<S>,
        window: &Window<M>,
    ) -> Result<u8> {
        let before = u32::from(window.back(0)) >> (8 - self.before_bits);
        let kind = (window.place() & self.byte_mask) << self.before_bits | before;
        let chances = &mut self.chances.bytes[kind as usize];
        let mut place = 1;
        if self.state > LAST_BYTE_STATE {
            // It differs from the byte that would have been next in the last match.
            let mut other = usize::from(window.back(self.distances[0])) << 1;
            while place < 0x100 {
                let theirs = other & 0x100;
                other <<= 1;
                let bit = self
                    .range
                    .bit(input, &mut chances[0x100 + theirs + place])?;
                place = place << 1 | bit;
                if (theirs != 0) != (bit != 0) {
                    break;
                }
            }
        }
        while place < 0x100 {
            place = place << 1 | self.range.bit(input, &mut chances[place])?;
        }
        self.state = match self.state {
            0..=3 => 0,
            4..=9 => self.state - 3,
            _ => self.state - 6,
        };
        Ok(place as u8)
    }

    /// Length of a match, whose distance becomes the first of the last four.
    fn length<S: Source>(&mut self, input: &mut Input<S>, place: usize) -> Result<usize> {
        let (range, chances, state) = (&mut self.range, &mut self.chances, self.state);
        let after_byte = state <= LAST_BYTE_STATE;
        if range.bit(input, &mut chances.is_old[state])? == 0 {
            let len = chances.lengths.read(range, input, place)?;
            self.distances.rotate_right(1);
            self.distances[0] = distance(range, chances, input, len)?;
            self.state = if after_byte { 7 } else { 10 };
            return Ok(len);
        }
        let mut which = 0;
        while which < 3 && range.bit(input, &mut chances.is_older[which][state])? == 1 {
            which += 1;
        }
        if which == 0 && range.bit(input, &mut chances.is_long[state][place])? == 0 {
            self.state = if after_byte { 9 } else { 11 };
            return Ok(1);
        }
        self.distances[..=which].rotate_right(1);
        self.state = if after_byte { 8 } else { 11 };
        chances.old_lengths.read(range, input, place)
    }
}

fn distance<S: Source>(
    range: &mut Range,
    chances: &mut Chances,
    input: &mut Input<S>,
    len: usize,
) -> Result<usize> {
    let slot = range.number(input, &mut chances.slots[(len - SHORTEST).min(3)])?;
    if slot < 4 {
        return Ok(slot);
    }
    let count = (slot >> 1) - 1;
    let upper = (2 | slot & 1) << count;
    if slot < 14 {
        let chances = &mut chances.lower[upper - slot..];
        return Ok(upper + range.reversed(input, chances, count)?);
    }
    let middle = range.plain(input, count - 4)? << 4;
    Ok(upper + middle + range.reversed(input, &mut chances.lowest, 4)?)
}
