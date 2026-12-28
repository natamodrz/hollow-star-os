//! Small writes that wait in memory, so that neighbours go to the disk together. Unpacking an archive
//! creates thousands of small files one behind the other, and each write of its own costs as much
//! as one of 64 KiB.

use crate::disk::{Disk, Result, SECTOR};

const BLOCK: usize = 4096;
const BLOCK_SECTORS: u64 = (BLOCK / SECTOR) as u64;
/// Blocks that can wait (512 KiB).
const MOST: usize = 128;
/// Longer pieces go to the disk at once, and shorter ones together up to this length. The disk
/// server takes no more than that in one request.
const TOGETHER: usize = 16;

/// All of it may be zero, which is [`Soon::EMPTY`].
pub struct Soon {
    /// Block of the disk for each part of `data`.
    blocks: [u64; MOST],
    data: [[u8; BLOCK]; MOST],
    len: usize,
    /// Neighbours in their order.
    run: [[u8; BLOCK]; TOGETHER],
    /// What waited got lost, although the disk had taken it. Until [`Soon::forget`], nothing works.
    failed: bool,
}

impl Soon {
    pub const EMPTY: Self = Self {
        blocks: [0; _],
        data: [[0; _]; _],
        len: 0,
        run: [[0; _]; _],
        failed: false,
    };

    pub fn is_empty(&self) -> bool {
        self.len == 0 && !self.failed
    }

    /// Forgets everything that waits.
    pub fn forget(&mut self) {
        self.len = 0;
        self.failed = false;
    }

    /// `disk` with what waits. [`Disk::flush`] writes all of it.
    pub fn on<'a>(&'a mut self, disk: &'a mut dyn Disk) -> Waits<'a> {
        Waits { disk, soon: self }
    }

    fn position(&self, block: u64) -> Option<usize> {
        self.blocks[..self.len].iter().rposition(|b| *b == block)
    }

    /// Writes what waits, from the beginning of the disk to its end.
    fn write(&mut self, disk: &mut dyn Disk) -> Result<()> {
        let len = core::mem::take(&mut self.len);
        let mut order: [u8; MOST] = core::array::from_fn(|i| i as u8);
        let order = &mut order[..len];
        order.sort_unstable_by_key(|i| self.blocks[usize::from(*i)]);
        let mut rest = &*order;
        while let Some(first) = rest.first() {
            let start = self.blocks[usize::from(*first)];
            let mut count = 0;
            for i in rest.iter().take(TOGETHER).map(|i| usize::from(*i)) {
                if self.blocks[i] != start + count as u64 {
                    break;
                }
                self.run[count] = self.data[i];
                count += 1;
            }
            let data = self.run[..count].as_flattened();
            if let Err(error) = disk.write(start * BLOCK_SECTORS, data) {
                self.failed = true;
                return Err(error);
            }
            rest = &rest[count..];
        }
        Ok(())
    }
}

/// See [`Soon::on`].
pub struct Waits<'a> {
    disk: &'a mut dyn Disk,
    soon: &'a mut Soon,
}

impl Waits<'_> {
    /// Gives the disk what waits, without waiting until it survives a power failure.
    pub fn write_all(&mut self) -> Result<()> {
        self.check()?;
        self.soon.write(self.disk)
    }

    /// See [`Soon::forget`].
    pub fn forget(&mut self) {
        self.soon.forget();
    }

    fn check(&self) -> Result<()> {
        match self.soon.failed {
            true => Err(crate::disk::Error::Io),
            false => Ok(()),
        }
    }
}

impl Disk for Waits<'_> {
    fn sectors(&self) -> u64 {
        self.disk.sectors()
    }

    fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
        self.check()?;
        let whole = lba.is_multiple_of(BLOCK_SECTORS);
        if whole
            && data.len() == BLOCK
            && let Some(i) = self.soon.position(lba / BLOCK_SECTORS)
        {
            data.copy_from_slice(&self.soon.data[i]);
            return Ok(());
        }
        self.disk.read(lba, data)?;
        // Where the blocks that wait are in `data`, in bytes.
        let start = lba * SECTOR as u64;
        let end = start + data.len() as u64;
        for (block, new) in self.soon.blocks[..self.soon.len]
            .iter()
            .zip(&self.soon.data)
        {
            let place = block * BLOCK as u64;
            let (from, to) = (place.max(start), (place + BLOCK as u64).min(end));
            if from < to {
                data[(from - start) as usize..(to - start) as usize]
                    .copy_from_slice(&new[(from - place) as usize..(to - place) as usize]);
            }
        }
        Ok(())
    }

    fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        self.check()?;
        let (blocks, rest) = data.as_chunks::<BLOCK>();
        let first = lba / BLOCK_SECTORS;
        if !lba.is_multiple_of(BLOCK_SECTORS) || !rest.is_empty() {
            self.soon.write(self.disk)?;
            return self.disk.write(lba, data);
        }
        if blocks.len() >= TOGETHER {
            // What waits for the same place is older.
            let mut i = 0;
            while i < self.soon.len {
                if (first..first + blocks.len() as u64).contains(&self.soon.blocks[i]) {
                    self.soon.len -= 1;
                    self.soon.blocks[i] = self.soon.blocks[self.soon.len];
                    self.soon.data[i] = self.soon.data[self.soon.len];
                } else {
                    i += 1;
                }
            }
            return self.disk.write(lba, data);
        }
        for (block, data) in (first..).zip(blocks) {
            let place = match self.soon.position(block) {
                Some(place) => place,
                None => {
                    if self.soon.len == MOST {
                        self.soon.write(self.disk)?;
                    }
                    self.soon.blocks[self.soon.len] = block;
                    self.soon.len += 1;
                    self.soon.len - 1
                }
            };
            self.soon.data[place] = *data;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        self.write_all()?;
        self.disk.flush()
    }
}
