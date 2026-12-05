//! Places the parts of an AArch64 program in memory.

use delta_abi::elf_machine::EM_AARCH64;
use elf_core::{ElfError, Program};

const PAGE: u64 = 4096;
/// Programs of the Deck edition are much smaller.
pub const MAX_IMAGE_BYTES: u64 = 16 * 1024 * 1024;

/// Where the program lies in guest memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image {
    pub entry: u64,
    /// First byte, on a page boundary.
    pub start: u64,
    /// End, on a page boundary.
    pub end: u64,
}

impl Image {
    /// Finds where the program goes. `Malformed` also for programs that are too big.
    pub fn of(elf: &[u8]) -> Result<Self, ElfError> {
        let program = Program::parse(elf, EM_AARCH64)?;
        let (mut start, mut end) = (u64::MAX, 0);
        for segment in program.segments() {
            let segment = segment?;
            start = start.min(segment.vaddr & !(PAGE - 1));
            let last = segment
                .vaddr
                .checked_add(segment.mem_size)
                .ok_or(ElfError::Malformed)?;
            end = end.max(last.div_ceil(PAGE) * PAGE);
        }
        if start >= end || end - start > MAX_IMAGE_BYTES || !(start..end).contains(&program.entry) {
            return Err(ElfError::Malformed);
        }
        Ok(Self {
            entry: program.entry,
            start,
            end,
        })
    }

    pub fn bytes(&self) -> usize {
        (self.end - self.start) as usize
    }

    /// Copies the program into `memory`, which holds `start..end` and is zero.
    pub fn load(&self, elf: &[u8], memory: &mut [u8]) -> Result<(), ElfError> {
        let program = Program::parse(elf, EM_AARCH64)?;
        for segment in program.segments() {
            let segment = segment?;
            let at = (segment.vaddr - self.start) as usize;
            memory
                .get_mut(at..at + segment.data.len())
                .ok_or(ElfError::Malformed)?
                .copy_from_slice(segment.data);
        }
        Ok(())
    }
}
