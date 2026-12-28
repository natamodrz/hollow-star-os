//! gzip (RFC 1952) and the format inside it, deflate (RFC 1951).

use core::ops::DerefMut;

use vfs_core::deltafs::crc32;

use crate::input::Input;
use crate::window::Window;
use crate::{Error, Result, Source};

pub const HISTORY: usize = 32 * 1024;
const LONGEST_CODE: usize = 15;
/// Codes up to this length are found with one look.
const FAST: usize = 10;
const END: usize = 256;

/// For the symbols from 257 on: the shortest length, and how many more bits follow.
const LENGTHS: [(u16, u8); 29] = steps::<29>(3, 4, Some(258));
/// For each symbol: the shortest distance, and how many more bits follow.
const DISTANCES: [(u16, u8); 30] = steps::<30>(1, 2, None);

/// Tables of the format follow a rule: after the first `2 * group` symbols, each group has one more
/// bit.
const fn steps<const N: usize>(first: u16, group: usize, last: Option<u16>) -> [(u16, u8); N] {
    let mut out = [(0, 0); N];
    let (mut i, mut start) = (0, first as u32);
    while i < N {
        let bits = if i < 2 * group { 0 } else { i / group - 1 };
        out[i] = (start as u16, bits as u8);
        start += 1 << bits;
        i += 1;
    }
    if let Some(last) = last {
        out[N - 1] = (last, 0);
    }
    out
}

struct Codes {
    /// By the next [`FAST`] bits: symbol and length of the code, or 0.
    fast: [u16; 1 << FAST],
    /// How many codes there are of each length, and their symbols in order.
    counts: [u16; LONGEST_CODE + 1],
    symbols: [u16; 288],
}

impl Codes {
    const EMPTY: Self = Self {
        fast: [0; 1 << FAST],
        counts: [0; LONGEST_CODE + 1],
        symbols: [0; 288],
    };

    fn set(&mut self, lengths: &[u8]) -> Result<()> {
        *self = Self::EMPTY;
        for len in lengths {
            self.counts[usize::from(*len)] += 1;
        }
        self.counts[0] = 0;
        let mut next = [(0u32, 0u16); LONGEST_CODE + 2];
        for len in 1..=LONGEST_CODE {
            let (code, index) = next[len];
            let end = code + u32::from(self.counts[len]);
            if end > 1 << len {
                return Err(Error::Damaged);
            }
            next[len + 1] = (end << 1, index + self.counts[len]);
        }
        for (symbol, len) in lengths.iter().enumerate().filter(|(_, len)| **len > 0) {
            let len = usize::from(*len);
            let (code, index) = next[len];
            next[len] = (code + 1, index + 1);
            self.symbols[usize::from(index)] = symbol as u16;
            if len <= FAST {
                // The first bit of a code is the lowest one in the file.
                let first = (code.reverse_bits() >> (32 - len)) as usize;
                for place in (first..1 << FAST).step_by(1 << len) {
                    self.fast[place] = (symbol << 4 | len) as u16;
                }
            }
        }
        Ok(())
    }
}

/// Bits from the lowest one of each byte on.
struct Bits {
    bits: u64,
    count: u32,
}

impl Bits {
    /// Tries to have at least 56 bits. At the end of the file there are less.
    #[inline]
    fn fill<S: Source>(&mut self, input: &mut Input<S>) -> Result<()> {
        if self.count < 56
            && let Some(more) = input.eight()
        {
            // What does not fit is put in again next time, to the same place.
            self.bits |= more << self.count;
            let bytes = (63 - self.count) / 8;
            input.skip(bytes as usize);
            self.count += 8 * bytes;
            self.bits &= (1 << self.count) - 1;
            return Ok(());
        }
        while self.count < 56 {
            let Some(byte) = input.next()? else { break };
            self.bits |= u64::from(byte) << self.count;
            self.count += 8;
        }
        Ok(())
    }

    #[inline]
    fn skip(&mut self, count: u32) -> Result<()> {
        self.count = self.count.checked_sub(count).ok_or(Error::Damaged)?;
        self.bits >>= count;
        Ok(())
    }

    /// At most 32 bits.
    #[inline]
    fn read<S: Source>(&mut self, input: &mut Input<S>, count: u32) -> Result<usize> {
        if self.count < count {
            self.fill(input)?;
        }
        let value = self.bits & ((1 << count) - 1);
        self.skip(count)?;
        Ok(value as usize)
    }

    #[inline]
    fn symbol<S: Source>(&mut self, input: &mut Input<S>, codes: &Codes) -> Result<usize> {
        if self.count < LONGEST_CODE as u32 {
            self.fill(input)?;
        }
        let found = codes.fast[self.bits as usize & ((1 << FAST) - 1)];
        if found != 0 {
            self.skip(u32::from(found & 15))?;
            return Ok(usize::from(found >> 4));
        }
        let (mut code, mut first, mut index) = (0, 0, 0);
        for len in 1..=LONGEST_CODE {
            code |= (self.bits >> (len - 1)) as usize & 1;
            let count = usize::from(codes.counts[len]);
            if code < first + count {
                self.skip(len as u32)?;
                return Ok(codes.symbols[index + code - first].into());
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(Error::Damaged)
    }
}

enum State {
    /// In front of a file. There may be several.
    File,
    Block,
    /// Bytes that are not packed.
    Stored(usize),
    Coded,
    /// Behind the last block.
    Sum,
    End,
}

pub struct Gzip {
    bits: Bits,
    state: State,
    files: usize,
    last_block: bool,
    sum: u32,
    len: u32,
    lengths: Codes,
    distances: Codes,
}

impl Gzip {
    pub fn new() -> Self {
        Self {
            bits: Bits { bits: 0, count: 0 },
            state: State::File,
            files: 0,
            last_block: false,
            sum: !0,
            len: 0,
            lengths: Codes::EMPTY,
            distances: Codes::EMPTY,
        }
    }

    /// Unpacks until enough waits in the window, or to the end of the file.
    pub fn fill<S: Source, M: DerefMut<Target = [u8]>>(
        &mut self,
        input: &mut Input<S>,
        window: &mut Window<M>,
    ) -> Result<()> {
        while !window.is_full() {
            match self.state {
                State::File => self.start_file(input, window)?,
                State::Block if self.last_block => self.state = State::Sum,
                State::Block => self.start_block(input)?,
                State::Stored(left) => {
                    if left > 0 {
                        window.put(self.bits.read(input, 8)? as u8);
                    }
                    self.state = match left {
                        0 => State::Block,
                        left => State::Stored(left - 1),
                    };
                }
                State::Coded => self.unpack(input, window)?,
                State::Sum => {
                    self.add(window);
                    self.bits.skip(self.bits.count % 8)?;
                    let sum = self.bits.read(input, 32)? as u32;
                    let len = self.bits.read(input, 32)? as u32;
                    if (sum, len) != (!self.sum, self.len) {
                        return Err(Error::Damaged);
                    }
                    self.state = State::File;
                }
                State::End => break,
            }
        }
        self.add(window);
        Ok(())
    }

    fn add<M: DerefMut<Target = [u8]>>(&mut self, window: &mut Window<M>) {
        for part in window.fresh() {
            self.sum = crc32(self.sum, part);
            self.len = self.len.wrapping_add(part.len() as u32);
        }
    }

    fn start_file<S: Source, M: DerefMut<Target = [u8]>>(
        &mut self,
        input: &mut Input<S>,
        window: &mut Window<M>,
    ) -> Result<()> {
        self.bits.fill(input)?;
        // Some programs add zeros or other things behind the last file, which `gzip` ignores too.
        if self.files > 0 && self.bits.bits as u16 != 0x8B1F {
            self.state = State::End;
            return Ok(());
        }
        let mut head = [0; 10];
        for byte in &mut head {
            *byte = self.bits.read(input, 8)? as u8;
        }
        let [0x1F, 0x8B, 8, flags, ..] = head else {
            return Err(Error::Damaged);
        };
        const SUM: u8 = 2;
        const EXTRA: u8 = 4;
        const NAME: u8 = 8;
        const COMMENT: u8 = 16;
        if flags & EXTRA != 0 {
            for _ in 0..self.bits.read(input, 16)? {
                self.bits.read(input, 8)?;
            }
        }
        for text in [NAME, COMMENT] {
            while flags & text != 0 && self.bits.read(input, 8)? != 0 {}
        }
        if flags & SUM != 0 {
            self.bits.read(input, 16)?;
        }
        window.forget();
        self.files += 1;
        self.last_block = false;
        (self.sum, self.len) = (!0, 0);
        self.state = State::Block;
        Ok(())
    }

    fn start_block<S: Source>(&mut self, input: &mut Input<S>) -> Result<()> {
        self.last_block = self.bits.read(input, 1)? == 1;
        self.state = State::Coded;
        match self.bits.read(input, 2)? {
            0 => {
                self.bits.skip(self.bits.count % 8)?;
                let len = self.bits.read(input, 16)?;
                if self.bits.read(input, 16)? != len ^ 0xFFFF {
                    return Err(Error::Damaged);
                }
                self.state = State::Stored(len);
            }
            1 => {
                let mut lengths = [8; 288];
                lengths[144..256].fill(9);
                lengths[256..280].fill(7);
                self.lengths.set(&lengths)?;
                self.distances.set(&[5; 30])?;
            }
            2 => self.read_codes(input)?,
            _ => return Err(Error::Damaged),
        }
        Ok(())
    }

    fn read_codes<S: Source>(&mut self, input: &mut Input<S>) -> Result<()> {
        const ORDER: [usize; 19] = [
            16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
        ];
        let first = self.bits.read(input, 5)? + 257;
        let all = first + self.bits.read(input, 5)? + 1;
        let count = self.bits.read(input, 4)? + 4;
        let mut lengths = [0; 288 + 32];
        for place in &ORDER[..count] {
            lengths[*place] = self.bits.read(input, 3)? as u8;
        }
        // For a moment these are the codes of the lengths.
        self.distances.set(&lengths[..19])?;
        lengths = [0; 288 + 32];
        let mut done = 0;
        while done < all {
            let (value, times) = match self.bits.symbol(input, &self.distances)? {
                16 if done == 0 => return Err(Error::Damaged),
                16 => (lengths[done - 1], 3 + self.bits.read(input, 2)?),
                17 => (0, 3 + self.bits.read(input, 3)?),
                18 => (0, 11 + self.bits.read(input, 7)?),
                len => (len as u8, 1),
            };
            let end = done + times;
            if end > all {
                return Err(Error::Damaged);
            }
            lengths[done..end].fill(value);
            done = end;
        }
        if first > 286 || lengths[END] == 0 {
            return Err(Error::Damaged);
        }
        self.lengths.set(&lengths[..first])?;
        self.distances.set(&lengths[first..all])
    }

    fn unpack<S: Source, M: DerefMut<Target = [u8]>>(
        &mut self,
        input: &mut Input<S>,
        window: &mut Window<M>,
    ) -> Result<()> {
        while !window.is_full() {
            let symbol = self.bits.symbol(input, &self.lengths)?;
            if symbol < END {
                window.put(symbol as u8);
                continue;
            }
            if symbol == END {
                self.state = State::Block;
                return Ok(());
            }
            let (len, more) = *LENGTHS.get(symbol - END - 1).ok_or(Error::Damaged)?;
            let len = usize::from(len) + self.bits.read(input, more.into())?;
            let symbol = self.bits.symbol(input, &self.distances)?;
            let (distance, more) = *DISTANCES.get(symbol).ok_or(Error::Damaged)?;
            let distance = usize::from(distance) + self.bits.read(input, more.into())?;
            window.repeat(distance - 1, len)?;
        }
        Ok(())
    }
}
