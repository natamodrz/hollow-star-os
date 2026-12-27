//! Disks, partitions and errors.

use delta_abi::errno;

pub const SECTOR: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Io,
    NotFound,
    NotDir,
    IsDir,
    NotEmpty,
    /// The contents of the disk make no sense.
    Damaged,
    NoSpace,
    BadName,
    ReadOnly,
    Exists,
    /// Wrong password.
    Denied,
    /// The slow hash of a password is not known yet (see `accounts::Slow`).
    Later,
    /// A change of the accounts that is not allowed.
    Refused(crate::accounts::Refusal),
}

impl Error {
    /// Error code for programs. The codes without a name in `delta-abi` match Deck.
    pub const fn errno(self) -> isize {
        match self {
            Self::Io | Self::Damaged => errno::EIO,
            Self::NotFound => errno::ENOENT,
            Self::NotDir | Self::BadName => errno::EINVAL,
            Self::IsDir => -21,
            Self::Exists => -17,
            Self::NoSpace => -28,
            Self::ReadOnly => -30,
            Self::NotEmpty => -39,
            Self::Denied => -13,
            Self::Later => errno::EAGAIN,
            Self::Refused(refusal) => refusal.errno(),
        }
    }
}

pub type Result<T> = core::result::Result<T, Error>;

/// Disk with 512-byte sectors. Buffers hold whole sectors.
pub trait Disk {
    fn sectors(&self) -> u64;
    /// What the disk calls itself.
    fn name(&self) -> &str {
        ""
    }
    /// A CD or DVD drive, whose disc is read as a whole.
    fn is_disc(&self) -> bool {
        false
    }
    /// A memory card in a reader.
    fn is_card(&self) -> bool {
        false
    }
    fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()>;
    fn write(&mut self, lba: u64, data: &[u8]) -> Result<()>;
    /// Returns when everything written so far survives a power failure.
    fn flush(&mut self) -> Result<()>;
}

/// Zeros for [`write_zeros`].
static ZEROS: [u8; 32 * SECTOR] = [0; 32 * SECTOR];

/// Fills `count` sectors from `lba` on with zeros, several at once: on USB disks each write takes
/// long.
pub fn write_zeros(disk: &mut dyn Disk, mut lba: u64, count: u64) -> Result<()> {
    let end = lba + count;
    while lba < end {
        let sectors = (end - lba).min((ZEROS.len() / SECTOR) as u64);
        disk.write(lba, &ZEROS[..sectors as usize * SECTOR])?;
        lba += sectors;
    }
    Ok(())
}

/// Part of a disk that looks like a disk of its own.
pub struct Partition<'a> {
    pub disk: &'a mut dyn Disk,
    pub start: u64,
    pub sectors: u64,
}

impl<'a> Partition<'a> {
    /// All of `disk`.
    pub fn whole(disk: &'a mut dyn Disk) -> Self {
        let sectors = disk.sectors();
        Self {
            disk,
            start: 0,
            sectors,
        }
    }

    fn locate(&self, lba: u64, bytes: usize) -> Result<u64> {
        let end = lba.checked_add((bytes / SECTOR) as u64);
        if end.is_some_and(|end| end <= self.sectors) {
            Ok(self.start + lba)
        } else {
            Err(Error::Damaged)
        }
    }
}

impl Disk for Partition<'_> {
    fn sectors(&self) -> u64 {
        self.sectors
    }

    fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
        self.disk.read(self.locate(lba, data.len())?, data)
    }

    fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        self.disk.write(self.locate(lba, data.len())?, data)
    }

    fn flush(&mut self) -> Result<()> {
        self.disk.flush()
    }
}

/// A disk that ignores [`Disk::flush`].
pub struct Unflushed<'a>(pub &'a mut dyn Disk);

impl Disk for Unflushed<'_> {
    fn sectors(&self) -> u64 {
        self.0.sectors()
    }

    fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
        self.0.read(lba, data)
    }

    fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        self.0.write(lba, data)
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

const SLOTS: usize = 32;
const SLOT_SECTORS: u64 = 16;
const SLOT_BYTES: usize = SLOT_SECTORS as usize * SECTOR;
/// Memory needed by [`Cached`].
pub const CACHE_BYTES: usize = SLOTS * SLOT_BYTES;

/// Size of the parts of long reads that [`Cached::keep_large`] keeps.
pub const LARGE_BYTES: usize = 64 * 1024;
const LARGE_SECTORS: u64 = (LARGE_BYTES / SECTOR) as u64;
const LARGE_SLOTS: usize = 256;
/// Most memory for [`Cached::keep_large`].
pub const MOST_LARGE: usize = LARGE_SLOTS * LARGE_BYTES;

/// Keeps the contents of files, so that a program starts faster the second time.
struct Large<'a> {
    memory: &'a mut [u8],
    /// As in [`Cached`].
    slots: [(u64, u64); LARGE_SLOTS],
}

impl Large<'_> {
    /// Reads from the part `part` of [`LARGE_BYTES`], beginning `offset` bytes inside it.
    fn read(
        &mut self,
        disk: &mut dyn Disk,
        clock: u64,
        (part, offset): (u64, usize),
        data: &mut [u8],
    ) -> Result<()> {
        let lba = part * LARGE_SECTORS;
        if (part + 1) * LARGE_SECTORS > disk.sectors() {
            return disk.read(lba + (offset / SECTOR) as u64, data);
        }
        let used = (self.memory.len() / LARGE_BYTES).min(LARGE_SLOTS);
        let slots = &mut self.slots[..used];
        let known = slots.iter().position(|s| s.0 == part && s.1 != 0);
        let oldest = || (0..used).min_by_key(|slot| slots[*slot].1);
        let slot = known.or_else(oldest).ok_or(Error::Io)?;
        let kept = &mut self.memory[slot * LARGE_BYTES..][..LARGE_BYTES];
        if known.is_none() {
            slots[slot].1 = 0;
            disk.read(lba, kept)?;
        }
        slots[slot] = (part, clock);
        data.copy_from_slice(&kept[offset..offset + data.len()]);
        Ok(())
    }
}

/// Brings `data`, written to the disk at `lba`, to the parts of `size` bytes that are kept.
fn update(slots: &[(u64, u64)], memory: &mut [u8], size: usize, lba: u64, data: &[u8]) {
    let (start, end) = (lba as usize * SECTOR, lba as usize * SECTOR + data.len());
    for (slot, (part, used)) in slots.iter().enumerate() {
        let place = *part as usize * size;
        if *used != 0 && place < end && start < place + size {
            let (from, to) = (start.max(place), end.min(place + size));
            memory[slot * size..][from - place..to - place]
                .copy_from_slice(&data[from - start..to - start]);
        }
    }
}

/// Keeps recently read parts of a disk in memory. Writes go to the disk at once.
pub struct Cached<'a, D> {
    disk: D,
    large: Option<Large<'a>>,
    memory: &'a mut [u8],
    /// Number of the disk part in each slot and when it was used, `0` = empty.
    slots: [(u64, u64); SLOTS],
    clock: u64,
}

impl<'a, D: Disk> Cached<'a, D> {
    /// `memory` is [`CACHE_BYTES`] long.
    pub fn new(disk: D, memory: &'a mut [u8]) -> Self {
        assert_eq!(memory.len(), CACHE_BYTES);
        Self {
            disk,
            large: None,
            memory,
            slots: [(0, 0); SLOTS],
            clock: 0,
        }
    }

    /// Also keeps long reads, in `memory`: at most [`MOST_LARGE`] are used.
    pub fn keep_large(&mut self, memory: &'a mut [u8]) {
        self.large = Some(Large {
            memory,
            slots: [(0, 0); LARGE_SLOTS],
        });
    }

    /// Memory for another disk.
    pub fn into_memory(self) -> &'a mut [u8] {
        self.memory
    }

    pub fn disk(&self) -> &D {
        &self.disk
    }

    /// The disk, whose contents may change; everything kept in memory is forgotten.
    pub fn disk_mut(&mut self) -> &mut D {
        self.slots = [(0, 0); SLOTS];
        if let Some(large) = &mut self.large {
            large.slots = [(0, 0); LARGE_SLOTS];
        }
        &mut self.disk
    }

    /// Slot that holds `part`, after reading it if needed.
    fn load(&mut self, part: u64) -> Result<usize> {
        self.clock += 1;
        let known = self.slots.iter().position(|s| s.0 == part && s.1 != 0);
        let slot = match known {
            Some(slot) => slot,
            None => {
                let (slot, _) = (self.slots.iter().enumerate())
                    .min_by_key(|(_, (_, used))| *used)
                    .expect("there are slots");
                self.slots[slot].1 = 0;
                let data = &mut self.memory[slot * SLOT_BYTES..][..SLOT_BYTES];
                let lba = part * SLOT_SECTORS;
                match &mut self.large {
                    Some(large) => {
                        let offset = (lba % LARGE_SECTORS) as usize * SECTOR;
                        let place = (lba / LARGE_SECTORS, offset);
                        large.read(&mut self.disk, self.clock, place, data)?;
                    }
                    None => self.disk.read(lba, data)?,
                }
                slot
            }
        };
        self.slots[slot] = (part, self.clock);
        Ok(slot)
    }
}

impl<D: Disk> Disk for Cached<'_, D> {
    fn sectors(&self) -> u64 {
        self.disk.sectors()
    }

    fn name(&self) -> &str {
        self.disk.name()
    }

    fn is_disc(&self) -> bool {
        self.disk.is_disc()
    }

    fn is_card(&self) -> bool {
        self.disk.is_card()
    }

    fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
        let (part, offset) = (lba / SLOT_SECTORS, lba % SLOT_SECTORS);
        let offset = offset as usize * SECTOR;
        let complete = (part + 1) * SLOT_SECTORS <= self.sectors();
        if offset + data.len() > SLOT_BYTES || !complete {
            let Some(large) = &mut self.large else {
                return self.disk.read(lba, data);
            };
            let (mut lba, mut rest) = (lba, data);
            while !rest.is_empty() {
                let offset = (lba % LARGE_SECTORS) as usize * SECTOR;
                let count = rest.len().min(LARGE_BYTES - offset);
                let (now, later) = rest.split_at_mut(count);
                self.clock += 1;
                let place = (lba / LARGE_SECTORS, offset);
                large.read(&mut self.disk, self.clock, place, now)?;
                lba += (count / SECTOR) as u64;
                rest = later;
            }
            return Ok(());
        }
        let slot = self.load(part)?;
        data.copy_from_slice(&self.memory[slot * SLOT_BYTES + offset..][..data.len()]);
        Ok(())
    }

    fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        if let Err(error) = self.disk.write(lba, data) {
            // Nobody knows what is there now.
            self.disk_mut();
            return Err(error);
        }
        update(&self.slots, self.memory, SLOT_BYTES, lba, data);
        if let Some(large) = &mut self.large {
            update(&large.slots, large.memory, LARGE_BYTES, lba, data);
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        self.disk.flush()
    }
}

pub fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

pub fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from(u16_at(data, at)) | u32::from(u16_at(data, at + 2)) << 16
}

pub fn u64_at(data: &[u8], at: usize) -> u64 {
    u64::from(u32_at(data, at)) | u64::from(u32_at(data, at + 4)) << 32
}

/// Copies bytes to `at`.
pub fn put<const N: usize>(data: &mut [u8], at: usize, value: [u8; N]) {
    data[at..at + N].copy_from_slice(&value);
}
