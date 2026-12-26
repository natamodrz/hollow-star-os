//! The .xz file format, with LZMA2 as the only filter.

use core::ops::DerefMut;

use vfs_core::deltafs::crc32;
use vfs_core::sha256::Sha256;

use crate::input::Input;
use crate::lzma::Lzma;
use crate::window::Window;
use crate::{Error, Result, Source};

const LZMA2: u8 = 0x21;
/// Larger ones need too much memory. `xz -9` uses it.
const MOST_HISTORY: usize = 64 * 1024 * 1024;

enum State {
    /// In front of a part of LZMA2.
    Part,
    /// Bytes that are not packed.
    Stored(usize),
    Coded,
    /// Behind the last part of a block.
    Sum,
    End,
}

enum Sum {
    /// None, or one that is unknown.
    Skipped,
    Crc32(u32),
    Crc64(u64),
    Sha256(Sha256),
}

impl Sum {
    fn new(kind: u8) -> Self {
        match kind {
            1 => Self::Crc32(!0),
            4 => Self::Crc64(!0),
            10 => Self::Sha256(Sha256::new()),
            _ => Self::Skipped,
        }
    }

    fn add(&mut self, data: &[u8]) {
        match self {
            Self::Skipped => {}
            Self::Crc32(sum) => *sum = crc32(*sum, data),
            Self::Crc64(sum) => {
                *sum = data.iter().fold(*sum, |sum, byte| {
                    sum >> 8 ^ CRC64[usize::from(sum as u8 ^ *byte)]
                });
            }
            Self::Sha256(sum) => sum.update(data),
        }
    }
}

const CRC64: [u64; 256] = {
    let mut table = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        let (mut sum, mut bit) = (byte as u64, 0);
        while bit < 8 {
            sum = (sum >> 1) ^ (0xC96C_5795_D787_0F42 * (sum & 1));
            bit += 1;
        }
        table[byte] = sum;
        byte += 1;
    }
    table
};

pub struct Xz {
    lzma: Lzma,
    state: State,
    /// Kind of the checksum behind each block.
    check: u8,
    sum: Sum,
    /// Where the block starts in the file.
    block: u64,
    /// Nothing can refer to what is before the block, and nothing says yet how to unpack it.
    needs_start: bool,
    needs_properties: bool,
}

impl Xz {
    pub fn new() -> Self {
        Self {
            lzma: Lzma::new(),
            state: State::End,
            check: 0,
            sum: Sum::Skipped,
            block: 0,
            needs_start: true,
            needs_properties: true,
        }
    }

    /// Reads up to the first block. Returns how much of the unpacked bytes has to stay in memory.
    pub fn start<S: Source>(&mut self, input: &mut Input<S>) -> Result<usize> {
        input.bytes::<6>()?;
        let flags = input.bytes::<2>()?;
        let sum = u32::from_le_bytes(input.bytes()?);
        if !crc32(!0, &flags) != sum {
            return Err(Error::Damaged);
        }
        if flags[0] != 0 || flags[1] > 15 {
            return Err(Error::Unknown);
        }
        self.check = flags[1];
        self.start_block(input)
    }

    /// Returns how far back the block refers, 0 if the file ends here.
    fn start_block<S: Source>(&mut self, input: &mut Input<S>) -> Result<usize> {
        self.block = input.place();
        let mut head = [0; 1024];
        head[0] = input.byte()?;
        if head[0] == 0 {
            // The list of the blocks, which is not needed.
            self.state = State::End;
            return Ok(0);
        }
        let len = usize::from(head[0]) * 4;
        for byte in &mut head[1..len] {
            *byte = input.byte()?;
        }
        let head = &head[..len];
        if !crc32(!0, head) != u32::from_le_bytes(input.bytes()?) {
            return Err(Error::Damaged);
        }
        let flags = head[1];
        let mut rest = &head[2..];
        for size in [0x40, 0x80] {
            // Packed and unpacked size, if they are there.
            if flags & size != 0 {
                let end = rest.iter().position(|byte| byte & 0x80 == 0);
                rest = &rest[end.ok_or(Error::Damaged)? + 1..];
            }
        }
        // Another filter in front of it would prepare programs for one processor.
        let [LZMA2, 1, size @ 0..=40, ..] = *rest else {
            return Err(Error::Unknown);
        };
        if flags & 0x3F != 0 {
            return Err(Error::Unknown);
        }
        let history = match size {
            40 => usize::MAX,
            size => (2 | usize::from(size) & 1)
                .checked_shl(u32::from(size) / 2 + 11)
                .unwrap_or(usize::MAX),
        };
        if history > MOST_HISTORY {
            return Err(Error::Memory);
        }
        self.sum = Sum::new(self.check);
        self.state = State::Part;
        self.needs_start = true;
        self.needs_properties = true;
        Ok(history)
    }

    /// Unpacks until enough waits in the window, or to the end of the file.
    pub fn fill<S: Source, M: DerefMut<Target = [u8]>>(
        &mut self,
        input: &mut Input<S>,
        window: &mut Window<M>,
    ) -> Result<()> {
        while !window.is_full() {
            match self.state {
                State::Part => self.start_part(input, window)?,
                State::Stored(0) => self.state = State::Part,
                State::Stored(left) => {
                    window.put(input.byte()?);
                    self.state = State::Stored(left - 1);
                }
                State::Coded => {
                    if self.lzma.fill(input, window)? {
                        self.state = State::Part;
                    }
                }
                State::Sum => {
                    self.add(window);
                    self.finish_block(input)?;
                    if self.start_block(input)? > window.history() {
                        return Err(Error::Memory);
                    }
                }
                State::End => break,
            }
        }
        self.add(window);
        Ok(())
    }

    fn add<M: DerefMut<Target = [u8]>>(&mut self, window: &mut Window<M>) {
        for part in window.fresh() {
            self.sum.add(part);
        }
    }

    fn start_part<S: Source, M: DerefMut<Target = [u8]>>(
        &mut self,
        input: &mut Input<S>,
        window: &mut Window<M>,
    ) -> Result<()> {
        let control = input.byte()?;
        if control == 0 {
            self.state = State::Sum;
            return Ok(());
        }
        if control == 1 || control >= 0xE0 {
            window.forget();
            self.needs_start = false;
        } else if self.needs_start {
            return Err(Error::Damaged);
        }
        let len = usize::from(u16::from_be_bytes(input.bytes()?)) + 1;
        if control < 0x80 {
            if control > 2 {
                return Err(Error::Damaged);
            }
            self.state = State::Stored(len);
            return Ok(());
        }
        let len = len + (usize::from(control & 0x1F) << 16);
        let packed = usize::from(u16::from_be_bytes(input.bytes()?)) + 1;
        let reset = control >> 5 & 3;
        if reset >= 2 {
            self.lzma.set_properties(input.byte()?)?;
            self.needs_properties = false;
        } else if self.needs_properties {
            return Err(Error::Damaged);
        }
        if reset >= 1 {
            self.lzma.reset();
        }
        self.lzma.start(input, packed, len)?;
        self.state = State::Coded;
        Ok(())
    }

    fn finish_block<S: Source>(&mut self, input: &mut Input<S>) -> Result<()> {
        while !(input.place() - self.block).is_multiple_of(4) {
            if input.byte()? != 0 {
                return Err(Error::Damaged);
            }
        }
        let good = match core::mem::replace(&mut self.sum, Sum::Skipped) {
            Sum::Crc32(sum) => input.bytes()? == (!sum).to_le_bytes(),
            Sum::Crc64(sum) => input.bytes()? == (!sum).to_le_bytes(),
            Sum::Sha256(sum) => input.bytes()? == sum.finish(),
            Sum::Skipped => {
                let len = match self.check {
                    0 => 0,
                    kind => 4 << ((kind - 1) / 3),
                };
                for _ in 0..len {
                    input.byte()?;
                }
                true
            }
        };
        good.then_some(()).ok_or(Error::Damaged)
    }
}
