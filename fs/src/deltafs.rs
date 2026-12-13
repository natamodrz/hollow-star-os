//! DeltaFS, the journaling file system shared with Hollow Star OS+. Its `fs/src/deltafs.rs`
//! defines the format.
//!
//! A change first writes file contents to free blocks, then all changed metadata to the journal.
//! Until the journal entry is complete, the old state stays valid.

use crate::disk::{Disk, Error, Result, SECTOR, put, u32_at, u64_at};
use crate::{Entry, FileSystem, Visit, split_path};

pub const BLOCK: usize = 4096;
const SECTORS_PER_BLOCK: u64 = (BLOCK / SECTOR) as u64;
const BITS_PER_BLOCK: u64 = BLOCK as u64 * 8;

pub const ROLE_SYSTEM: u32 = 1;
pub const ROLE_USER: u32 = 2;
/// A partition for files that the system does not need (Standard only), formatted in `Disks`.
pub const ROLE_DATA: u32 = 3;

const MAGIC: &[u8; 8] = b"DELTAFS1";
const SUPERBLOCK: usize = 148;
// Offsets in the superblock.
const VERSION: usize = 8;
const BLOCK_SIZE: usize = 12;
const TOTAL: usize = 16;
const FREE: usize = 24;
const JOURNAL: usize = 32;
const JOURNAL_LEN: usize = 40;
const BITMAP: usize = 48;
const BITMAP_LEN: usize = 56;
const INODES: usize = 64;
const INODES_LEN: usize = 72;
const DATA: usize = 80;
const INODE_COUNT: usize = 88;
const SEQUENCE: usize = 96;
const ROLE: usize = 104;
const LABEL: usize = 112;
const CHECKSUM: usize = 144;

const TRANSACTION: &[u8; 4] = b"DLTX";
const COMMITTED: u32 = 2;
const MAX_JOURNAL_BLOCKS: usize = 12;
/// Enough for the superblock, inodes, names and bitmaps of the largest change.
const CHANGE_BLOCKS: usize = 8;

const UNUSED: u8 = 0;
const FILE: u8 = 1;
const DIR: u8 = 2;
/// Directory with an application.
const APP: u8 = 3;

const INODE_BYTES: usize = 128;
const INODES_PER_BLOCK: u64 = (BLOCK / INODE_BYTES) as u64;
const EXTENTS: usize = 6;
const ROOT: u64 = 1;

const NAME_BYTES: usize = 128;
pub const MAX_NAME: usize = 118;

type Block = [u8; BLOCK];

fn read_block(disk: &mut dyn Disk, block: u64, data: &mut Block) -> Result<()> {
    disk.read(block.saturating_mul(SECTORS_PER_BLOCK), data)
}

fn write_block(disk: &mut dyn Disk, block: u64, data: &Block) -> Result<()> {
    disk.write(block.saturating_mul(SECTORS_PER_BLOCK), data)
}

#[derive(Debug, Clone, Copy)]
struct Inode {
    id: u64,
    kind: u8,
    mode: u32,
    size: u64,
    /// First block and number of blocks.
    extents: [(u64, u32); EXTENTS],
    extent_count: usize,
    content_type: [u8; 32],
}

impl Inode {
    fn new(id: u64, kind: u8, start: u64, blocks: u32) -> Self {
        let mut extents = [(0, 0); EXTENTS];
        extents[0] = (start, blocks);
        Self {
            id,
            kind,
            mode: if kind == FILE { 0o644 } else { 0o755 },
            size: 0,
            extents,
            extent_count: 1,
            content_type: [0; 32],
        }
    }

    fn decode(data: &[u8]) -> Self {
        let mut content_type = [0; 32];
        content_type.copy_from_slice(&data[96..128]);
        Self {
            id: u64_at(data, 0),
            kind: data[8],
            mode: u32_at(data, 12),
            size: u64_at(data, 16),
            extents: core::array::from_fn(|i| (u64_at(data, 24 + i * 8), u32_at(data, 72 + i * 4))),
            extent_count: usize::from(data[9]).min(EXTENTS),
            content_type,
        }
    }

    fn encode(&self, data: &mut [u8]) {
        data.fill(0);
        put(data, 0, self.id.to_le_bytes());
        data[8] = self.kind;
        data[9] = self.extent_count as u8;
        put(data, 12, self.mode.to_le_bytes());
        put(data, 16, self.size.to_le_bytes());
        for (i, (start, blocks)) in self.extents.iter().enumerate() {
            put(data, 24 + i * 8, start.to_le_bytes());
            put(data, 72 + i * 4, blocks.to_le_bytes());
        }
        put(data, 96, self.content_type);
    }

    fn is_dir(&self) -> bool {
        matches!(self.kind, DIR | APP)
    }

    fn extents(&self) -> &[(u64, u32)] {
        &self.extents[..self.extent_count]
    }

    fn blocks(&self) -> impl Iterator<Item = u64> {
        let extents = self.extents.into_iter().take(self.extent_count);
        extents.flat_map(|(start, blocks)| (0..u64::from(blocks)).map(move |i| start + i))
    }

    fn entry(&self) -> Entry {
        Entry {
            size: if self.is_dir() { 0 } else { self.size },
            is_dir: self.is_dir(),
        }
    }
}

/// Directory entry. The name is empty if the entry is unused.
struct Name<'a> {
    inode: u64,
    name: &'a [u8],
}

fn names(block: &Block) -> impl Iterator<Item = Name<'_>> {
    block.as_chunks::<NAME_BYTES>().0.iter().map(|data| {
        let inode = u64_at(data, 0);
        let len = if inode == 0 { 0 } else { usize::from(data[9]) };
        Name {
            inode,
            name: &data[10..10 + len.min(MAX_NAME)],
        }
    })
}

#[derive(Clone, Copy)]
pub struct DeltaFs {
    superblock: [u8; SUPERBLOCK],
}

impl DeltaFs {
    /// Mounts the file system and finishes a change that was interrupted.
    pub fn mount(disk: &mut dyn Disk) -> Result<Self> {
        let mut fs = Self::load(disk)?;
        if fs.replay(disk)? {
            fs = Self::load(disk)?;
        }
        Ok(fs)
    }

    fn load(disk: &mut dyn Disk) -> Result<Self> {
        let mut block = [0; BLOCK];
        read_block(disk, 0, &mut block)?;
        let mut superblock = [0; SUPERBLOCK];
        superblock.copy_from_slice(&block[..SUPERBLOCK]);
        let fs = Self { superblock };
        let valid = block.starts_with(MAGIC)
            && matches!(u32_at(&block, VERSION), 1 | 2)
            && u32_at(&block, BLOCK_SIZE) as usize == BLOCK
            && u32_at(&block, CHECKSUM) == !crc32(!0, &block[..CHECKSUM])
            && fs.get(TOTAL) <= disk.sectors() / SECTORS_PER_BLOCK
            && fs.get(BITMAP_LEN) > 0
            && fs.get(BITMAP_LEN) <= fs.get(TOTAL);
        if valid { Ok(fs) } else { Err(Error::Damaged) }
    }

    /// Creates an empty file system on the whole disk.
    pub fn format(disk: &mut dyn Disk, role: u32, label: &str) -> Result<()> {
        const JOURNAL_BLOCKS: u64 = 16;
        let total = disk.sectors() / SECTORS_PER_BLOCK;
        let bitmap = 1 + JOURNAL_BLOCKS;
        let inodes = bitmap + total.div_ceil(BITS_PER_BLOCK);
        // One inode for 16 KiB, but at most 262144 (a large music collection fits).
        let inode_blocks = (total / 4 / INODES_PER_BLOCK).clamp(4, 8192);
        let data = inodes + inode_blocks;
        // Everything before `data`, and the first block of the root directory.
        let used = data + 1;
        if total <= used {
            return Err(Error::NoSpace);
        }

        let mut fs = Self {
            superblock: [0; SUPERBLOCK],
        };
        put(&mut fs.superblock, 0, *MAGIC);
        put(&mut fs.superblock, VERSION, 1u32.to_le_bytes());
        put(&mut fs.superblock, BLOCK_SIZE, (BLOCK as u32).to_le_bytes());
        for (field, value) in [
            (TOTAL, total),
            (FREE, total - used),
            (JOURNAL, 1),
            (JOURNAL_LEN, JOURNAL_BLOCKS),
            (BITMAP, bitmap),
            (BITMAP_LEN, inodes - bitmap),
            (INODES, inodes),
            (INODES_LEN, inode_blocks),
            (DATA, data),
            (INODE_COUNT, inode_blocks * INODES_PER_BLOCK),
        ] {
            fs.set(field, value);
        }
        put(&mut fs.superblock, ROLE, role.to_le_bytes());
        let label = &label.as_bytes()[..label.len().min(31)];
        fs.superblock[LABEL..LABEL + label.len()].copy_from_slice(label);

        let mut block = [0; BLOCK];
        // An interrupted format must not leave an old superblock behind.
        crate::disk::write_zeros(disk, 0, used * SECTORS_PER_BLOCK)?;
        for i in 0..used.div_ceil(BITS_PER_BLOCK) {
            for bit in 0..(used - i * BITS_PER_BLOCK).min(BITS_PER_BLOCK) as usize {
                block[bit / 8] |= 1 << (bit % 8);
            }
            write_block(disk, bitmap + i, &block)?;
            block.fill(0);
        }
        Inode::new(ROOT, DIR, data, 1).encode(&mut block[..INODE_BYTES]);
        write_block(disk, inodes, &block)?;
        disk.flush()?;
        block.fill(0);
        fs.seal();
        block[..SUPERBLOCK].copy_from_slice(&fs.superblock);
        write_block(disk, 0, &block)?;
        disk.flush()
    }

    pub fn role(&self) -> u32 {
        u32_at(&self.superblock, ROLE)
    }

    fn get(&self, field: usize) -> u64 {
        u64_at(&self.superblock, field)
    }

    fn set(&mut self, field: usize, value: u64) {
        put(&mut self.superblock, field, value.to_le_bytes());
    }

    fn seal(&mut self) {
        let checksum = !crc32(!0, &self.superblock[..CHECKSUM]);
        put(&mut self.superblock, CHECKSUM, checksum.to_le_bytes());
    }

    /// Repeats a committed change. Returns `false` if there is none.
    fn replay(&self, disk: &mut dyn Disk) -> Result<bool> {
        let journal = self.get(JOURNAL);
        let mut header = [0; BLOCK];
        read_block(disk, journal, &mut header)?;
        let count = u32_at(&header, 16) as usize;
        if !header.starts_with(TRANSACTION)
            || u32_at(&header, 4) != COMMITTED
            || count > MAX_JOURNAL_BLOCKS
        {
            return Ok(false);
        }
        let mut data = [0; BLOCK];
        let mut checksum = crc32(!0, &header[16..20]);
        checksum = crc32(checksum, &header[24..24 + count * 8]);
        for i in 0..count {
            read_block(disk, journal + 1 + i as u64, &mut data)?;
            checksum = crc32(checksum, &data);
        }
        if !checksum != u32_at(&header, 20) {
            return Ok(false); // The power failed before the journal was complete.
        }
        for i in 0..count {
            read_block(disk, journal + 1 + i as u64, &mut data)?;
            write_block(disk, u64_at(&header, 24 + i * 8), &data)?;
        }
        finish_journal(disk, journal, &mut header)?;
        Ok(true)
    }

    /// Bitmap block and bit that belong to `block`. Beyond the main bitmap, every group of
    /// `BITS_PER_BLOCK` blocks begins with its own bitmap block.
    fn bitmap_position(&self, block: u64) -> (u64, usize) {
        let covered = self.get(BITMAP_LEN) * BITS_PER_BLOCK;
        let bit = (block % BITS_PER_BLOCK) as usize;
        if block < covered {
            (self.get(BITMAP) + block / BITS_PER_BLOCK, bit)
        } else {
            (block - block % BITS_PER_BLOCK, bit)
        }
    }

    fn inode_position(&self, id: u64) -> Result<(u64, usize)> {
        if id == 0 || id > self.get(INODE_COUNT) {
            return Err(Error::Damaged);
        }
        let index = id - 1;
        let offset = (index % INODES_PER_BLOCK) as usize * INODE_BYTES;
        Ok((self.get(INODES) + index / INODES_PER_BLOCK, offset))
    }

    fn inode(&self, disk: &mut dyn Disk, id: u64) -> Result<Inode> {
        let (block, offset) = self.inode_position(id)?;
        let mut data = [0; BLOCK];
        read_block(disk, block, &mut data)?;
        let inode = Inode::decode(&data[offset..offset + INODE_BYTES]);
        if inode.kind == UNUSED {
            return Err(Error::Damaged);
        }
        Ok(inode)
    }

    fn resolve(&self, disk: &mut dyn Disk, path: &str) -> Result<Inode> {
        let mut inode = self.inode(disk, ROOT)?;
        for name in path.split('/').filter(|n| !n.is_empty()) {
            let (id, _) = self.find(disk, &inode, name)?.ok_or(Error::NotFound)?;
            inode = self.inode(disk, id)?;
        }
        Ok(inode)
    }

    /// Finds `name` in a directory. Returns its inode, and the block and offset of the entry.
    fn find(
        &self,
        disk: &mut dyn Disk,
        dir: &Inode,
        name: &str,
    ) -> Result<Option<(u64, (u64, usize))>> {
        if !dir.is_dir() {
            return Err(Error::NotDir);
        }
        let mut data = [0; BLOCK];
        for block in dir.blocks() {
            read_block(disk, block, &mut data)?;
            for (i, entry) in names(&data).enumerate() {
                if entry.name == name.as_bytes() {
                    return Ok(Some((entry.inode, (block, i * NAME_BYTES))));
                }
            }
        }
        Ok(None)
    }

    /// The parent directory and the last name of a path that will be created.
    fn parent<'p>(&self, disk: &mut dyn Disk, path: &'p str) -> Result<(Inode, &'p str)> {
        let (parent, name) = split_path(path)?;
        if name.len() > MAX_NAME {
            return Err(Error::BadName);
        }
        let parent = self.resolve(disk, parent)?;
        if parent.is_dir() {
            Ok((parent, name))
        } else {
            Err(Error::NotDir)
        }
    }

    /// Creates or replaces a file of `size` bytes, with `data` or with contents written later.
    fn store(
        &mut self,
        disk: &mut dyn Disk,
        path: &str,
        size: u64,
        data: Option<&[u8]>,
    ) -> Result<()> {
        let (parent, name) = self.parent(disk, path)?;
        let old = match self.find(disk, &parent, name)? {
            Some((id, _)) => Some(self.inode(disk, id)?),
            None => None,
        };
        if old.is_some_and(|old| old.is_dir()) {
            return Err(Error::IsDir);
        }

        let mut change = Change::new(*self, disk);
        let blocks =
            u32::try_from(size.div_ceil(BLOCK as u64).max(1)).map_err(|_| Error::NoSpace)?;
        // The old blocks are still in use here, so they cannot be overwritten.
        let start = change.allocate(blocks)?;
        if let Some(data) = data {
            let whole = data.len() - data.len() % BLOCK;
            if whole > 0 {
                change
                    .disk
                    .write(start * SECTORS_PER_BLOCK, &data[..whole])?;
            }
            if whole < data.len() {
                let mut last = [0; BLOCK];
                last[..data.len() - whole].copy_from_slice(&data[whole..]);
                write_block(change.disk, start + (whole / BLOCK) as u64, &last)?;
            }
        }

        let id = match &old {
            Some(old) => {
                change.release(old)?;
                old.id
            }
            None => change.free_inode()?,
        };
        let mut inode = Inode::new(id, FILE, start, blocks);
        inode.size = size;
        let kind: &[u8] = match name.rsplit_once('.') {
            Some((_, "md")) => b"text/markdown",
            Some((_, "wav")) => b"audio/wav",
            _ => b"application/octet-stream",
        };
        inode.content_type[..kind.len()].copy_from_slice(kind);
        change.put_inode(&inode)?;
        if old.is_none() {
            change.add_name(parent, &inode, name)?;
        }
        *self = change.commit()?;
        Ok(())
    }
}

impl FileSystem for DeltaFs {
    fn name(&self) -> &'static str {
        "DeltaFS"
    }

    fn writable(&self) -> bool {
        true
    }

    fn free_bytes(&mut self, _: &mut dyn Disk) -> Result<u64> {
        Ok(self.get(FREE) * BLOCK as u64)
    }

    fn stat(&mut self, disk: &mut dyn Disk, path: &str) -> Result<Entry> {
        Ok(self.resolve(disk, path)?.entry())
    }

    fn list(&mut self, disk: &mut dyn Disk, path: &str, visit: Visit) -> Result<()> {
        let dir = self.resolve(disk, path)?;
        if !dir.is_dir() {
            return Err(Error::NotDir);
        }
        let mut data = [0; BLOCK];
        for block in dir.blocks() {
            read_block(disk, block, &mut data)?;
            for entry in names(&data).filter(|e| !e.name.is_empty()) {
                let inode = self.inode(disk, entry.inode)?;
                visit(
                    core::str::from_utf8(entry.name).unwrap_or("?"),
                    inode.entry(),
                );
            }
        }
        Ok(())
    }

    fn read(
        &mut self,
        disk: &mut dyn Disk,
        path: &str,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize> {
        let inode = self.resolve(disk, path)?;
        if inode.is_dir() {
            return Err(Error::IsDir);
        }
        let len = inode.size.saturating_sub(offset).min(out.len() as u64) as usize;
        let (mut done, mut extent_start) = (0, 0);
        for &(start, blocks) in inode.extents() {
            let bytes = u64::from(blocks) * BLOCK as u64;
            while done < len && offset + (done as u64) < extent_start + bytes {
                let inside = offset + done as u64 - extent_start;
                let block = start + inside / BLOCK as u64;
                let skip = (inside % BLOCK as u64) as usize;
                let rest = ((bytes - inside) as usize).min(len - done);
                let part = &mut out[done..done + rest];
                if skip == 0 && rest >= BLOCK {
                    // Whole blocks go directly to the caller.
                    let whole = rest - rest % BLOCK;
                    disk.read(block * SECTORS_PER_BLOCK, &mut part[..whole])?;
                    done += whole;
                } else {
                    let mut data = [0; BLOCK];
                    read_block(disk, block, &mut data)?;
                    let count = rest.min(BLOCK - skip);
                    part[..count].copy_from_slice(&data[skip..skip + count]);
                    done += count;
                }
            }
            extent_start += bytes;
        }
        Ok(done)
    }

    fn write(&mut self, disk: &mut dyn Disk, path: &str, data: &[u8]) -> Result<()> {
        self.store(disk, path, data.len() as u64, Some(data))
    }

    fn create(&mut self, disk: &mut dyn Disk, path: &str, size: u64) -> Result<()> {
        self.store(disk, path, size, None)
    }

    fn write_at(
        &mut self,
        disk: &mut dyn Disk,
        path: &str,
        offset: u64,
        data: &[u8],
    ) -> Result<()> {
        let inode = self.resolve(disk, path)?;
        if inode.is_dir() {
            return Err(Error::IsDir);
        }
        let end = offset + data.len() as u64;
        if !offset.is_multiple_of(BLOCK as u64) || end > inode.size {
            return Err(Error::BadName);
        }
        let (mut done, mut extent_start) = (0, 0);
        for &(start, blocks) in inode.extents() {
            let bytes = u64::from(blocks) * BLOCK as u64;
            let at = offset + done as u64;
            if done < data.len() && at < extent_start + bytes {
                let block = start + (at - extent_start) / BLOCK as u64;
                let count = ((extent_start + bytes - at) as usize).min(data.len() - done);
                let part = &data[done..done + count];
                let whole = count - count % BLOCK;
                if whole > 0 {
                    disk.write(block * SECTORS_PER_BLOCK, &part[..whole])?;
                }
                if whole < count {
                    // The end of the file: the rest of its last block is not part of it.
                    let mut last = [0; BLOCK];
                    last[..count - whole].copy_from_slice(&part[whole..]);
                    write_block(disk, block + (whole / BLOCK) as u64, &last)?;
                }
                done += count;
            }
            extent_start += bytes;
        }
        disk.flush()
    }

    fn label(&self) -> &str {
        let label = &self.superblock[LABEL..CHECKSUM];
        let end = label.iter().position(|b| *b == 0).unwrap_or(label.len());
        let label = core::str::from_utf8(&label[..end]).unwrap_or("");
        if label.contains(char::is_control) {
            ""
        } else {
            label
        }
    }

    fn set_label(&mut self, disk: &mut dyn Disk, label: &str) -> Result<()> {
        let mut end = label.len().min(CHECKSUM - LABEL - 1);
        while !label.is_char_boundary(end) {
            end -= 1;
        }
        let mut change = Change::new(*self, disk);
        let field = &mut change.fs.superblock[LABEL..CHECKSUM];
        field.fill(0);
        field[..end].copy_from_slice(&label.as_bytes()[..end]);
        *self = change.commit()?;
        Ok(())
    }

    fn make_dir(&mut self, disk: &mut dyn Disk, path: &str) -> Result<()> {
        let (parent, name) = self.parent(disk, path)?;
        if let Some((id, _)) = self.find(disk, &parent, name)? {
            let exists = self.inode(disk, id)?.is_dir();
            return if exists { Ok(()) } else { Err(Error::NotDir) };
        }
        let mut change = Change::new(*self, disk);
        let start = change.allocate(1)?;
        write_block(change.disk, start, &[0; BLOCK])?;
        let kind = if name.ends_with(".hsapp") { APP } else { DIR };
        let mut inode = Inode::new(change.free_inode()?, kind, start, 1);
        if kind == APP {
            put(&mut inode.content_type, 0, *b"application/x-hsapp");
        }
        change.put_inode(&inode)?;
        change.add_name(parent, &inode, name)?;
        *self = change.commit()?;
        Ok(())
    }

    fn remove(&mut self, disk: &mut dyn Disk, path: &str) -> Result<()> {
        let (parent, name) = self.parent(disk, path)?;
        let (id, (block, offset)) = self.find(disk, &parent, name)?.ok_or(Error::NotFound)?;
        let inode = self.inode(disk, id)?;
        if inode.is_dir() {
            let mut data = [0; BLOCK];
            for block in inode.blocks() {
                read_block(disk, block, &mut data)?;
                if names(&data).any(|entry| entry.inode != 0) {
                    return Err(Error::NotEmpty);
                }
            }
        }
        let mut change = Change::new(*self, disk);
        change.release(&inode)?;
        change.block(block)?[offset..offset + NAME_BYTES].fill(0);
        let (block, offset) = self.inode_position(id)?;
        change.block(block)?[offset..offset + INODE_BYTES].fill(0);
        *self = change.commit()?;
        Ok(())
    }

    fn rename(&mut self, disk: &mut dyn Disk, from: &str, to: &str) -> Result<()> {
        let (parent, name) = self.parent(disk, from)?;
        let (id, (block, offset)) = self.find(disk, &parent, name)?.ok_or(Error::NotFound)?;
        let (target, new_name) = self.parent(disk, to)?;
        if self.find(disk, &target, new_name)?.is_some() {
            return Err(Error::Exists);
        }
        // A directory cannot be moved into itself.
        let parts = |path| str::split(path, '/').filter(|n| !n.is_empty());
        if parts(from).eq(parts(to).take(parts(from).count())) {
            return Err(Error::BadName);
        }
        let inode = self.inode(disk, id)?;
        let mut change = Change::new(*self, disk);
        change.block(block)?[offset..offset + NAME_BYTES].fill(0);
        change.add_name(target, &inode, new_name)?;
        *self = change.commit()?;
        Ok(())
    }
}

/// Metadata blocks of one change, written together.
struct Change<'a> {
    fs: DeltaFs,
    disk: &'a mut dyn Disk,
    targets: [u64; CHANGE_BLOCKS],
    data: [Block; CHANGE_BLOCKS],
    len: usize,
}

impl<'a> Change<'a> {
    fn new(fs: DeltaFs, disk: &'a mut dyn Disk) -> Self {
        Self {
            fs,
            disk,
            targets: [0; CHANGE_BLOCKS],
            data: [[0; BLOCK]; CHANGE_BLOCKS],
            len: 0,
        }
    }

    /// Metadata block to be changed.
    fn block(&mut self, block: u64) -> Result<&mut Block> {
        let known = self.targets[..self.len].iter().position(|t| *t == block);
        let index = match known {
            Some(index) => index,
            None => {
                if self.len == CHANGE_BLOCKS {
                    return Err(Error::NoSpace);
                }
                read_block(self.disk, block, &mut self.data[self.len])?;
                self.targets[self.len] = block;
                self.len += 1;
                self.len - 1
            }
        };
        Ok(&mut self.data[index])
    }

    /// Reads a metadata block including the changes made so far.
    fn view(&mut self, block: u64, out: &mut Block) -> Result<()> {
        match self.targets[..self.len].iter().position(|t| *t == block) {
            Some(index) => {
                *out = self.data[index];
                Ok(())
            }
            None => read_block(self.disk, block, out),
        }
    }

    /// Finds and marks consecutive free blocks.
    fn allocate(&mut self, blocks: u32) -> Result<u64> {
        let (mut bitmap, mut loaded) = ([0; BLOCK], 0);
        let mut found = 0;
        let mut block = self.fs.get(DATA);
        while block < self.fs.get(TOTAL) {
            let (position, bit) = self.fs.bitmap_position(block);
            if position != loaded {
                self.view(position, &mut bitmap)?;
                loaded = position;
            }
            if bit % 8 == 0 && bitmap[bit / 8] == 0xFF {
                found = 0;
                block += 8;
                continue;
            }
            block += 1;
            let free = bitmap[bit / 8] >> (bit % 8) & 1 == 0;
            found = if free { found + 1 } else { 0 };
            if found == blocks {
                let start = block - u64::from(blocks);
                self.mark(start, blocks, true)?;
                return Ok(start);
            }
        }
        Err(Error::NoSpace)
    }

    fn mark(&mut self, start: u64, blocks: u32, used: bool) -> Result<()> {
        let end = start.saturating_add(blocks.into());
        if start < self.fs.get(DATA) || end > self.fs.get(TOTAL) {
            return Err(Error::Damaged);
        }
        for block in start..end {
            let (position, bit) = self.fs.bitmap_position(block);
            let byte = &mut self.block(position)?[bit / 8];
            let mask = 1 << (bit % 8);
            *byte = if used { *byte | mask } else { *byte & !mask };
        }
        let free = self.fs.get(FREE);
        let blocks = u64::from(blocks);
        let free = if used {
            free.saturating_sub(blocks)
        } else {
            free + blocks
        };
        self.fs.set(FREE, free);
        Ok(())
    }

    fn release(&mut self, inode: &Inode) -> Result<()> {
        for &(start, blocks) in inode.extents() {
            if blocks > 0 {
                self.mark(start, blocks, false)?;
            }
        }
        Ok(())
    }

    fn free_inode(&mut self) -> Result<u64> {
        let mut data = [0; BLOCK];
        for i in 0..self.fs.get(INODE_COUNT).div_ceil(INODES_PER_BLOCK) {
            self.view(self.fs.get(INODES) + i, &mut data)?;
            let mut inodes = data.as_chunks::<INODE_BYTES>().0.iter();
            if let Some(index) = inodes.position(|inode| inode[8] == UNUSED) {
                let id = i * INODES_PER_BLOCK + index as u64 + 1;
                return if id <= self.fs.get(INODE_COUNT) {
                    Ok(id)
                } else {
                    Err(Error::NoSpace)
                };
            }
        }
        Err(Error::NoSpace)
    }

    fn put_inode(&mut self, inode: &Inode) -> Result<()> {
        let (block, offset) = self.fs.inode_position(inode.id)?;
        inode.encode(&mut self.block(block)?[offset..offset + INODE_BYTES]);
        Ok(())
    }

    /// Adds a directory entry. Full directories double their size.
    fn add_name(&mut self, mut dir: Inode, inode: &Inode, name: &str) -> Result<()> {
        let mut data = [0; BLOCK];
        let mut place = None;
        for block in dir.blocks() {
            self.view(block, &mut data)?;
            if let Some(index) = names(&data).position(|entry| entry.inode == 0) {
                place = Some((block, index * NAME_BYTES));
                break;
            }
        }
        let (block, offset) = match place {
            Some(place) => place,
            None if dir.extent_count < EXTENTS => {
                // Each new part holds twice the parts before it: six parts hold 7776 names.
                let blocks = (2 * dir.blocks().count()).max(1) as u32;
                let start = self.allocate(blocks)?;
                for i in 0..u64::from(blocks) {
                    write_block(self.disk, start + i, &[0; BLOCK])?;
                }
                dir.extents[dir.extent_count] = (start, blocks);
                dir.extent_count += 1;
                self.put_inode(&dir)?;
                (start, 0)
            }
            None => return Err(Error::NoSpace),
        };
        let entry = &mut self.block(block)?[offset..offset + NAME_BYTES];
        entry.fill(0);
        put(entry, 0, inode.id.to_le_bytes());
        entry[8] = inode.kind;
        entry[9] = name.len() as u8;
        entry[10..10 + name.len()].copy_from_slice(name.as_bytes());
        Ok(())
    }

    /// Makes the change permanent and returns the new state of the file system.
    fn commit(&mut self) -> Result<DeltaFs> {
        self.fs.set(SEQUENCE, self.fs.get(SEQUENCE) + 1);
        self.fs.seal();
        let superblock = self.fs.superblock;
        self.block(0)?[..SUPERBLOCK].copy_from_slice(&superblock);

        let mut header = [0; BLOCK];
        put(&mut header, 0, *TRANSACTION);
        put(&mut header, 4, COMMITTED.to_le_bytes());
        put(&mut header, 8, self.fs.get(SEQUENCE).to_le_bytes());
        put(&mut header, 16, (self.len as u32).to_le_bytes());
        for (i, target) in self.targets[..self.len].iter().enumerate() {
            put(&mut header, 24 + i * 8, target.to_le_bytes());
        }
        let journal = self.fs.get(JOURNAL);
        if self.fs.get(JOURNAL_LEN) <= self.len as u64 {
            return Err(Error::NoSpace);
        }
        let mut checksum = crc32(!0, &header[16..20]);
        checksum = crc32(checksum, &header[24..24 + self.len * 8]);
        for (i, data) in self.data[..self.len].iter().enumerate() {
            checksum = crc32(checksum, data);
            write_block(self.disk, journal + 1 + i as u64, data)?;
        }
        put(&mut header, 20, (!checksum).to_le_bytes());
        // File contents must reach the disk before the journal refers to them.
        self.disk.flush()?;
        write_block(self.disk, journal, &header)?;
        self.disk.flush()?;

        for (target, data) in self.targets.iter().zip(&self.data).take(self.len) {
            write_block(self.disk, *target, data)?;
        }
        finish_journal(self.disk, journal, &mut header)?;
        Ok(self.fs)
    }
}

/// Marks the journal as done, after its blocks have reached their places.
fn finish_journal(disk: &mut dyn Disk, journal: u64, header: &mut Block) -> Result<()> {
    disk.flush()?;
    put(header, 4, 0u32.to_le_bytes());
    write_block(disk, journal, header)?;
    disk.flush()
}

/// Continues a checksum. Start with `!0` and invert the result.
pub fn crc32(mut crc: u32, data: &[u8]) -> u32 {
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = crc >> 1 ^ (crc & 1).wrapping_neg() & 0xEDB8_8320;
        }
    }
    crc
}
