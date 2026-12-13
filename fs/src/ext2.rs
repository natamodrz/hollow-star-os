//! Read-only ext2, and ext3 without pending changes in its journal.

use crate::disk::{Disk, Error, Result, SECTOR, u16_at, u32_at};
use crate::{Entry, FileSystem, Visit};

const MAX_BLOCK: usize = 4096;
const ROOT: u32 = 2;
const DIRECT: usize = 12;

const KIND_MASK: u16 = 0xF000;
const DIR: u16 = 0x4000;
const FILE: u16 = 0x8000;

/// Directory entries with a file type, the only incompatible feature supported here.
const FILE_TYPES: u32 = 0x2;

#[derive(Clone, Copy)]
pub struct Ext2 {
    block_bytes: usize,
    inodes_per_group: u32,
    inode_bytes: usize,
    descriptors: u64,
    free_blocks: u32,
    label: [u8; 16],
}

/// Called with each name and inode number of a directory.
type VisitInode<'a> = &'a mut dyn FnMut(&mut dyn Disk, &[u8], u32) -> Result<bool>;

struct Inode {
    mode: u16,
    size: u64,
    /// Direct blocks, then blocks that list further blocks over one, two and three levels.
    blocks: [u32; DIRECT + 3],
}

impl Inode {
    fn is_dir(&self) -> bool {
        self.mode & KIND_MASK == DIR
    }

    fn entry(&self) -> Entry {
        Entry {
            size: if self.is_dir() { 0 } else { self.size },
            is_dir: self.is_dir(),
        }
    }
}

impl Ext2 {
    pub fn mount(disk: &mut dyn Disk) -> Result<Self> {
        let mut data = [0; 2 * SECTOR];
        disk.read(2, &mut data)?;
        let scale = u32_at(&data, 24);
        let old = u32_at(&data, 76) == 0;
        let inode_bytes = if old {
            128
        } else {
            usize::from(u16_at(&data, 88))
        };
        let valid = u16_at(&data, 56) == 0xEF53
            && scale <= 2
            && u32_at(&data, 40) > 0
            && (128..=1024).contains(&inode_bytes)
            && inode_bytes.is_power_of_two()
            && (old || u32_at(&data, 96) & !FILE_TYPES == 0);
        if !valid {
            return Err(Error::Damaged);
        }
        let mut label = [0; 16];
        label.copy_from_slice(&data[120..136]);
        Ok(Self {
            label,
            block_bytes: 1024 << scale,
            inodes_per_group: u32_at(&data, 40),
            inode_bytes,
            descriptors: u64::from(u32_at(&data, 20)) + 1,
            free_blocks: u32_at(&data, 12),
        })
    }

    /// Reads the block that contains byte `at` of a table. Returns the offset in the block.
    fn read_table(
        &self,
        disk: &mut dyn Disk,
        table: u64,
        at: u64,
        data: &mut [u8; MAX_BLOCK],
    ) -> Result<usize> {
        let size = self.block_bytes as u64;
        self.read_block(disk, table + at / size, data)?;
        Ok((at % size) as usize)
    }

    fn read_block(
        &self,
        disk: &mut dyn Disk,
        block: u64,
        data: &mut [u8; MAX_BLOCK],
    ) -> Result<()> {
        let sectors = (self.block_bytes / SECTOR) as u64;
        disk.read(block * sectors, &mut data[..self.block_bytes])
    }

    fn inode(&self, disk: &mut dyn Disk, number: u32) -> Result<Inode> {
        let index = number.checked_sub(1).ok_or(Error::Damaged)?;
        let mut data = [0; MAX_BLOCK];
        let group = u64::from(index / self.inodes_per_group);
        let at = self.read_table(disk, self.descriptors, group * 32, &mut data)?;
        let table = u32_at(&data, at + 8).into();
        let index = u64::from(index % self.inodes_per_group);
        let at = self.read_table(disk, table, index * self.inode_bytes as u64, &mut data)?;
        let inode = &data[at..at + 128];
        let mode = u16_at(inode, 0);
        // Directories use the upper half for something else.
        let high = if mode & KIND_MASK == FILE {
            u32_at(inode, 108)
        } else {
            0
        };
        Ok(Inode {
            mode,
            size: u64::from(u32_at(inode, 4)) | u64::from(high) << 32,
            blocks: core::array::from_fn(|i| u32_at(inode, 40 + i * 4)),
        })
    }

    /// Disk block of block `index` in a file. `0` is a hole.
    fn locate(&self, disk: &mut dyn Disk, inode: &Inode, index: u64) -> Result<u32> {
        let Some(mut rest) = index.checked_sub(DIRECT as u64) else {
            return Ok(inode.blocks[index as usize]);
        };
        let per_block = self.block_bytes as u64 / 4;
        let mut covered = per_block;
        for level in 0..3 {
            if rest >= covered {
                rest -= covered;
                covered *= per_block;
                continue;
            }
            let mut block = inode.blocks[DIRECT + level];
            let mut data = [0; MAX_BLOCK];
            for _ in 0..=level {
                if block == 0 {
                    break;
                }
                covered /= per_block;
                self.read_block(disk, block.into(), &mut data)?;
                block = u32_at(&data, (rest / covered) as usize * 4);
                rest %= covered;
            }
            return Ok(block);
        }
        Err(Error::Damaged)
    }

    /// Calls `visit` with each name and inode number until it returns `false`.
    fn walk(&self, disk: &mut dyn Disk, dir: &Inode, visit: VisitInode) -> Result<()> {
        if !dir.is_dir() {
            return Err(Error::NotDir);
        }
        let mut data = [0; MAX_BLOCK];
        for index in 0..dir.size / self.block_bytes as u64 {
            let block = self.locate(disk, dir, index)?;
            self.read_block(disk, block.into(), &mut data)?;
            let mut rest = &data[..self.block_bytes];
            while rest.len() >= 8 {
                let len = usize::from(u16_at(rest, 4));
                let name_end = 8 + usize::from(rest[6]);
                if len < name_end || len > rest.len() {
                    return Err(Error::Damaged);
                }
                let name = &rest[8..name_end];
                let inode = u32_at(rest, 0);
                if inode != 0 && name != b"." && name != b".." && !visit(disk, name, inode)? {
                    return Ok(());
                }
                rest = &rest[len..];
            }
        }
        Ok(())
    }

    fn resolve(&self, disk: &mut dyn Disk, path: &str) -> Result<Inode> {
        let mut inode = self.inode(disk, ROOT)?;
        for wanted in path.split('/').filter(|n| !n.is_empty()) {
            let mut found = None;
            self.walk(disk, &inode, &mut |_, name, number| {
                if name == wanted.as_bytes() {
                    found = Some(number);
                }
                Ok(found.is_none())
            })?;
            inode = self.inode(disk, found.ok_or(Error::NotFound)?)?;
        }
        Ok(inode)
    }
}

impl FileSystem for Ext2 {
    fn name(&self) -> &'static str {
        "ext2"
    }

    fn writable(&self) -> bool {
        false
    }

    fn label(&self) -> &str {
        let end = self.label.iter().position(|b| *b == 0).unwrap_or(16);
        let label = core::str::from_utf8(&self.label[..end]).unwrap_or("");
        if label.contains(char::is_control) {
            ""
        } else {
            label
        }
    }

    fn free_bytes(&mut self, _: &mut dyn Disk) -> Result<u64> {
        Ok(u64::from(self.free_blocks) * self.block_bytes as u64)
    }

    fn stat(&mut self, disk: &mut dyn Disk, path: &str) -> Result<Entry> {
        Ok(self.resolve(disk, path)?.entry())
    }

    fn list(&mut self, disk: &mut dyn Disk, path: &str, visit: Visit) -> Result<()> {
        let dir = self.resolve(disk, path)?;
        self.walk(disk, &dir, &mut |disk, name, number| {
            let entry = self.inode(disk, number)?.entry();
            visit(core::str::from_utf8(name).unwrap_or("?"), entry);
            Ok(true)
        })
    }

    fn read(
        &mut self,
        disk: &mut dyn Disk,
        path: &str,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize> {
        let inode = self.resolve(disk, path)?;
        match inode.mode & KIND_MASK {
            FILE => {}
            DIR => return Err(Error::IsDir),
            _ => return Err(Error::ReadOnly), // links and devices
        }
        let len = inode.size.saturating_sub(offset).min(out.len() as u64) as usize;
        let size = self.block_bytes as u64;
        let mut data = [0; MAX_BLOCK];
        let mut done = 0;
        while done < len {
            let at = offset + done as u64;
            let skip = (at % size) as usize;
            let count = (len - done).min(self.block_bytes - skip);
            match self.locate(disk, &inode, at / size)? {
                0 => data.fill(0),
                block => self.read_block(disk, block.into(), &mut data)?,
            }
            out[done..done + count].copy_from_slice(&data[skip..skip + count]);
            done += count;
        }
        Ok(done)
    }
}
