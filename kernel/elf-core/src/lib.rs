#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Parser for static ELF programs. The input is untrusted, so every access is bounds-checked.

const ET_EXEC: u16 = 2;
const PT_LOAD: u32 = 1;
const PF_X: u32 = 1;
const PF_W: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElfError {
    Malformed,
    /// Valid ELF for another CPU (its `e_machine`).
    OtherMachine(u16),
}

/// Part of the program to load at `vaddr`. Memory after `data` is zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment<'a> {
    pub vaddr: u64,
    pub mem_size: u64,
    pub data: &'a [u8],
    pub writable: bool,
    pub executable: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct Program<'a> {
    bytes: &'a [u8],
    is_64: bool,
    pub entry: u64,
    headers: u64,
    header_size: u64,
    header_count: u64,
}

impl<'a> Program<'a> {
    pub fn parse(bytes: &'a [u8], machine: u16) -> Result<Self, ElfError> {
        let little_endian = bytes.get(5) == Some(&1);
        if bytes.get(..4) != Some(b"\x7FELF") || !little_endian {
            return Err(ElfError::Malformed);
        }
        let is_64 = match bytes[4] {
            1 => false,
            2 => true,
            _ => return Err(ElfError::Malformed),
        };
        let found = half(bytes, 18)?;
        if found != machine {
            return Err(ElfError::OtherMachine(found));
        }
        if half(bytes, 16)? != ET_EXEC {
            return Err(ElfError::Malformed);
        }
        let (entry, headers, header_size) = if is_64 {
            (quad(bytes, 24)?, quad(bytes, 32)?, half(bytes, 54)?)
        } else {
            let entry = word(bytes, 24)?.into();
            (entry, word(bytes, 28)?.into(), half(bytes, 42)?)
        };
        Ok(Self {
            bytes,
            is_64,
            entry,
            headers,
            header_size: header_size.into(),
            header_count: half(bytes, if is_64 { 56 } else { 44 })?.into(),
        })
    }

    pub fn segments(&self) -> impl Iterator<Item = Result<Segment<'a>, ElfError>> {
        let program = *self;
        (0..self.header_count).filter_map(move |i| program.segment(i).transpose())
    }

    /// `None` for headers that load nothing.
    fn segment(&self, i: u64) -> Result<Option<Segment<'a>>, ElfError> {
        let start = (i * self.header_size)
            .checked_add(self.headers)
            .ok_or(ElfError::Malformed)?;
        let start = usize::try_from(start).map_err(|_| ElfError::Malformed)?;
        let header = self.bytes.get(start..).ok_or(ElfError::Malformed)?;
        let (flags, offset, vaddr, file_size, mem_size) = if self.is_64 {
            let offset = quad(header, 8)?;
            let vaddr = quad(header, 16)?;
            (
                word(header, 4)?,
                offset,
                vaddr,
                quad(header, 32)?,
                quad(header, 40)?,
            )
        } else {
            let offset = word(header, 4)?.into();
            let vaddr = word(header, 8)?.into();
            let file_size = word(header, 16)?.into();
            (
                word(header, 24)?,
                offset,
                vaddr,
                file_size,
                word(header, 20)?.into(),
            )
        };
        if word(header, 0)? != PT_LOAD || mem_size == 0 {
            return Ok(None);
        }
        let end = offset.checked_add(file_size).ok_or(ElfError::Malformed)?;
        let (Ok(offset), Ok(end)) = (usize::try_from(offset), usize::try_from(end)) else {
            return Err(ElfError::Malformed);
        };
        let data = self.bytes.get(offset..end).ok_or(ElfError::Malformed)?;
        if file_size > mem_size || vaddr.checked_add(mem_size).is_none() {
            return Err(ElfError::Malformed);
        }
        Ok(Some(Segment {
            vaddr,
            mem_size,
            data,
            writable: flags & PF_W != 0,
            executable: flags & PF_X != 0,
        }))
    }
}

fn field<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N], ElfError> {
    bytes
        .get(at..at + N)
        .and_then(|b| b.try_into().ok())
        .ok_or(ElfError::Malformed)
}

fn half(bytes: &[u8], at: usize) -> Result<u16, ElfError> {
    field(bytes, at).map(u16::from_le_bytes)
}

fn word(bytes: &[u8], at: usize) -> Result<u32, ElfError> {
    field(bytes, at).map(u32::from_le_bytes)
}

fn quad(bytes: &[u8], at: usize) -> Result<u64, ElfError> {
    field(bytes, at).map(u64::from_le_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const X86: u16 = 3;
    const X86_64: u16 = 62;

    /// One RX segment: 4 file bytes at `vaddr` 0x400000, 16 bytes in memory.
    fn elf(is_64: bool) -> Vec<u8> {
        let mut b = vec![0u8; 256];
        let mut put = |at: usize, bytes: &[u8]| b[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, &[0x7F, b'E', b'L', b'F', 1 + u8::from(is_64), 1]);
        put(16, &[2, 0, if is_64 { 62 } else { 3 }, 0]);
        put(24, &0x40_0000u32.to_le_bytes());
        put(if is_64 { 32 } else { 28 }, &[64]);
        put(if is_64 { 54 } else { 42 }, &[56, 0, 1, 0]);
        put(64, &[1]);
        let fields: [(usize, u32); 5] = if is_64 {
            [(4, 5), (8, 200), (16, 0x40_0000), (32, 4), (40, 16)]
        } else {
            [(24, 5), (4, 200), (8, 0x40_0000), (16, 4), (20, 16)]
        };
        for (at, value) in fields {
            put(64 + at, &value.to_le_bytes());
        }
        put(200, b"code");
        b
    }

    #[test]
    fn reads_both_classes() {
        for (is_64, machine) in [(false, X86), (true, X86_64)] {
            let bytes = elf(is_64);
            let program = Program::parse(&bytes, machine).unwrap();
            assert_eq!(program.entry, 0x40_0000);
            let segments: Vec<_> = program.segments().collect();
            let expected = Segment {
                vaddr: 0x40_0000,
                mem_size: 16,
                data: b"code",
                writable: false,
                executable: true,
            };
            assert_eq!(segments, [Ok(expected)]);
        }
    }

    #[test]
    fn names_the_other_machine() {
        let error = Program::parse(&elf(true), X86).unwrap_err();
        assert_eq!(error, ElfError::OtherMachine(X86_64));
    }

    /// Damaged files may be rejected or load less, but must never panic.
    #[test]
    fn survives_every_damaged_byte_and_length() {
        for (is_64, machine) in [(false, X86), (true, X86_64)] {
            let good = elf(is_64);
            for len in 0..good.len() {
                if let Ok(p) = Program::parse(&good[..len], machine) {
                    p.segments().for_each(drop);
                }
            }
            for at in 0..128 {
                for value in [0, 1, 0x7F, 0xFF] {
                    let mut bad = good.clone();
                    bad[at] = value;
                    if let Ok(p) = Program::parse(&bad, machine) {
                        p.segments().for_each(drop);
                    }
                }
            }
        }
    }
}
