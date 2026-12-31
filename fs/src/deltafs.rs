//! DeltaFS, the journaling file system shared with Hollow Star OS+. Its `fs/src/deltafs.rs`
//! defines the format.
//!
//! A change first writes file contents to free blocks, then all changed metadata to the journal.
//! Until the journal entry is complete, the old state stays valid.

use crate::batch::{Batch, Step};
use crate::disk::{Disk, Error, Result, SECTOR, put, u32_at, u64_at};
use crate::soon::{Soon, Waits};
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
/// Enough for the superblock, inodes, names and bitmaps of the largest single change.
const STEP_BLOCKS: usize = 9;
/// Metadata blocks of a change, which may have many files.
const CHANGE_BLOCKS: usize = MAX_JOURNAL_BLOCKS;
/// A change frees at most so many blocks of one file (512 MiB): each bitmap that it needs takes a
/// block of the journal. Larger files are cut first.
const MOST_FREED: u64 = 4 * BITS_PER_BLOCK;
/// Most blocks that a growing file gets for later (128 MiB).
const MOST_SPARE: u64 = BITS_PER_BLOCK;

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

/// Where metadata comes from: the disk, or changes that are not on it yet.
trait Source {
    fn load(&mut self, block: u64, data: &mut Block) -> Result<()>;
    /// Contents of files, which are always on the disk.
    fn contents(&mut self, lba: u64, data: &mut [u8]) -> Result<()>;
    /// The marks of the names in a block of a directory, if they are kept.
    fn marks(&mut self, _block: u64) -> Result<Option<&Marks>> {
        Ok(None)
    }
}

impl Source for dyn Disk + '_ {
    fn load(&mut self, block: u64, data: &mut Block) -> Result<()> {
        read_block(self, block, data)
    }

    fn contents(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
        self.read(lba, data)
    }
}

/// A number for each name in a block of a directory ([`mark_of`]), or 0 for an unused entry. Most
/// blocks do not have the name that is looked for, and with the marks they need not be read.
type Marks = [u32; BLOCK / NAME_BYTES];

fn mark_of(name: &[u8]) -> u32 {
    let mix = |mark: u32, byte: &u8| (mark ^ u32::from(*byte)).wrapping_mul(0x0100_0193);
    name.iter().fold(0x811C_9DC5, mix).max(1)
}

fn marks_in(block: &Block) -> Marks {
    let mut marks = [0; _];
    for (mark, entry) in marks.iter_mut().zip(names(block)) {
        if entry.inode != 0 {
            *mark = mark_of(entry.name);
        }
    }
    marks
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

    /// Number of blocks. A file that grows has more than its size needs.
    fn block_count(&self) -> u64 {
        self.extents()
            .iter()
            .map(|(_, blocks)| u64::from(*blocks))
            .sum()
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
    /// All blocks before this one are in use.
    used_blocks: u64,
    /// So many blocks of the inode table have no free inode.
    used_inodes: u64,
}

impl DeltaFs {
    /// Mounts the file system, finishes any interrupted change, and expands the volume in-place
    /// (DeltaFS v2 growth groups) if the underlying partition is larger than the superblock.
    pub fn mount(disk: &mut dyn Disk) -> Result<Self> {
        let mut fs = Self::load(disk)?;
        if fs.replay(disk)? {
            fs = Self::load(disk)?;
        }
        let _ = fs.expand(disk);
        Ok(fs)
    }

    /// Expands this DeltaFS volume in-place to fill `disk`, initializing DeltaFS v2 growth-group
    /// bitmaps beyond the primary bitmap before atomically updating the superblock.
    pub fn expand(&mut self, disk: &mut dyn Disk) -> Result<bool> {
        let target = disk.sectors() / SECTORS_PER_BLOCK;
        let old_total = self.get(TOTAL);
        if target <= old_total {
            return Ok(false);
        }
        let covered = self.get(BITMAP_LEN) * BITS_PER_BLOCK;

        // Clear any stray bits in the newly exposed portion of the primary bitmap.
        let primary_end = target.min(covered);
        if old_total < primary_end {
            let first_bm = old_total / BITS_PER_BLOCK;
            let last_bm = primary_end.div_ceil(BITS_PER_BLOCK);
            let mut blk = [0u8; BLOCK];
            for b in first_bm..last_bm {
                let bm_block = self.get(BITMAP) + b;
                read_block(disk, bm_block, &mut blk)?;
                let base = b * BITS_PER_BLOCK;
                let from = old_total.saturating_sub(base) as usize;
                let to = (primary_end - base).min(BITS_PER_BLOCK) as usize;
                for bit in from..to {
                    blk[bit / 8] &= !(1 << (bit % 8));
                }
                write_block(disk, bm_block, &blk)?;
            }
        }

        // If the previous end sat partway into an existing growth group, clear its remaining bits.
        if old_total > covered && !old_total.is_multiple_of(BITS_PER_BLOCK) {
            let g_start = old_total - old_total % BITS_PER_BLOCK;
            let mut blk = [0u8; BLOCK];
            read_block(disk, g_start, &mut blk)?;
            let from = (old_total - g_start) as usize;
            let to = (target - g_start).min(BITS_PER_BLOCK) as usize;
            for bit in from..to {
                blk[bit / 8] &= !(1 << (bit % 8));
            }
            write_block(disk, g_start, &blk)?;
        }

        // Initialize every new 128 MiB growth group (its first block is its own bitmap, bit 0 = 1).
        let mut group_meta = 0u64;
        if target > covered {
            let first_new = old_total.max(covered);
            let mut g_start = first_new.div_ceil(BITS_PER_BLOCK) * BITS_PER_BLOCK;
            let mut gbm = [0u8; BLOCK];
            gbm[0] = 1;
            while g_start < target {
                write_block(disk, g_start, &gbm)?;
                group_meta += 1;
                g_start += BITS_PER_BLOCK;
            }
        }
        disk.flush()?;

        let added = target - old_total;
        self.set(TOTAL, target);
        self.set(FREE, self.get(FREE) + added - group_meta);
        self.set(SEQUENCE, self.get(SEQUENCE).wrapping_add(1));
        let version = if target > covered { 2u32 } else { 1u32 };
        put(&mut self.superblock, VERSION, version.to_le_bytes());
        self.seal();

        let mut sb_blk = [0u8; BLOCK];
        sb_blk[..SUPERBLOCK].copy_from_slice(&self.superblock);
        write_block(disk, 0, &sb_blk)?;
        disk.flush()?;
        Ok(true)
    }

    fn load(disk: &mut dyn Disk) -> Result<Self> {
        let mut block = [0; BLOCK];
        read_block(disk, 0, &mut block)?;
        let mut superblock = [0; SUPERBLOCK];
        superblock.copy_from_slice(&block[..SUPERBLOCK]);
        let mut fs = Self {
            superblock,
            used_blocks: 0,
            used_inodes: 0,
        };
        fs.used_blocks = fs.get(DATA);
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
            used_blocks: 0,
            used_inodes: 0,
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

    fn inode<S: Source + ?Sized>(&self, disk: &mut S, id: u64) -> Result<Inode> {
        let (block, offset) = self.inode_position(id)?;
        let mut data = [0; BLOCK];
        disk.load(block, &mut data)?;
        let inode = Inode::decode(&data[offset..offset + INODE_BYTES]);
        if inode.kind == UNUSED {
            return Err(Error::Damaged);
        }
        Ok(inode)
    }

    fn resolve<S: Source + ?Sized>(&self, disk: &mut S, path: &str) -> Result<Inode> {
        let mut inode = self.inode(disk, ROOT)?;
        for name in path.split('/').filter(|n| !n.is_empty()) {
            let (id, _) = self.find(disk, &inode, name)?.ok_or(Error::NotFound)?;
            inode = self.inode(disk, id)?;
        }
        Ok(inode)
    }

    /// Finds `name` in a directory. Returns its inode, and the block and offset of the entry.
    fn find<S: Source + ?Sized>(
        &self,
        disk: &mut S,
        dir: &Inode,
        name: &str,
    ) -> Result<Option<(u64, (u64, usize))>> {
        if !dir.is_dir() {
            return Err(Error::NotDir);
        }
        let mut data = [0; BLOCK];
        let mark = mark_of(name.as_bytes());
        for block in dir.blocks() {
            if disk
                .marks(block)?
                .is_some_and(|marks| !marks.contains(&mark))
            {
                continue;
            }
            disk.load(block, &mut data)?;
            for (i, entry) in names(&data).enumerate() {
                if entry.name == name.as_bytes() {
                    return Ok(Some((entry.inode, (block, i * NAME_BYTES))));
                }
            }
        }
        Ok(None)
    }

    /// The parent directory and the last name of a path that will be created.
    fn parent<'p, S: Source + ?Sized>(
        &self,
        disk: &mut S,
        path: &'p str,
    ) -> Result<(Inode, &'p str)> {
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

    /// Does `what` as one change, which is there completely or not at all after a power failure.
    fn change(
        &mut self,
        disk: &mut dyn Disk,
        what: impl FnOnce(&mut Change) -> Result<()>,
    ) -> Result<()> {
        let mut blocks = Blocks::EMPTY;
        let mut change = Change::new(*self, disk, &mut blocks);
        what(&mut change)?;
        *self = change.commit()?;
        Ok(())
    }

    /// Makes a file so short that one change can give it the length `size`. Only files of more than
    /// 512 MiB become shorter here.
    fn cut(&mut self, disk: &mut dyn Disk, path: &str, size: u64) -> Result<()> {
        // Without the file, what comes next knows better what to do.
        while let Ok(inode) = self.resolve(disk, path)
            && let Some(size) = cut_first(&inode, size)
        {
            self.change(disk, |change| change.shorten(path, size))?;
        }
        Ok(())
    }

    fn list_from<S: Source + ?Sized>(&self, disk: &mut S, path: &str, visit: Visit) -> Result<()> {
        let dir = self.resolve(disk, path)?;
        if !dir.is_dir() {
            return Err(Error::NotDir);
        }
        let mut data = [0; BLOCK];
        // Neighbours in a directory are often neighbours in the table of inodes too.
        let (mut table, mut loaded) = ([0; BLOCK], 0);
        for block in dir.blocks() {
            disk.load(block, &mut data)?;
            for entry in names(&data).filter(|e| !e.name.is_empty()) {
                let (block, offset) = self.inode_position(entry.inode)?;
                if block != loaded {
                    disk.load(block, &mut table)?;
                    loaded = block;
                }
                let inode = Inode::decode(&table[offset..offset + INODE_BYTES]);
                if inode.kind == UNUSED {
                    return Err(Error::Damaged);
                }
                visit(
                    core::str::from_utf8(entry.name).unwrap_or("?"),
                    inode.entry(),
                );
            }
        }
        Ok(())
    }

    fn read_from<S: Source + ?Sized>(
        &self,
        disk: &mut S,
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
                    disk.contents(block * SECTORS_PER_BLOCK, &mut part[..whole])?;
                    done += whole;
                } else {
                    let mut data = [0; BLOCK];
                    disk.contents(block * SECTORS_PER_BLOCK, &mut data)?;
                    let count = rest.min(BLOCK - skip);
                    part[..count].copy_from_slice(&data[skip..skip + count]);
                    done += count;
                }
            }
            extent_start += bytes;
        }
        Ok(done)
    }
}

/// Writes inside a file. Does not wait for the disk.
fn write_inside(disk: &mut dyn Disk, inode: &Inode, offset: u64, data: &[u8]) -> Result<()> {
    if inode.is_dir() {
        return Err(Error::IsDir);
    }
    let end = offset.checked_add(data.len() as u64);
    if !offset.is_multiple_of(BLOCK as u64) || end.is_none_or(|end| end > inode.size) {
        return Err(Error::BadName);
    }
    write_contents(disk, inode, offset, data)
}

/// Writes into the blocks of a file, from any byte on. What was in them and belongs to the file
/// stays; what is behind the end of the file becomes zero.
fn write_contents(disk: &mut dyn Disk, inode: &Inode, offset: u64, data: &[u8]) -> Result<()> {
    let (mut done, mut extent_start) = (0, 0);
    for &(start, blocks) in inode.extents() {
        let extent_end = extent_start + u64::from(blocks) * BLOCK as u64;
        while done < data.len() && offset + (done as u64) < extent_end {
            let at = offset + done as u64;
            let block = start + (at - extent_start) / BLOCK as u64;
            let skip = (at % BLOCK as u64) as usize;
            let rest = (extent_end - at).min((data.len() - done) as u64) as usize;
            if skip == 0 && rest >= BLOCK {
                let whole = rest - rest % BLOCK;
                disk.write(block * SECTORS_PER_BLOCK, &data[done..done + whole])?;
                done += whole;
                continue;
            }
            let count = rest.min(BLOCK - skip);
            let kept = inode
                .size
                .saturating_sub(at - skip as u64)
                .min(BLOCK as u64) as usize;
            let mut content = [0; BLOCK];
            if skip > 0 || skip + count < kept {
                read_block(disk, block, &mut content)?;
                content[kept..].fill(0);
            }
            content[skip..skip + count].copy_from_slice(&data[done..done + count]);
            write_block(disk, block, &content)?;
            done += count;
        }
        extent_start = extent_end;
    }
    match done == data.len() {
        true => Ok(()),
        false => Err(Error::Damaged),
    }
}

/// Length that a file must be cut to before it can get the length `size` in one change, if it is
/// so large.
fn cut_first(inode: &Inode, size: u64) -> Option<u64> {
    // `size` may be `u64::MAX`.
    let size = size.min(inode.size);
    let kept = inode.block_count().saturating_sub(MOST_FREED) * BLOCK as u64;
    let far = !inode.is_dir() && kept > size.div_ceil(BLOCK as u64) * BLOCK as u64;
    far.then(|| kept.min(inode.size))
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
        self.list_from(disk, path, visit)
    }

    fn read(
        &mut self,
        disk: &mut dyn Disk,
        path: &str,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize> {
        self.read_from(disk, path, offset, out)
    }

    fn write(&mut self, disk: &mut dyn Disk, path: &str, data: &[u8]) -> Result<()> {
        self.cut(disk, path, 0)?;
        self.change(disk, |change| {
            change.store(path, data.len() as u64, Some(data))
        })
    }

    fn create(&mut self, disk: &mut dyn Disk, path: &str, size: u64) -> Result<()> {
        self.cut(disk, path, 0)?;
        self.change(disk, |change| change.store(path, size, None))
    }

    fn modify(&mut self, disk: &mut dyn Disk, path: &str, offset: u64, data: &[u8]) -> Result<()> {
        self.change(disk, |change| change.modify(path, offset, data))
    }

    fn shorten(&mut self, disk: &mut dyn Disk, path: &str, size: u64) -> Result<()> {
        self.cut(disk, path, size)?;
        self.change(disk, |change| change.shorten(path, size))
    }

    fn write_at(
        &mut self,
        disk: &mut dyn Disk,
        path: &str,
        offset: u64,
        data: &[u8],
    ) -> Result<()> {
        let inode = self.resolve(disk, path)?;
        write_inside(disk, &inode, offset, data)?;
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
        self.change(disk, |change| {
            change.set_label(label);
            Ok(())
        })
    }

    fn make_dir(&mut self, disk: &mut dyn Disk, path: &str) -> Result<()> {
        // Often it is there already.
        let (parent, name) = self.parent(disk, path)?;
        if let Some((id, _)) = self.find(disk, &parent, name)? {
            let exists = self.inode(disk, id)?.is_dir();
            return if exists { Ok(()) } else { Err(Error::NotDir) };
        }
        self.change(disk, |change| change.make_dir(path))
    }

    fn remove(&mut self, disk: &mut dyn Disk, path: &str) -> Result<()> {
        self.cut(disk, path, 0)?;
        self.change(disk, |change| change.remove(path))
    }

    fn batch(&mut self, disk: &mut dyn Disk, batch: &Batch) -> Result<()> {
        let mut blocks = Blocks::EMPTY;
        let mut change = Change::new(*self, disk, &mut blocks);
        let result = batch.each(|step| {
            if change.is_full() {
                change.commit()?;
            }
            change.step(&step)
        });
        // After an error, what was not committed is forgotten.
        *self = match result {
            Ok(()) => change.commit()?,
            Err(_) => change.saved,
        };
        result
    }

    fn rename(&mut self, disk: &mut dyn Disk, from: &str, to: &str) -> Result<()> {
        self.change(disk, |change| change.rename(from, to))
    }
}

/// Changed metadata that is not on the disk yet.
struct Blocks {
    targets: [u64; CHANGE_BLOCKS],
    data: [Block; CHANGE_BLOCKS],
    len: usize,
    /// Parts of the disk that become free. Until the change is permanent they still belong to old
    /// files, so nothing may be written there.
    freed: Ranges,
    /// New blocks of directories. The disk does not refer to them yet, so they are written at once.
    fresh: Ranges,
}

impl Blocks {
    const EMPTY: Self = Self {
        targets: [0; _],
        data: [[0; _]; _],
        len: 0,
        freed: Ranges::EMPTY,
        fresh: Ranges::EMPTY,
    };

    fn position(&self, block: u64) -> Option<usize> {
        self.targets[..self.len].iter().position(|t| *t == block)
    }

    /// Reads a block with the changes made so far.
    fn load(&self, disk: &mut dyn Disk, block: u64, data: &mut Block) -> Result<()> {
        match self.position(block) {
            Some(index) => {
                *data = self.data[index];
                Ok(())
            }
            None => read_block(disk, block, data),
        }
    }

    /// Copies everything but the contents of the blocks.
    fn copy_list(&mut self, other: &Self) {
        self.len = other.len;
        self.targets = other.targets;
        self.freed = other.freed;
        self.fresh = other.fresh;
    }

    fn clear(&mut self) {
        self.len = 0;
        self.freed = Ranges::EMPTY;
        self.fresh = Ranges::EMPTY;
    }
}

/// Metadata blocks of one change, written together.
struct Change<'a> {
    fs: DeltaFs,
    /// As it is on the disk.
    saved: DeltaFs,
    disk: &'a mut dyn Disk,
    blocks: &'a mut Blocks,
    /// Of [`Grouped`].
    group: Option<&'a mut Group>,
}

/// First block and number of blocks of some parts of the disk.
#[derive(Clone, Copy)]
struct Ranges {
    list: [(u64, u32); 128],
    len: usize,
}

impl Ranges {
    const EMPTY: Self = Self {
        list: [(0, 0); _],
        len: 0,
    };

    /// Returns whether there was room.
    fn add(&mut self, start: u64, blocks: u32) -> bool {
        let place = self.list.get_mut(self.len);
        place.is_some_and(|place| {
            *place = (start, blocks);
            self.len += 1;
            true
        })
    }

    fn ranges(self) -> impl Iterator<Item = (u64, u32)> {
        self.list.into_iter().take(self.len)
    }

    fn contain(&self, block: u64) -> bool {
        let mut ranges = self.list[..self.len].iter();
        ranges.any(|(start, blocks)| (*start..start + u64::from(*blocks)).contains(&block))
    }
}

/// The disk as it will be after the change, to look for files in it.
impl Source for Change<'_> {
    fn load(&mut self, block: u64, data: &mut Block) -> Result<()> {
        self.blocks.load(self.disk, block, data)
    }

    fn contents(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
        self.disk.read(lba, data)
    }

    fn marks(&mut self, block: u64) -> Result<Option<&Marks>> {
        match &mut self.group {
            Some(group) => group.names.of(self.blocks, self.disk, block).map(Some),
            None => Ok(None),
        }
    }
}

impl<'a> Change<'a> {
    fn new(fs: DeltaFs, disk: &'a mut dyn Disk, blocks: &'a mut Blocks) -> Self {
        Self {
            fs,
            saved: fs,
            disk,
            blocks,
            group: None,
        }
    }

    /// Whether another file may not fit into this change.
    fn is_full(&self) -> bool {
        let freed = &self.blocks.freed;
        self.blocks.len + STEP_BLOCKS > CHANGE_BLOCKS || freed.len + EXTENTS > freed.list.len()
    }

    fn step(&mut self, step: &Step) -> Result<()> {
        match *step {
            Step::Write(path, data) => self.store(path, data.len() as u64, Some(data)),
            Step::MakeDir(path) => self.make_dir(path),
            Step::Remove(path) => match self.remove(path) {
                Err(Error::NotFound | Error::NotEmpty) => Ok(()),
                other => other,
            },
        }
    }

    // In the following, everything that may run out of room comes before the first change of a
    // `fresh` block: that one cannot be taken back (see `Grouped::step`).

    /// Creates or replaces a file of `size` bytes, with `data` or with contents written later.
    fn store(&mut self, path: &str, size: u64, data: Option<&[u8]>) -> Result<()> {
        let fs = self.fs;
        let (parent, name) = fs.parent(self, path)?;
        let old = match fs.find(self, &parent, name)? {
            Some((id, _)) => Some(fs.inode(self, id)?),
            None => None,
        };
        if old.is_some_and(|old| old.is_dir()) {
            return Err(Error::IsDir);
        }

        let blocks =
            u32::try_from(size.div_ceil(BLOCK as u64).max(1)).map_err(|_| Error::NoSpace)?;
        // The old blocks are still in use here, so they cannot be overwritten.
        let start = self.allocate(blocks)?;
        if let Some(data) = data {
            let whole = data.len() - data.len() % BLOCK;
            if whole > 0 {
                self.disk.write(start * SECTORS_PER_BLOCK, &data[..whole])?;
            }
            if whole < data.len() {
                let mut last = [0; BLOCK];
                last[..data.len() - whole].copy_from_slice(&data[whole..]);
                write_block(self.disk, start + (whole / BLOCK) as u64, &last)?;
            }
        }

        let id = match &old {
            Some(old) => {
                self.release(old)?;
                old.id
            }
            None => self.free_inode()?,
        };
        let mut inode = Inode::new(id, FILE, start, blocks);
        inode.size = size;
        let kind: &[u8] = match name.rsplit_once('.') {
            Some((_, "md")) => b"text/markdown",
            Some((_, "wav")) => b"audio/wav",
            _ => b"application/octet-stream",
        };
        inode.content_type[..kind.len()].copy_from_slice(kind);
        self.put_inode(&inode)?;
        if old.is_none() {
            self.add_name(parent, &inode, name)?;
        }
        Ok(())
    }

    /// Writes `data` into a file from byte `offset` on, which is at most its size. The file grows
    /// if `data` ends behind it.
    fn modify(&mut self, path: &str, offset: u64, data: &[u8]) -> Result<()> {
        let fs = self.fs;
        let mut inode = fs.resolve(self, path)?;
        if inode.is_dir() {
            return Err(Error::IsDir);
        }
        let end = offset.checked_add(data.len() as u64);
        let end = end.filter(|_| offset <= inode.size);
        let end = end.ok_or(Error::BadName)?;
        let more = end
            .div_ceil(BLOCK as u64)
            .saturating_sub(inode.block_count());
        if more > 0 {
            self.extend(&mut inode, more)?;
        }
        write_contents(self.disk, &inode, offset, data)?;
        if end > inode.size {
            inode.size = end;
            self.put_inode(&inode)?;
        }
        Ok(())
    }

    /// Gives a file at least `more` blocks. It gets some for later too, so that a large file that
    /// is written bit by bit does not end up in many places.
    fn extend(&mut self, inode: &mut Inode, more: u64) -> Result<()> {
        let have = inode.block_count();
        let spare = (2 * have).min(self.fs.get(FREE) / 4).min(MOST_SPARE);
        let more = u32::try_from(more).map_err(|_| Error::NoSpace)?;
        let wanted = more.saturating_add(spare as u32);
        // Right behind it, if that is free.
        let count = inode.extent_count;
        if let Some(last) = inode.extents[..count].last_mut() {
            let next = last.0 + u64::from(last.1);
            let free = self.free_from(next, wanted)?;
            if free >= more {
                self.mark(next, free, true)?;
                last.1 += free;
                return Ok(());
            }
        }
        if count < EXTENTS {
            let (start, blocks) = self.allocate_some(more, wanted)?;
            inode.extents[count] = (start, blocks);
            inode.extent_count += 1;
            return Ok(());
        }
        // It cannot have more parts, so all of it moves to one place.
        let used = inode.size.div_ceil(BLOCK as u64) as u32;
        let needed = used.checked_add(more).ok_or(Error::NoSpace)?;
        let (start, blocks) = self.allocate_some(needed, needed.saturating_add(spare as u32))?;
        let mut content = [0; 4 * BLOCK];
        let mut done = 0;
        for block in inode.extents().iter().flat_map(|&(start, blocks)| {
            (0..blocks.div_ceil(4))
                .map(move |i| (start + u64::from(i) * 4, (blocks - i * 4).min(4)))
        }) {
            let count = u64::from(block.1).min(u64::from(used) - done);
            let content = &mut content[..count as usize * BLOCK];
            if count == 0 {
                break;
            }
            self.disk.read(block.0 * SECTORS_PER_BLOCK, content)?;
            self.disk
                .write((start + done) * SECTORS_PER_BLOCK, content)?;
            done += count;
        }
        self.release(inode)?;
        inode.extents = [(0, 0); EXTENTS];
        inode.extents[0] = (start, blocks);
        inode.extent_count = 1;
        Ok(())
    }

    /// Number of free blocks from `start` on, at most `most`.
    fn free_from(&mut self, start: u64, most: u32) -> Result<u32> {
        let (mut bitmap, mut loaded) = ([0; BLOCK], 0);
        for count in 0..most {
            let block = start + u64::from(count);
            if block >= self.fs.get(TOTAL) {
                return Ok(count);
            }
            let (position, bit) = self.fs.bitmap_position(block);
            if position != loaded {
                self.load(position, &mut bitmap)?;
                loaded = position;
            }
            if bitmap[bit / 8] >> (bit % 8) & 1 != 0 {
                return Ok(count);
            }
        }
        Ok(most)
    }

    /// `wanted` consecutive blocks, or `needed` if there are not so many. Returns the first one and
    /// their number.
    fn allocate_some(&mut self, needed: u32, wanted: u32) -> Result<(u64, u32)> {
        match self.allocate(wanted) {
            Ok(start) => Ok((start, wanted)),
            Err(Error::NoSpace) => Ok((self.allocate(needed)?, needed)),
            Err(error) => Err(error),
        }
    }

    /// Cuts a file off behind `size` bytes. If it is not longer than that, it only gives back the
    /// blocks that it does not need.
    fn shorten(&mut self, path: &str, size: u64) -> Result<()> {
        let fs = self.fs;
        let mut inode = fs.resolve(self, path)?;
        if inode.is_dir() {
            return Err(Error::IsDir);
        }
        let old = inode;
        inode.size = inode.size.min(size);
        let mut left = inode.size.div_ceil(BLOCK as u64).max(1);
        inode.extent_count = 0;
        for (place, &(start, blocks)) in inode.extents.iter_mut().zip(old.extents()) {
            let kept = left.min(blocks.into()) as u32;
            left -= u64::from(kept);
            if kept < blocks {
                self.release_blocks(start + u64::from(kept), blocks - kept)?;
            }
            *place = (0, 0);
            if kept > 0 {
                *place = (start, kept);
                inode.extent_count += 1;
            }
        }
        if (inode.size, inode.extents) == (old.size, old.extents) {
            return Ok(());
        }
        self.put_inode(&inode)
    }

    /// Creates a directory unless it exists.
    fn make_dir(&mut self, path: &str) -> Result<()> {
        let fs = self.fs;
        let (parent, name) = fs.parent(self, path)?;
        if let Some((id, _)) = fs.find(self, &parent, name)? {
            let exists = fs.inode(self, id)?.is_dir();
            return if exists { Ok(()) } else { Err(Error::NotDir) };
        }
        let start = self.allocate(1)?;
        write_block(self.disk, start, &[0; BLOCK])?;
        self.forget_names(start);
        self.blocks.fresh.add(start, 1);
        let kind = if name.ends_with(".hsapp") { APP } else { DIR };
        let mut inode = Inode::new(self.free_inode()?, kind, start, 1);
        if kind == APP {
            put(&mut inode.content_type, 0, *b"application/x-hsapp");
        }
        self.put_inode(&inode)?;
        self.add_name(parent, &inode, name)
    }

    /// Removes a file or an empty directory.
    fn remove(&mut self, path: &str) -> Result<()> {
        let fs = self.fs;
        let (parent, name) = fs.parent(self, path)?;
        let (id, (block, offset)) = fs.find(self, &parent, name)?.ok_or(Error::NotFound)?;
        let inode = fs.inode(self, id)?;
        if inode.is_dir() {
            let mut data = [0; BLOCK];
            for block in inode.blocks() {
                self.load(block, &mut data)?;
                if names(&data).any(|entry| entry.inode != 0) {
                    return Err(Error::NotEmpty);
                }
            }
        }
        self.release(&inode)?;
        let (table, place) = fs.inode_position(id)?;
        self.edit(table, place, &[0; INODE_BYTES])?;
        self.edit_name(block, offset, &[0; NAME_BYTES])?;
        let table = (id - 1) / INODES_PER_BLOCK;
        self.fs.used_inodes = self.fs.used_inodes.min(table);
        Ok(())
    }

    /// Moves a file or directory to a path that is free.
    fn rename(&mut self, from: &str, to: &str) -> Result<()> {
        let fs = self.fs;
        let (parent, name) = fs.parent(self, from)?;
        let (id, (block, _)) = fs.find(self, &parent, name)?.ok_or(Error::NotFound)?;
        let (target, new_name) = fs.parent(self, to)?;
        if fs.find(self, &target, new_name)?.is_some() {
            return Err(Error::Exists);
        }
        // A directory cannot be moved into itself.
        let parts = |path| str::split(path, '/').filter(|n| !n.is_empty());
        if parts(from).eq(parts(to).take(parts(from).count())) {
            return Err(Error::BadName);
        }
        let inode = fs.inode(self, id)?;
        if !self.blocks.fresh.contain(block) {
            self.block(block)?;
        }
        self.add_name(target, &inode, new_name)?;
        // The names of a directory that has grown may be somewhere else.
        let parent = fs.inode(self, parent.id)?;
        let (_, (block, offset)) = fs.find(self, &parent, name)?.ok_or(Error::Damaged)?;
        self.edit_name(block, offset, &[0; NAME_BYTES])
    }

    fn set_label(&mut self, label: &str) {
        let mut end = label.len().min(CHECKSUM - LABEL - 1);
        while !label.is_char_boundary(end) {
            end -= 1;
        }
        let field = &mut self.fs.superblock[LABEL..CHECKSUM];
        field.fill(0);
        field[..end].copy_from_slice(&label.as_bytes()[..end]);
    }

    /// Writes an entry of a directory.
    fn edit_name(&mut self, block: u64, offset: usize, entry: &[u8; NAME_BYTES]) -> Result<()> {
        self.edit(block, offset, entry)?;
        if let Some(group) = &mut self.group {
            let len = usize::from(entry[9]).min(MAX_NAME);
            let mark = match u64_at(entry, 0) {
                0 => 0,
                _ => mark_of(&entry[10..10 + len]),
            };
            group.names.set(block, offset / NAME_BYTES, mark);
        }
        Ok(())
    }

    fn forget_names(&mut self, block: u64) {
        if let Some(group) = &mut self.group {
            group.names.forget(block);
        }
    }

    /// Writes `bytes` into a metadata block.
    fn edit(&mut self, block: u64, offset: usize, bytes: &[u8]) -> Result<()> {
        let place = offset..offset + bytes.len();
        if self.blocks.fresh.contain(block) {
            let mut data = [0; BLOCK];
            read_block(self.disk, block, &mut data)?;
            data[place].copy_from_slice(bytes);
            return write_block(self.disk, block, &data);
        }
        self.block(block)?[place].copy_from_slice(bytes);
        Ok(())
    }

    /// Metadata block to be changed.
    fn block(&mut self, block: u64) -> Result<&mut Block> {
        if let Some(group) = &mut self.group {
            group.remember(self.blocks);
        }
        let blocks = &mut *self.blocks;
        let index = match blocks.position(block) {
            Some(index) => index,
            None => {
                // `commit` needs the superblock.
                let last = usize::from(block != 0 && blocks.position(0).is_none());
                if blocks.len + last >= CHANGE_BLOCKS {
                    return Err(Error::NoSpace);
                }
                read_block(self.disk, block, &mut blocks.data[blocks.len])?;
                blocks.targets[blocks.len] = block;
                blocks.len += 1;
                blocks.len - 1
            }
        };
        if let Some(group) = &mut self.group {
            group.remember_block(blocks, index);
        }
        Ok(&mut blocks.data[index])
    }

    /// Finds and marks consecutive free blocks.
    fn allocate(&mut self, blocks: u32) -> Result<u64> {
        let (mut bitmap, mut loaded) = ([0; BLOCK], 0);
        let mut found = 0;
        let mut block = self.fs.used_blocks;
        let mut first_free = None;
        while block < self.fs.get(TOTAL) {
            let (position, bit) = self.fs.bitmap_position(block);
            if position != loaded {
                self.load(position, &mut bitmap)?;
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
            if free && first_free.is_none() {
                first_free = Some(block - 1);
            }
            if found == blocks {
                let start = block - u64::from(blocks);
                self.mark(start, blocks, true)?;
                self.fs.used_blocks = first_free.filter(|first| *first < start).unwrap_or(block);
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
        for &(start, blocks) in inode.extents().iter().filter(|part| part.1 > 0) {
            self.release_blocks(start, blocks)?;
        }
        Ok(())
    }

    fn release_blocks(&mut self, start: u64, blocks: u32) -> Result<()> {
        // The change needs room for the bitmap at its end.
        let end = start.saturating_add(blocks.into()).min(self.fs.get(TOTAL));
        let mut block = start;
        while block < end {
            self.block(self.fs.bitmap_position(block).0)?;
            block = (block / BITS_PER_BLOCK + 1) * BITS_PER_BLOCK;
        }
        match self.blocks.freed.add(start, blocks) {
            true => Ok(()),
            false => Err(Error::NoSpace),
        }
    }

    /// Marks what was released as free.
    fn free(&mut self) -> Result<()> {
        for (start, blocks) in core::mem::replace(&mut self.blocks.freed, Ranges::EMPTY).ranges() {
            self.mark(start, blocks, false)?;
            self.fs.used_blocks = self.fs.used_blocks.min(start);
        }
        Ok(())
    }

    fn free_inode(&mut self) -> Result<u64> {
        let mut data = [0; BLOCK];
        for i in self.fs.used_inodes..self.fs.get(INODE_COUNT).div_ceil(INODES_PER_BLOCK) {
            self.load(self.fs.get(INODES) + i, &mut data)?;
            let mut inodes = data.as_chunks::<INODE_BYTES>().0.iter();
            if let Some(index) = inodes.position(|inode| inode[8] == UNUSED) {
                self.fs.used_inodes = i;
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
        let mut bytes = [0; INODE_BYTES];
        inode.encode(&mut bytes);
        self.edit(block, offset, &bytes)
    }

    /// Makes a full directory three times as large and returns its first new block. Each new part
    /// holds twice the parts before it, so six parts hold 7776 names. After that, a larger part takes
    /// the place of the last one, with its names at the beginning.
    fn grow_dir(&mut self, dir: &mut Inode) -> Result<u64> {
        let more = (2 * dir.blocks().count()).max(1) as u32;
        let old = match dir.extent_count {
            EXTENTS => Some(dir.extents[EXTENTS - 1]),
            _ => None,
        };
        let (old_start, kept) = old.unwrap_or((0, 0));
        let blocks = kept.checked_add(more).ok_or(Error::NoSpace)?;
        let start = self.allocate(blocks)?;
        let mut data = [0; BLOCK];
        for i in 0..u64::from(blocks) {
            if i < u64::from(kept) {
                self.load(old_start + i, &mut data)?;
            } else {
                data.fill(0);
            }
            write_block(self.disk, start + i, &data)?;
            self.forget_names(start + i);
        }
        if old.is_some() {
            self.release_blocks(old_start, kept)?;
            dir.extent_count -= 1;
        }
        if !self.blocks.fresh.add(start, blocks) {
            return Err(Error::NoSpace);
        }
        dir.extents[dir.extent_count] = (start, blocks);
        dir.extent_count += 1;
        self.put_inode(dir)?;
        Ok(start + u64::from(kept))
    }

    /// Adds a directory entry.
    fn add_name(&mut self, mut dir: Inode, inode: &Inode, name: &str) -> Result<()> {
        let mut data = [0; BLOCK];
        let mut place = None;
        for block in dir.blocks() {
            let free = match self.marks(block)? {
                Some(marks) => marks.iter().position(|mark| *mark == 0),
                None => {
                    self.load(block, &mut data)?;
                    names(&data).position(|entry| entry.inode == 0)
                }
            };
            if let Some(index) = free {
                place = Some((block, index * NAME_BYTES));
                break;
            }
        }
        let (block, offset) = match place {
            Some(place) => place,
            None => (self.grow_dir(&mut dir)?, 0),
        };
        let mut entry = [0; NAME_BYTES];
        put(&mut entry, 0, inode.id.to_le_bytes());
        entry[8] = inode.kind;
        entry[9] = name.len() as u8;
        entry[10..10 + name.len()].copy_from_slice(name.as_bytes());
        self.edit_name(block, offset, &entry)
    }

    /// Makes the change permanent and returns the new state of the file system. Another change can
    /// follow.
    fn commit(&mut self) -> Result<DeltaFs> {
        self.free()?;
        self.fs.set(SEQUENCE, self.fs.get(SEQUENCE) + 1);
        self.fs.seal();
        let superblock = self.fs.superblock;
        self.block(0)?[..SUPERBLOCK].copy_from_slice(&superblock);

        let mut header = [0; BLOCK];
        put(&mut header, 0, *TRANSACTION);
        put(&mut header, 4, COMMITTED.to_le_bytes());
        put(&mut header, 8, self.fs.get(SEQUENCE).to_le_bytes());
        let blocks = &mut *self.blocks;
        let len = blocks.len;
        put(&mut header, 16, (len as u32).to_le_bytes());
        for (i, target) in blocks.targets[..len].iter().enumerate() {
            put(&mut header, 24 + i * 8, target.to_le_bytes());
        }
        let journal = self.fs.get(JOURNAL);
        if self.fs.get(JOURNAL_LEN) <= len as u64 {
            return Err(Error::NoSpace);
        }
        let mut checksum = crc32(!0, &header[16..20]);
        checksum = crc32(checksum, &header[24..24 + len * 8]);
        for (i, data) in blocks.data[..len].iter().enumerate() {
            checksum = crc32(checksum, data);
            write_block(self.disk, journal + 1 + i as u64, data)?;
        }
        put(&mut header, 20, (!checksum).to_le_bytes());
        // File contents must reach the disk before the journal refers to them.
        self.disk.flush()?;
        write_block(self.disk, journal, &header)?;
        self.disk.flush()?;

        for (target, data) in blocks.targets.iter().zip(&blocks.data).take(len) {
            write_block(self.disk, *target, data)?;
        }
        finish_journal(self.disk, journal, &mut header)?;
        self.saved = self.fs;
        blocks.clear();
        Ok(self.fs)
    }
}

/// Memory of [`Grouped`].
pub struct Waiting {
    memory: Memory,
    soon: Soon,
}

struct Memory {
    blocks: Blocks,
    group: Group,
}

impl Waiting {
    pub const EMPTY: Self = Self {
        memory: Memory {
            blocks: Blocks::EMPTY,
            group: Group {
                before: Blocks::EMPTY,
                remembered: false,
                changed: 0,
                names: KnownNames {
                    blocks: [0; _],
                    marks: [[0; _]; _],
                },
            },
        },
        soon: Soon::EMPTY,
    };
}

struct Group {
    /// As it was before the present step, which may fail.
    before: Blocks,
    remembered: bool,
    /// Bit `n`: the step has changed block `n`, whose old contents are in `before`.
    changed: u32,
    names: KnownNames,
}

impl Group {
    fn remember(&mut self, blocks: &Blocks) {
        if !self.remembered {
            self.before.copy_list(blocks);
            self.remembered = true;
            self.changed = 0;
        }
    }

    /// The step changes block `index`.
    fn remember_block(&mut self, blocks: &Blocks, index: usize) {
        const { assert!(CHANGE_BLOCKS <= 32) };
        if index < self.before.len && self.changed & 1 << index == 0 {
            self.before.data[index] = blocks.data[index];
            self.changed |= 1 << index;
        }
    }

    /// Undoes the step.
    fn restore(&self, blocks: &mut Blocks) {
        blocks.copy_list(&self.before);
        for index in (0..self.before.len).filter(|i| self.changed & 1 << i != 0) {
            blocks.data[index] = self.before.data[index];
        }
    }
}

const KNOWN_BLOCKS: usize = 2048;

/// [`Marks`] of blocks of directories. Each block has one place here.
struct KnownNames {
    blocks: [u64; KNOWN_BLOCKS],
    marks: [Marks; KNOWN_BLOCKS],
}

impl KnownNames {
    fn of(&mut self, blocks: &Blocks, disk: &mut dyn Disk, block: u64) -> Result<&Marks> {
        let place = block as usize % KNOWN_BLOCKS;
        if self.blocks[place] != block {
            let mut data = [0; BLOCK];
            blocks.load(disk, block, &mut data)?;
            self.marks[place] = marks_in(&data);
            self.blocks[place] = block;
        }
        Ok(&self.marks[place])
    }

    fn set(&mut self, block: u64, index: usize, mark: u32) {
        let place = block as usize % KNOWN_BLOCKS;
        if self.blocks[place] == block {
            self.marks[place][index] = mark;
        }
    }

    fn forget(&mut self, block: u64) {
        let place = block as usize % KNOWN_BLOCKS;
        if self.blocks[place] == block {
            self.blocks[place] = 0;
        }
    }
}

/// DeltaFS that collects changes in memory and writes many of them with one entry of the journal:
/// each entry waits three times until the disk has really written everything, which takes longer
/// than all the rest. Small writes wait too ([`Soon`]). [`FileSystem::sync`] writes what waits; a
/// power failure before that loses it, but the disk is always as after one of the changes.
pub struct Grouped {
    inner: Inner,
    soon: &'static mut Soon,
}

struct Inner {
    fs: DeltaFs,
    memory: &'static mut Memory,
    /// Contents of files were written that a power failure may still take away.
    unflushed: bool,
    /// The disk failed, so nothing more is written.
    broken: bool,
}

/// The disk with the changes that wait.
struct View<'a> {
    disk: &'a mut dyn Disk,
    memory: &'a mut Memory,
}

impl Source for View<'_> {
    fn load(&mut self, block: u64, data: &mut Block) -> Result<()> {
        self.memory.blocks.load(self.disk, block, data)
    }

    fn contents(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
        self.disk.read(lba, data)
    }

    fn marks(&mut self, block: u64) -> Result<Option<&Marks>> {
        let Memory { blocks, group } = &mut *self.memory;
        group.names.of(blocks, self.disk, block).map(Some)
    }
}

impl Grouped {
    pub fn new(fs: DeltaFs, memory: &'static mut Waiting) -> Self {
        let inner = Inner {
            fs,
            memory: &mut memory.memory,
            unflushed: false,
            broken: false,
        };
        let soon = &mut memory.soon;
        Self { inner, soon }
    }

    pub fn role(&self) -> u32 {
        self.inner.fs.role()
    }

    fn on<'a>(&'a mut self, disk: &'a mut dyn Disk) -> (&'a mut Inner, Waits<'a>) {
        (&mut self.inner, self.soon.on(disk))
    }
}

impl Inner {
    fn view<'a>(&'a mut self, disk: &'a mut dyn Disk) -> (DeltaFs, View<'a>) {
        let memory = &mut *self.memory;
        (self.fs, View { disk, memory })
    }

    /// Does one change completely or not at all. If there is no room for it, the others are
    /// written first.
    fn step(&mut self, disk: &mut Waits, what: impl Fn(&mut Change) -> Result<()>) -> Result<()> {
        if self.broken {
            return Err(Error::Io);
        }
        loop {
            let Memory { blocks, group } = &mut *self.memory;
            group.remembered = false;
            let mut change = Change::new(self.fs, disk, blocks);
            change.group = Some(group);
            let result = what(&mut change);
            let fs = change.fs;
            let Err(error) = result else {
                self.fs = fs;
                self.unflushed |= group.remembered;
                return Ok(());
            };
            if group.remembered {
                for block in &blocks.targets[..blocks.len] {
                    group.names.forget(*block);
                }
                group.restore(blocks);
            }
            if error != Error::NoSpace || blocks.len == 0 {
                return Err(error);
            }
            self.commit(disk)?;
        }
    }

    /// As [`DeltaFs::cut`].
    fn cut(&mut self, disk: &mut Waits, path: &str, size: u64) -> Result<()> {
        loop {
            let (fs, mut view) = self.view(disk);
            let Ok(inode) = fs.resolve(&mut view, path) else {
                return Ok(());
            };
            let Some(size) = cut_first(&inode, size) else {
                return Ok(());
            };
            self.step(disk, |change| change.shorten(path, size))?;
        }
    }

    fn commit(&mut self, disk: &mut Waits) -> Result<()> {
        if self.memory.blocks.len == 0 {
            return Ok(());
        }
        let mut change = Change::new(self.fs, disk, &mut self.memory.blocks);
        match change.commit() {
            Ok(fs) => {
                self.fs = fs;
                self.unflushed = false;
                Ok(())
            }
            Err(error) => {
                // What the disk has now is not known, only that it can be mounted.
                disk.forget();
                self.memory.blocks.clear();
                self.memory.group.names.blocks = [0; _];
                match DeltaFs::mount(disk) {
                    Ok(fs) => self.fs = fs,
                    Err(_) => self.broken = true,
                }
                Err(error)
            }
        }
    }
}

impl FileSystem for Grouped {
    fn name(&self) -> &'static str {
        self.inner.fs.name()
    }

    fn label(&self) -> &str {
        self.inner.fs.label()
    }

    fn writable(&self) -> bool {
        !self.inner.broken
    }

    fn free_bytes(&mut self, _: &mut dyn Disk) -> Result<u64> {
        let freed = self.inner.memory.blocks.freed.ranges();
        let freed: u64 = freed.map(|(_, blocks)| u64::from(blocks)).sum();
        Ok((self.inner.fs.get(FREE) + freed) * BLOCK as u64)
    }

    fn stat(&mut self, disk: &mut dyn Disk, path: &str) -> Result<Entry> {
        let (inner, mut disk) = self.on(disk);
        let (fs, mut view) = inner.view(&mut disk);
        Ok(fs.resolve(&mut view, path)?.entry())
    }

    fn list(&mut self, disk: &mut dyn Disk, path: &str, visit: Visit) -> Result<()> {
        let (inner, mut disk) = self.on(disk);
        let (fs, mut view) = inner.view(&mut disk);
        fs.list_from(&mut view, path, visit)
    }

    fn read(
        &mut self,
        disk: &mut dyn Disk,
        path: &str,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize> {
        let (inner, mut disk) = self.on(disk);
        let (fs, mut view) = inner.view(&mut disk);
        fs.read_from(&mut view, path, offset, out)
    }

    fn write(&mut self, disk: &mut dyn Disk, path: &str, data: &[u8]) -> Result<()> {
        let (inner, mut disk) = self.on(disk);
        inner.cut(&mut disk, path, 0)?;
        inner.step(&mut disk, |change| {
            change.store(path, data.len() as u64, Some(data))
        })
    }

    fn create(&mut self, disk: &mut dyn Disk, path: &str, size: u64) -> Result<()> {
        let (inner, mut disk) = self.on(disk);
        inner.cut(&mut disk, path, 0)?;
        inner.step(&mut disk, |change| change.store(path, size, None))
    }

    fn modify(&mut self, disk: &mut dyn Disk, path: &str, offset: u64, data: &[u8]) -> Result<()> {
        let (inner, mut disk) = self.on(disk);
        inner.unflushed = true;
        inner.step(&mut disk, |change| change.modify(path, offset, data))
    }

    fn shorten(&mut self, disk: &mut dyn Disk, path: &str, size: u64) -> Result<()> {
        let (inner, mut disk) = self.on(disk);
        inner.cut(&mut disk, path, size)?;
        inner.step(&mut disk, |change| change.shorten(path, size))
    }

    fn write_at(
        &mut self,
        disk: &mut dyn Disk,
        path: &str,
        offset: u64,
        data: &[u8],
    ) -> Result<()> {
        let (inner, mut disk) = self.on(disk);
        let (fs, mut view) = inner.view(&mut disk);
        let inode = fs.resolve(&mut view, path)?;
        inner.unflushed = true;
        write_inside(&mut disk, &inode, offset, data)
    }

    fn make_dir(&mut self, disk: &mut dyn Disk, path: &str) -> Result<()> {
        let (inner, mut disk) = self.on(disk);
        inner.step(&mut disk, |change| change.make_dir(path))
    }

    fn remove(&mut self, disk: &mut dyn Disk, path: &str) -> Result<()> {
        let (inner, mut disk) = self.on(disk);
        inner.cut(&mut disk, path, 0)?;
        inner.step(&mut disk, |change| change.remove(path))
    }

    fn batch(&mut self, disk: &mut dyn Disk, batch: &Batch) -> Result<()> {
        let (inner, mut disk) = self.on(disk);
        batch.each(|step| inner.step(&mut disk, |change| change.step(&step)))
    }

    fn rename(&mut self, disk: &mut dyn Disk, from: &str, to: &str) -> Result<()> {
        let (inner, mut disk) = self.on(disk);
        inner.step(&mut disk, |change| change.rename(from, to))
    }

    fn set_label(&mut self, disk: &mut dyn Disk, label: &str) -> Result<()> {
        let (inner, mut disk) = self.on(disk);
        inner.step(&mut disk, |change| {
            change.set_label(label);
            change.block(0).map(drop)
        })
    }

    fn is_waiting(&self) -> bool {
        self.inner.unflushed || self.inner.memory.blocks.len > 0 || !self.soon.is_empty()
    }

    fn sync(&mut self, disk: &mut dyn Disk) -> Result<()> {
        let (inner, mut disk) = self.on(disk);
        let result = inner.commit(&mut disk);
        let result = match core::mem::take(&mut inner.unflushed) {
            true => result.and(disk.flush()),
            false => result.and(disk.write_all()),
        };
        // Trying again would not bring back what a broken disk has lost.
        if result.is_err() {
            disk.forget();
        }
        result
    }
}

/// Marks the journal as done, after its blocks have reached their places. That mark itself may get
/// lost: then the same blocks are written once more. The next change flushes it before its header,
/// so an old journal never replaces newer blocks.
fn finish_journal(disk: &mut dyn Disk, journal: u64, header: &mut Block) -> Result<()> {
    disk.flush()?;
    put(header, 4, 0u32.to_le_bytes());
    write_block(disk, journal, header)
}

/// What each value of a byte does to a checksum, followed by as many zeros as the number of the
/// table: with that, eight bytes are done at once.
static CRC_TABLES: [[u32; 256]; 8] = {
    let mut tables = [[0; 256]; 8];
    let mut byte = 0;
    while byte < 256 {
        let (mut crc, mut bit) = (byte as u32, 0);
        while bit < 8 {
            crc = crc >> 1 ^ (crc & 1).wrapping_neg() & 0xEDB8_8320;
            bit += 1;
        }
        tables[0][byte] = crc;
        byte += 1;
    }
    let mut zeros = 1;
    while zeros < 8 {
        let mut byte = 0;
        while byte < 256 {
            let crc = tables[zeros - 1][byte];
            tables[zeros][byte] = crc >> 8 ^ tables[0][(crc & 0xFF) as usize];
            byte += 1;
        }
        zeros += 1;
    }
    tables
};

/// Continues a checksum. Start with `!0` and invert the result.
pub fn crc32(crc: u32, data: &[u8]) -> u32 {
    let table = |zeros: usize, word: u32, byte: u32| {
        CRC_TABLES[zeros][(word >> (8 * byte) & 0xFF) as usize]
    };
    let (parts, rest) = data.as_chunks::<8>();
    let crc = parts.iter().fold(crc, |crc, part| {
        let [a, b, c, d, e, f, g, h] = *part;
        let first = crc ^ u32::from_le_bytes([a, b, c, d]);
        let second = u32::from_le_bytes([e, f, g, h]);
        let first =
            table(7, first, 0) ^ table(6, first, 1) ^ table(5, first, 2) ^ table(4, first, 3);
        first
            ^ table(3, second, 0)
            ^ table(2, second, 1)
            ^ table(1, second, 2)
            ^ table(0, second, 3)
    });
    rest.iter().fold(crc, |crc, byte| {
        crc >> 8 ^ table(0, crc ^ u32::from(*byte), 0)
    })
}
