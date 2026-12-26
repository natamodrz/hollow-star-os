//! FAT32 with long file names.

use crate::disk::{Disk, Error, Result, SECTOR, put, u16_at, u32_at};
use crate::{Entry, FileSystem, Visit, split_path};

const SLOT: usize = 32;
/// Limit of the format. It also ends directories that were damaged and form a circle.
const MAX_SLOTS: usize = 65536;
const SLOTS_PER_SECTOR: usize = SECTOR / SLOT;

// Attributes of a directory entry.
const VOLUME: u8 = 0x08;
const DIRECTORY: u8 = 0x10;
const ARCHIVE: u8 = 0x20;
const LONG_NAME: u8 = 0x0F;

const DELETED: u8 = 0xE5;
const LAST_PART: u8 = 0x40;
const PART_CHARS: usize = 13;
const MAX_PARTS: usize = 20;
/// Where a part of a long name keeps its characters.
const CHAR_OFFSETS: [usize; PART_CHARS] = [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30];

const ENTRY_MASK: u32 = 0x0FFF_FFFF;
const END: u32 = 0x0FFF_FFFF;

type Slot = [u8; SLOT];

#[derive(Clone, Copy)]
pub struct Fat32 {
    cluster_sectors: u64,
    fat_start: u64,
    fat_sectors: u64,
    fats: u64,
    data_start: u64,
    root: u32,
    /// End of the valid cluster numbers, which begin at 2.
    end: u32,
    info_sector: u64,
    /// Name of the volume, padded with spaces.
    label: [u8; 11],
    /// No cluster below this one is free.
    first_free: u32,
    free: Option<u32>,
}

/// Directory entry and the position of its slots.
#[derive(Clone, Copy)]
struct Found {
    dir: u32,
    first_slot: usize,
    last_slot: usize,
    cluster: u32,
    size: u32,
    is_dir: bool,
}

impl Found {
    fn entry(&self) -> Entry {
        Entry {
            size: self.size.into(),
            is_dir: self.is_dir,
        }
    }
}

impl Fat32 {
    pub fn mount(disk: &mut dyn Disk) -> Result<Self> {
        let mut boot = [0; SECTOR];
        disk.read(0, &mut boot)?;
        let cluster_sectors = u64::from(boot[13]);
        let fat_start = u64::from(u16_at(&boot, 14));
        let fats = u64::from(boot[16]);
        let fat_sectors = u64::from(u32_at(&boot, 36));
        let sectors = u64::from(u32_at(&boot, 32)).min(disk.sectors());
        let data_start = fat_start + fats * fat_sectors;
        let valid = u16_at(&boot, 510) == 0xAA55
            && usize::from(u16_at(&boot, 11)) == SECTOR
            && cluster_sectors.is_power_of_two()
            // FAT12 and FAT16 have these fields.
            && u16_at(&boot, 17) == 0
            && u16_at(&boot, 22) == 0
            && fats > 0
            && data_start < sectors;
        if !valid {
            return Err(Error::Damaged);
        }
        let clusters = (sectors - data_start) / cluster_sectors;
        let covered = fat_sectors * (SECTOR / 4) as u64;
        // Counting the free clusters of a large disk would take long.
        let info_sector = u16_at(&boot, 48).into();
        let mut info = [0; SECTOR];
        disk.read(info_sector, &mut info)?;
        let known = info.starts_with(b"RRaA") && u32_at(&info, 488) <= clusters as u32;
        let free = known.then(|| u32_at(&info, 488));
        let mut label = [0; 11];
        label.copy_from_slice(&boot[71..82]);
        let mut fs = Self {
            cluster_sectors,
            fat_start,
            fat_sectors,
            fats,
            data_start,
            root: u32_at(&boot, 44),
            end: (clusters + 2).min(covered).min(0x0FFF_FFF0) as u32,
            info_sector,
            first_free: 2,
            free,
            label,
        };
        // Other systems keep the name in the root directory and show that one.
        if let Ok(Some((_, slot))) = fs.volume_slot(disk) {
            fs.label.copy_from_slice(&slot[..11]);
        }
        if &fs.label == b"NO NAME    " {
            fs.label = [b' '; 11];
        }
        Ok(fs)
    }

    /// The entry with the name of the volume in the root directory, and its number.
    fn volume_slot(&self, disk: &mut dyn Disk) -> Result<Option<(usize, Slot)>> {
        let mut index = 0;
        while let Some(slot) = self.slot(disk, self.root, index)? {
            match (slot[0], slot[11]) {
                (0, _) => break,
                (DELETED, _) | (_, LONG_NAME) => {}
                (_, attributes) if attributes & VOLUME != 0 => return Ok(Some((index, slot))),
                _ => {}
            }
            index += 1;
        }
        Ok(None)
    }

    /// Creates an empty file system on the whole disk, which must have at least 33 MiB.
    pub fn format(disk: &mut dyn Disk, label: &str) -> Result<()> {
        const RESERVED: u64 = 32;
        const MIN_CLUSTERS: u64 = 65525;
        let sectors = disk.sectors().min(u32::MAX.into());
        let mut cluster = 8;
        while cluster > 1 && sectors / cluster < MIN_CLUSTERS + 2048 {
            cluster /= 2;
        }
        while cluster < 64 && sectors / cluster > 2 << 20 {
            cluster *= 2;
        }
        let fat_sectors = (sectors / cluster + 2).div_ceil((SECTOR / 4) as u64);
        let data_start = RESERVED + 2 * fat_sectors;
        if sectors < data_start + MIN_CLUSTERS * cluster {
            return Err(Error::NoSpace);
        }

        let zero = [0; SECTOR];
        crate::disk::write_zeros(disk, 0, data_start + cluster)?;
        let mut boot = zero;
        put(&mut boot, 0, [0xEB, 0x58, 0x90]);
        put(&mut boot, 3, *b"HOLLOW  ");
        put(&mut boot, 11, (SECTOR as u16).to_le_bytes());
        boot[13] = cluster as u8;
        put(&mut boot, 14, (RESERVED as u16).to_le_bytes());
        boot[16] = 2; // FATs
        boot[21] = 0xF8; // hard disk
        put(&mut boot, 24, 63u16.to_le_bytes()); // sectors per track
        put(&mut boot, 26, 255u16.to_le_bytes()); // heads
        put(&mut boot, 32, (sectors as u32).to_le_bytes());
        put(&mut boot, 36, (fat_sectors as u32).to_le_bytes());
        put(&mut boot, 44, 2u32.to_le_bytes()); // root directory
        put(&mut boot, 48, 1u16.to_le_bytes()); // information sector
        put(&mut boot, 50, 6u16.to_le_bytes()); // backup of the boot sector
        boot[64] = 0x80;
        boot[66] = 0x29;
        put(&mut boot, 67, (sectors as u32 ^ 0x4853_4F53).to_le_bytes());
        put(&mut boot, 71, volume_name(label));
        put(&mut boot, 82, *b"FAT32   ");
        put(&mut boot, 510, [0x55, 0xAA]);
        let mut info = zero;
        put(&mut info, 0, *b"RRaA");
        put(&mut info, 484, *b"rrAa");
        put(&mut info, 488, [0xFF; 8]); // unknown number of free clusters
        put(&mut info, 510, [0x55, 0xAA]);
        for copy in [0, 6] {
            disk.write(copy, &boot)?;
            disk.write(copy + 1, &info)?;
        }
        let mut fat = zero;
        put(&mut fat, 0, 0x0FFF_FFF8u32.to_le_bytes());
        put(&mut fat, 4, END.to_le_bytes());
        put(&mut fat, 8, END.to_le_bytes());
        disk.write(RESERVED, &fat)?;
        disk.write(RESERVED + fat_sectors, &fat)?;
        let name = volume_name(label);
        if name != [b' '; 11] {
            let mut root = zero;
            root[..SLOT].copy_from_slice(&short_entry(&name, VOLUME, 0, 0));
            disk.write(data_start, &root)?;
        }
        disk.flush()
    }

    fn cluster_bytes(&self) -> usize {
        self.cluster_sectors as usize * SECTOR
    }

    fn lba(&self, cluster: u32) -> Result<u64> {
        if (2..self.end).contains(&cluster) {
            Ok(self.data_start + u64::from(cluster - 2) * self.cluster_sectors)
        } else {
            Err(Error::Damaged)
        }
    }

    /// Next cluster of a chain.
    fn next(&self, disk: &mut dyn Disk, cluster: u32) -> Result<Option<u32>> {
        self.lba(cluster)?;
        let mut sector = [0; SECTOR];
        let index = cluster as usize;
        disk.read(self.fat_start + (index * 4 / SECTOR) as u64, &mut sector)?;
        match u32_at(&sector, index * 4 % SECTOR) & ENTRY_MASK {
            0x0FFF_FFF8.. => Ok(None),
            next => self.lba(next).map(|_| Some(next)),
        }
    }

    /// Changes FAT entries from `last` down to `first`. `change` gets a cluster and its entry.
    fn update(
        &self,
        disk: &mut dyn Disk,
        first: u32,
        last: u32,
        mut change: impl FnMut(u32, u32) -> Option<u32>,
    ) -> Result<()> {
        let per_sector = (SECTOR / 4) as u32;
        let mut sector = [0; SECTOR];
        for number in (first / per_sector..=last / per_sector).rev() {
            disk.read(self.fat_start + u64::from(number), &mut sector)?;
            let mut changed = false;
            let start = number * per_sector;
            for cluster in (start.max(first)..=last.min(start + per_sector - 1)).rev() {
                let at = (cluster - start) as usize * 4;
                let old = u32_at(&sector, at);
                if let Some(new) = change(cluster, old & ENTRY_MASK) {
                    put(&mut sector, at, (old & !ENTRY_MASK | new).to_le_bytes());
                    changed = true;
                }
            }
            for copy in 0..if changed { self.fats } else { 0 } {
                let start = self.fat_start + copy * self.fat_sectors;
                disk.write(start + u64::from(number), &sector)?;
            }
        }
        Ok(())
    }

    /// Calls `visit` for each free cluster from `first_free` until it returns `false`.
    fn scan_free(&self, disk: &mut dyn Disk, mut visit: impl FnMut(u32) -> bool) -> Result<()> {
        let mut sector = [0; SECTOR];
        let mut loaded = u64::MAX;
        for cluster in self.first_free..self.end {
            let number = u64::from(cluster) * 4 / SECTOR as u64;
            if number != loaded {
                disk.read(self.fat_start + number, &mut sector)?;
                loaded = number;
            }
            let free = u32_at(&sector, cluster as usize * 4 % SECTOR) & ENTRY_MASK == 0;
            if free && !visit(cluster) {
                break;
            }
        }
        Ok(())
    }

    /// Allocates a chain of `count` clusters.
    fn allocate(&mut self, disk: &mut dyn Disk, count: u32) -> Result<u32> {
        let (mut seen, mut first, mut last) = (0, 0, 0);
        self.scan_free(disk, |cluster| {
            if seen == 0 {
                first = cluster;
            }
            seen += 1;
            last = cluster;
            seen < count
        })?;
        if seen < count {
            return Err(Error::NoSpace);
        }
        // Backwards, so that each entry is written once with its final value.
        let mut next = END;
        self.update(disk, first, last, |cluster, old| {
            (old == 0).then(|| core::mem::replace(&mut next, cluster))
        })?;
        self.forget_free_count(disk)?;
        self.first_free = last + 1;
        self.free = self.free.map(|free| free.saturating_sub(count));
        Ok(first)
    }

    fn release(&mut self, disk: &mut dyn Disk, start: u32) -> Result<()> {
        let mut next = (start != 0).then_some(start);
        while let Some(first) = next {
            // Consecutive clusters are released together.
            let mut last = first;
            next = self.next(disk, last)?;
            while next == Some(last + 1) {
                last += 1;
                next = self.next(disk, last)?;
            }
            self.update(disk, first, last, |_, _| Some(0))?;
            self.first_free = self.first_free.min(first);
            self.free = self.free.map(|free| free + last - first + 1);
        }
        self.forget_free_count(disk)
    }

    /// The number stored for other systems is wrong now. They count again if it is unknown.
    fn forget_free_count(&self, disk: &mut dyn Disk) -> Result<()> {
        let mut info = [0; SECTOR];
        disk.read(self.info_sector, &mut info)?;
        if info.starts_with(b"RRaA") && info[488..496] != [0xFF; 8] {
            put(&mut info, 488, [0xFF; 8]);
            disk.write(self.info_sector, &info)?;
        }
        Ok(())
    }

    /// Sector and offset of a directory slot. `None`: behind the end of the directory.
    fn slot_position(
        &self,
        disk: &mut dyn Disk,
        dir: u32,
        slot: usize,
    ) -> Result<Option<(u64, usize)>> {
        let sector = slot / SLOTS_PER_SECTOR;
        let mut cluster = dir;
        for _ in 0..sector as u64 / self.cluster_sectors {
            match self.next(disk, cluster)? {
                Some(next) => cluster = next,
                None => return Ok(None),
            }
        }
        let lba = self.lba(cluster)? + sector as u64 % self.cluster_sectors;
        Ok(Some((lba, slot % SLOTS_PER_SECTOR * SLOT)))
    }

    fn slot(&self, disk: &mut dyn Disk, dir: u32, slot: usize) -> Result<Option<Slot>> {
        let Some((lba, at)) = self.slot_position(disk, dir, slot)? else {
            return Ok(None);
        };
        if slot >= MAX_SLOTS {
            return Err(Error::NoSpace);
        }
        let mut sector = [0; SECTOR];
        disk.read(lba, &mut sector)?;
        let mut data = [0; SLOT];
        data.copy_from_slice(&sector[at..at + SLOT]);
        Ok(Some(data))
    }

    fn change_slot(
        &self,
        disk: &mut dyn Disk,
        dir: u32,
        slot: usize,
        change: impl FnOnce(&mut [u8]),
    ) -> Result<()> {
        let (lba, at) = self.slot_position(disk, dir, slot)?.ok_or(Error::Damaged)?;
        let mut sector = [0; SECTOR];
        disk.read(lba, &mut sector)?;
        change(&mut sector[at..at + SLOT]);
        disk.write(lba, &sector)
    }

    /// Calls `visit` for each entry until it returns `false`.
    fn walk(
        &self,
        disk: &mut dyn Disk,
        dir: u32,
        visit: &mut dyn FnMut(&str, &Slot, Found) -> bool,
    ) -> Result<()> {
        let mut long = LongName::default();
        let mut index = 0;
        while let Some(slot) = self.slot(disk, dir, index)? {
            match (slot[0], slot[11]) {
                (0, _) => break,
                (DELETED, _) => long = LongName::default(),
                (_, LONG_NAME) => long.add(&slot, index),
                (_, attributes) if attributes & VOLUME != 0 => long = LongName::default(),
                (first, attributes) => {
                    let mut text = [0; 4 * PART_CHARS * MAX_PARTS];
                    let found = Found {
                        dir,
                        first_slot: long.first_slot(&slot).unwrap_or(index),
                        last_slot: index,
                        cluster: u32::from(u16_at(&slot, 20)) << 16 | u32::from(u16_at(&slot, 26)),
                        size: u32_at(&slot, 28),
                        is_dir: attributes & DIRECTORY != 0,
                    };
                    let name = long.decode(&slot, &mut text);
                    // `.` and `..` are no real entries.
                    if first != b'.' && !visit(name, &slot, found) {
                        break;
                    }
                    long = LongName::default();
                }
            }
            index += 1;
        }
        Ok(())
    }

    fn find(&self, disk: &mut dyn Disk, dir: u32, wanted: &str) -> Result<Option<Found>> {
        let mut result = None;
        self.walk(disk, dir, &mut |name, _, found| {
            if same_name(name, wanted) {
                result = Some(found);
            }
            result.is_none()
        })?;
        Ok(result)
    }

    /// `None` is the root directory.
    fn resolve(&self, disk: &mut dyn Disk, path: &str) -> Result<Option<Found>> {
        let mut current = None;
        for name in path.split('/').filter(|n| !n.is_empty()) {
            let dir = self.dir(current)?;
            current = Some(self.find(disk, dir, name)?.ok_or(Error::NotFound)?);
        }
        Ok(current)
    }

    /// First cluster of a directory.
    fn dir(&self, found: Option<Found>) -> Result<u32> {
        match found {
            None => Ok(self.root),
            Some(found) if found.is_dir => Ok(found.cluster),
            Some(_) => Err(Error::NotDir),
        }
    }

    /// Adds an entry to a directory.
    fn create(
        &mut self,
        disk: &mut dyn Disk,
        dir: u32,
        name: &str,
        attributes: u8,
        cluster: u32,
        size: u32,
    ) -> Result<()> {
        let mut chars = [0xFFFF; PART_CHARS * MAX_PARTS];
        let mut len = 0;
        for char in name.encode_utf16() {
            // The slots have room for 260, but the format allows 255.
            if len == 255 {
                return Err(Error::BadName);
            }
            chars[len] = char;
            len += 1;
        }
        chars[len] = 0;
        let parts = len.div_ceil(PART_CHARS);
        let short = self.short_name(disk, dir, name)?;

        let start = self.free_slots(disk, dir, parts + 1)?;
        for part in (0..parts).rev() {
            self.change_slot(disk, dir, start + parts - 1 - part, |slot| {
                slot.fill(0);
                slot[0] = part as u8 + 1;
                if part == parts - 1 {
                    slot[0] |= LAST_PART;
                }
                slot[11] = LONG_NAME;
                slot[13] = checksum(&short);
                for (at, char) in CHAR_OFFSETS.iter().zip(&chars[part * PART_CHARS..]) {
                    put(slot, *at, char.to_le_bytes());
                }
            })?;
        }
        self.change_slot(disk, dir, start + parts, |slot| {
            slot.copy_from_slice(&short_entry(&short, attributes, cluster, size));
        })
    }

    /// Finds consecutive free slots and extends the directory if needed.
    fn free_slots(&mut self, disk: &mut dyn Disk, dir: u32, count: usize) -> Result<usize> {
        let (mut index, mut free, mut at_end) = (0, 0, false);
        while free < count {
            match self.slot(disk, dir, index)? {
                Some(slot) => {
                    // Everything behind the first zero is unused.
                    at_end |= slot[0] == 0;
                    free = if at_end || slot[0] == DELETED {
                        free + 1
                    } else {
                        0
                    };
                    index += 1;
                }
                None => {
                    let mut last = dir;
                    while let Some(next) = self.next(disk, last)? {
                        last = next;
                    }
                    let new = self.empty_cluster(disk)?;
                    self.update(disk, last, last, |_, _| Some(new))?;
                }
            }
        }
        // Old data behind the previous end must not become visible.
        if at_end && (self.slot(disk, dir, index)?).is_some_and(|next| next[0] != 0) {
            self.change_slot(disk, dir, index, |next| next[0] = 0)?;
        }
        Ok(index - count)
    }

    fn empty_cluster(&mut self, disk: &mut dyn Disk) -> Result<u32> {
        let cluster = self.allocate(disk, 1)?;
        for sector in 0..self.cluster_sectors {
            disk.write(self.lba(cluster)? + sector, &[0; SECTOR])?;
        }
        Ok(cluster)
    }

    /// Unique 8.3 name for systems without long names.
    fn short_name(&self, disk: &mut dyn Disk, dir: u32, name: &str) -> Result<[u8; 11]> {
        let (base, extension) = name.rsplit_once('.').unwrap_or((name, ""));
        let simple = |text: &str, out: &mut [u8]| {
            let letters = text.bytes().filter(u8::is_ascii_alphanumeric);
            for (target, byte) in out.iter_mut().zip(letters) {
                *target = byte.to_ascii_uppercase();
            }
        };
        let mut short = [b' '; 11];
        simple(base, &mut short[..8]);
        simple(extension, &mut short[8..]);
        let used = short[..8].iter().take_while(|b| **b != b' ').count();
        for number in 1..1_000_000u32 {
            let digits = number.ilog10() as usize + 1;
            let mut at = used.min(7 - digits);
            short[at] = b'~';
            let mut rest = number;
            for digit in (0..digits).rev() {
                short[at + 1 + digit] = b'0' + (rest % 10) as u8;
                rest /= 10;
            }
            at += 1 + digits;
            short[at..8].fill(b' ');
            let mut taken = false;
            self.walk(disk, dir, &mut |_, slot, _| {
                taken = slot[..11] == short;
                !taken
            })?;
            if !taken {
                return Ok(short);
            }
        }
        Err(Error::NoSpace)
    }

    fn delete(&self, disk: &mut dyn Disk, found: Found) -> Result<()> {
        for slot in found.first_slot..=found.last_slot {
            self.change_slot(disk, found.dir, slot, |slot| slot[0] = DELETED)?;
        }
        Ok(())
    }

    /// The parent directory and the last name of a path that will be created.
    fn parent<'p>(&self, disk: &mut dyn Disk, path: &'p str) -> Result<(u32, &'p str)> {
        let (parent, name) = split_path(path)?;
        let forbidden = |c: char| c < ' ' || "\"*:<>?\\|".contains(c);
        if name.contains(forbidden) || name.ends_with(['.', ' ']) {
            return Err(Error::BadName);
        }
        let parent = self.resolve(disk, parent)?;
        Ok((self.dir(parent)?, name))
    }

    /// Writes `data` into the clusters from `next` on.
    fn fill(&self, disk: &mut dyn Disk, mut next: Option<u32>, data: &[u8]) -> Result<()> {
        let mut rest = data;
        while !rest.is_empty() {
            let first = next.ok_or(Error::Damaged)?;
            let lba = self.lba(first)?;
            // Consecutive clusters are written together.
            let mut bytes = self.cluster_bytes();
            let mut last = first;
            next = self.next(disk, last)?;
            while next == Some(last + 1) && bytes < rest.len() {
                last += 1;
                bytes += self.cluster_bytes();
                next = self.next(disk, last)?;
            }
            let part;
            (part, rest) = rest.split_at(bytes.min(rest.len()));
            let whole = part.len() - part.len() % SECTOR;
            if whole > 0 {
                disk.write(lba, &part[..whole])?;
            }
            if whole < part.len() {
                let mut last = [0; SECTOR];
                last[..part.len() - whole].copy_from_slice(&part[whole..]);
                disk.write(lba + (whole / SECTOR) as u64, &last)?;
            }
        }
        Ok(())
    }

    /// The cluster `count` places behind `cluster` in its chain.
    fn skip(&self, disk: &mut dyn Disk, mut cluster: u32, count: u64) -> Result<u32> {
        for _ in 0..count {
            cluster = self.next(disk, cluster)?.ok_or(Error::Damaged)?;
        }
        Ok(cluster)
    }

    /// Writes the first cluster and the size into the entry of a file.
    fn set_contents(
        &self,
        disk: &mut dyn Disk,
        found: Found,
        cluster: u32,
        size: u32,
    ) -> Result<()> {
        self.change_slot(disk, found.dir, found.last_slot, |slot| {
            put(slot, 20, ((cluster >> 16) as u16).to_le_bytes());
            put(slot, 26, (cluster as u16).to_le_bytes());
            put(slot, 28, size.to_le_bytes());
        })
    }

    /// Creates or replaces a file of `size` bytes, with `data` or with contents written later.
    fn store(
        &mut self,
        disk: &mut dyn Disk,
        path: &str,
        size: u64,
        data: Option<&[u8]>,
    ) -> Result<()> {
        let (dir, name) = self.parent(disk, path)?;
        let old = self.find(disk, dir, name)?;
        if old.is_some_and(|old| old.is_dir) {
            return Err(Error::IsDir);
        }
        // FAT32 files end before 4 GiB.
        let size = u32::try_from(size).map_err(|_| Error::NoSpace)?;
        let clusters = (size as usize).div_ceil(self.cluster_bytes()) as u32;
        let start = match clusters {
            0 => 0,
            _ => self.allocate(disk, clusters)?,
        };
        if let Some(data) = data {
            self.fill(disk, (start != 0).then_some(start), data)?;
        }
        // The old contents stay in place until the new ones are complete.
        disk.flush()?;
        match old {
            Some(old) => {
                self.set_contents(disk, old, start, size)?;
                disk.flush()?;
                self.release(disk, old.cluster)?;
            }
            None => self.create(disk, dir, name, ARCHIVE, start, size)?,
        }
        disk.flush()
    }
}

impl FileSystem for Fat32 {
    fn label(&self) -> &str {
        let label = core::str::from_utf8(&self.label).unwrap_or("");
        label.trim_end_matches([' ', '\0'])
    }

    fn set_label(&mut self, disk: &mut dyn Disk, label: &str) -> Result<()> {
        let name = volume_name(label);
        let mut boot = [0; SECTOR];
        for copy in [0, 6] {
            disk.read(copy, &mut boot)?;
            if u16_at(&boot, 510) == 0xAA55 {
                put(
                    &mut boot,
                    71,
                    if name == [b' '; 11] {
                        *b"NO NAME    "
                    } else {
                        name
                    },
                );
                disk.write(copy, &boot)?;
            }
        }
        match self.volume_slot(disk)? {
            Some((index, _)) if name == [b' '; 11] => {
                self.change_slot(disk, self.root, index, |slot| slot[0] = DELETED)?
            }
            Some((index, _)) => self.change_slot(disk, self.root, index, |slot| {
                slot[..11].copy_from_slice(&name)
            })?,
            None if name == [b' '; 11] => {}
            None => {
                let index = self.free_slots(disk, self.root, 1)?;
                let entry = short_entry(&name, VOLUME, 0, 0);
                self.change_slot(disk, self.root, index, |slot| slot.copy_from_slice(&entry))?;
            }
        }
        self.label = name;
        disk.flush()
    }

    fn name(&self) -> &'static str {
        "FAT32"
    }

    fn writable(&self) -> bool {
        true
    }

    fn free_bytes(&mut self, disk: &mut dyn Disk) -> Result<u64> {
        let free = match self.free {
            Some(free) => free,
            None => {
                let mut count = 0;
                self.scan_free(disk, |_| {
                    count += 1;
                    true
                })?;
                count
            }
        };
        self.free = Some(free);
        Ok(u64::from(free) * self.cluster_bytes() as u64)
    }

    fn stat(&mut self, disk: &mut dyn Disk, path: &str) -> Result<Entry> {
        let found = self.resolve(disk, path)?;
        Ok(found.map_or(Entry::DIR, |found| found.entry()))
    }

    fn list(&mut self, disk: &mut dyn Disk, path: &str, visit: Visit) -> Result<()> {
        let dir = self.resolve(disk, path)?;
        self.walk(disk, self.dir(dir)?, &mut |name, _, found| {
            visit(name, found.entry());
            true
        })
    }

    fn read(
        &mut self,
        disk: &mut dyn Disk,
        path: &str,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize> {
        let found = self.resolve(disk, path)?.ok_or(Error::IsDir)?;
        if found.is_dir {
            return Err(Error::IsDir);
        }
        let len = u64::from(found.size).saturating_sub(offset);
        let len = len.min(out.len() as u64) as usize;
        let size = self.cluster_bytes();
        let mut skip = offset;
        let (mut next, mut done) = (Some(found.cluster), 0);
        while done < len {
            let mut cluster = next.ok_or(Error::Damaged)?;
            if skip >= size as u64 {
                skip -= size as u64;
                next = self.next(disk, cluster)?;
                continue;
            }
            // Reads neighbouring clusters at once.
            let (start, mut bytes) = (self.lba(cluster)?, size);
            loop {
                next = self.next(disk, cluster)?;
                if next != Some(cluster + 1) || bytes >= len - done + skip as usize {
                    break;
                }
                cluster += 1;
                bytes += size;
            }
            let from = skip as usize;
            let count = (bytes - from).min(len - done);
            read_bytes(disk, start, from, &mut out[done..done + count])?;
            done += count;
            skip = 0;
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
        let found = self.resolve(disk, path)?.ok_or(Error::NotFound)?;
        if found.is_dir {
            return Err(Error::IsDir);
        }
        let size = self.cluster_bytes() as u64;
        if !offset.is_multiple_of(size) || offset + data.len() as u64 > u64::from(found.size) {
            return Err(Error::BadName);
        }
        let next = match found.cluster {
            0 => None,
            first if data.is_empty() => Some(first),
            first => Some(self.skip(disk, first, offset / size)?),
        };
        self.fill(disk, next, data)?;
        disk.flush()
    }

    fn modify(&mut self, disk: &mut dyn Disk, path: &str, offset: u64, data: &[u8]) -> Result<()> {
        let mut found = self.resolve(disk, path)?.ok_or(Error::IsDir)?;
        if found.is_dir {
            return Err(Error::IsDir);
        }
        let old_size = u64::from(found.size);
        let end = offset.checked_add(data.len() as u64);
        let end = end.filter(|_| offset <= old_size).ok_or(Error::BadName)?;
        // FAT32 files end before 4 GiB.
        let new_size = u32::try_from(end.max(old_size)).map_err(|_| Error::NoSpace)?;
        if data.is_empty() {
            return Ok(());
        }
        let bytes = self.cluster_bytes() as u64;
        let (have, needed) = (old_size.div_ceil(bytes), end.div_ceil(bytes));
        // The cluster where `data` begins. New ones follow the last one that has contents.
        let (mut next, mut skip) = (None, offset % bytes);
        if offset / bytes < have {
            next = Some(self.skip(disk, found.cluster, offset / bytes)?);
        }
        if needed > have {
            let new = self.allocate(disk, (needed - have) as u32)?;
            if have == 0 {
                found.cluster = new;
            } else {
                let (from, behind) = match next {
                    Some(cluster) => (cluster, have - 1 - offset / bytes),
                    None => (found.cluster, have - 1),
                };
                let last = self.skip(disk, from, behind)?;
                self.update(disk, last, last, |_, _| Some(new))?;
            }
            next = next.or(Some(new));
        }
        // The first and the last sector may keep some of what they have.
        let mut rest = data;
        while !rest.is_empty() {
            let cluster = next.ok_or(Error::Damaged)?;
            let inside = (skip % SECTOR as u64) as usize;
            if skip == 0 && rest.len() as u64 >= bytes {
                let whole = rest.len() - rest.len() % bytes as usize;
                self.fill(disk, Some(cluster), &rest[..whole])?;
                rest = &rest[whole..];
                if !rest.is_empty() {
                    next = Some(self.skip(disk, cluster, whole as u64 / bytes)?);
                }
                continue;
            }
            let count = rest.len().min(SECTOR - inside);
            let lba = self.lba(cluster)? + skip / SECTOR as u64;
            let mut sector = [0; SECTOR];
            if count < SECTOR {
                disk.read(lba, &mut sector)?;
                let place = end - rest.len() as u64 - inside as u64;
                let kept = old_size.saturating_sub(place).min(SECTOR as u64) as usize;
                sector[kept..].fill(0);
            }
            sector[inside..inside + count].copy_from_slice(&rest[..count]);
            disk.write(lba, &sector)?;
            rest = &rest[count..];
            skip += count as u64;
            if skip == bytes {
                skip = 0;
                next = self.next(disk, cluster)?;
            }
        }
        if new_size != found.size {
            self.set_contents(disk, found, found.cluster, new_size)?;
        }
        Ok(())
    }

    fn shorten(&mut self, disk: &mut dyn Disk, path: &str, size: u64) -> Result<()> {
        let found = self.resolve(disk, path)?.ok_or(Error::IsDir)?;
        if found.is_dir {
            return Err(Error::IsDir);
        }
        if size < found.size.into() {
            let clusters = size.div_ceil(self.cluster_bytes() as u64);
            let rest = match clusters {
                0 => {
                    self.set_contents(disk, found, 0, 0)?;
                    disk.flush()?;
                    Some(found.cluster)
                }
                _ => {
                    self.set_contents(disk, found, found.cluster, size as u32)?;
                    disk.flush()?;
                    let last = self.skip(disk, found.cluster, clusters - 1)?;
                    let rest = self.next(disk, last)?;
                    self.update(disk, last, last, |_, _| Some(END))?;
                    rest
                }
            };
            self.release(disk, rest.unwrap_or(0))?;
        }
        disk.flush()
    }

    fn make_dir(&mut self, disk: &mut dyn Disk, path: &str) -> Result<()> {
        let (dir, name) = self.parent(disk, path)?;
        if let Some(found) = self.find(disk, dir, name)? {
            return if found.is_dir {
                Ok(())
            } else {
                Err(Error::NotDir)
            };
        }
        let cluster = self.empty_cluster(disk)?;
        // Entries in the root directory point to parent 0.
        let parent = if dir == self.root { 0 } else { dir };
        for (slot, name, target) in [(0, b".          ", cluster), (1, b"..         ", parent)] {
            self.change_slot(disk, cluster, slot, |slot| {
                slot.copy_from_slice(&short_entry(name, DIRECTORY, target, 0));
            })?;
        }
        self.create(disk, dir, name, DIRECTORY, cluster, 0)?;
        disk.flush()
    }

    fn remove(&mut self, disk: &mut dyn Disk, path: &str) -> Result<()> {
        let (dir, name) = self.parent(disk, path)?;
        let found = self.find(disk, dir, name)?.ok_or(Error::NotFound)?;
        if found.is_dir {
            let mut empty = true;
            self.walk(disk, found.cluster, &mut |_, _, _| {
                empty = false;
                false
            })?;
            if !empty {
                return Err(Error::NotEmpty);
            }
        }
        self.delete(disk, found)?;
        disk.flush()?;
        self.release(disk, found.cluster)?;
        disk.flush()
    }

    fn rename(&mut self, disk: &mut dyn Disk, from: &str, to: &str) -> Result<()> {
        let (dir, name) = self.parent(disk, from)?;
        let found = self.find(disk, dir, name)?.ok_or(Error::NotFound)?;
        let (target, new_name) = self.parent(disk, to)?;
        if let Some(other) = self.find(disk, target, new_name)?
            && (other.dir, other.first_slot) != (found.dir, found.first_slot)
        {
            return Err(Error::Exists);
        }
        // A directory cannot be moved into itself.
        let (mut part, parents) = (self.root, to.trim_end_matches('/'));
        let parents = parents.rsplit_once('/').map_or("", |path| path.0);
        for name in parents.split('/').filter(|name| !name.is_empty()) {
            part = self.find(disk, part, name)?.ok_or(Error::NotFound)?.cluster;
            if found.is_dir && part == found.cluster {
                return Err(Error::BadName);
            }
        }
        let attributes = if found.is_dir { DIRECTORY } else { ARCHIVE };
        let (cluster, size) = (found.cluster, found.size);
        // For a moment, there are both names, so that the file cannot get lost.
        self.create(disk, target, new_name, attributes, cluster, size)?;
        disk.flush()?;
        self.delete(disk, found)?;
        if found.is_dir && dir != target {
            let parent = if target == self.root { 0 } else { target };
            self.change_slot(disk, cluster, 1, |slot| {
                put(slot, 20, ((parent >> 16) as u16).to_le_bytes());
                put(slot, 26, (parent as u16).to_le_bytes());
            })?;
        }
        disk.flush()
    }
}

/// Collects the parts of a long name, which are stored before the entry and in reverse order.
struct LongName {
    chars: [u16; PART_CHARS * MAX_PARTS],
    first_slot: usize,
    checksum: u8,
    /// Number of the part read last, `1` when complete.
    part: usize,
    parts: usize,
}

impl Default for LongName {
    fn default() -> Self {
        Self {
            chars: [0; PART_CHARS * MAX_PARTS],
            first_slot: 0,
            checksum: 0,
            part: 0,
            parts: 0,
        }
    }
}

impl LongName {
    fn add(&mut self, slot: &Slot, index: usize) {
        let part = usize::from(slot[0] & !LAST_PART);
        if slot[0] & LAST_PART != 0 {
            *self = Self::default();
            self.first_slot = index;
            self.checksum = slot[13];
            self.parts = part;
        } else if part + 1 != self.part || slot[13] != self.checksum {
            *self = Self::default();
            return;
        }
        if !(1..=MAX_PARTS).contains(&part) {
            *self = Self::default();
            return;
        }
        self.part = part;
        for (i, at) in CHAR_OFFSETS.iter().enumerate() {
            self.chars[(part - 1) * PART_CHARS + i] = u16_at(slot, *at);
        }
    }

    fn belongs_to(&self, entry: &Slot) -> bool {
        self.part == 1 && checksum(&entry[..11]) == self.checksum
    }

    fn first_slot(&self, entry: &Slot) -> Option<usize> {
        self.belongs_to(entry).then_some(self.first_slot)
    }

    /// The long name, or the short one if there is none.
    fn decode<'t>(&self, entry: &Slot, text: &'t mut [u8]) -> &'t str {
        let mut len = 0;
        let mut push = |char: char| len += char.encode_utf8(&mut text[len..]).len();
        if self.belongs_to(entry) {
            let chars = self.chars[..self.parts * PART_CHARS].iter().copied();
            for char in char::decode_utf16(chars.take_while(|c| *c != 0)) {
                push(char.unwrap_or(char::REPLACEMENT_CHARACTER));
            }
        } else {
            // Windows stores lower-case short names as two flags.
            for (part, lower) in [(&entry[..8], 0x08), (&entry[8..11], 0x10)] {
                let part = part.trim_ascii_end();
                if lower == 0x10 && !part.is_empty() {
                    push('.');
                }
                for byte in part {
                    let byte = match byte {
                        b' '..=b'~' if entry[12] & lower != 0 => byte.to_ascii_lowercase(),
                        b' '..=b'~' => *byte,
                        _ => b'_',
                    };
                    push(byte.into());
                }
            }
        }
        core::str::from_utf8(&text[..len]).unwrap_or("?")
    }
}

fn same_name(a: &str, b: &str) -> bool {
    a.chars()
        .flat_map(char::to_lowercase)
        .eq(b.chars().flat_map(char::to_lowercase))
}

/// A name of a volume as FAT keeps it: 11 capital letters, digits and some signs.
pub fn volume_name(label: &str) -> [u8; 11] {
    let mut name = [b' '; 11];
    for (target, c) in name.iter_mut().zip(label.chars()) {
        *target = match c.to_ascii_uppercase() {
            c @ ('A'..='Z'
            | '0'..='9'
            | ' '
            | '-'
            | '_'
            | '!'
            | '#'
            | '$'
            | '%'
            | '&'
            | '('
            | ')') => c as u8,
            'Ą' | 'ą' => b'A',
            'Ć' | 'ć' => b'C',
            'Ę' | 'ę' => b'E',
            'Ł' | 'ł' => b'L',
            'Ń' | 'ń' => b'N',
            'Ó' | 'ó' => b'O',
            'Ś' | 'ś' => b'S',
            'Ź' | 'ź' | 'Ż' | 'ż' => b'Z',
            _ => b'_',
        };
    }
    name
}

fn checksum(short: &[u8]) -> u8 {
    let add = |sum: u8, byte: &u8| sum.rotate_right(1).wrapping_add(*byte);
    short.iter().fold(0, add)
}

fn short_entry(name: &[u8; 11], attributes: u8, cluster: u32, size: u32) -> Slot {
    let mut slot = [0; SLOT];
    put(&mut slot, 0, *name);
    slot[11] = attributes;
    put(&mut slot, 20, ((cluster >> 16) as u16).to_le_bytes());
    put(&mut slot, 26, (cluster as u16).to_le_bytes());
    put(&mut slot, 28, size.to_le_bytes());
    // 1 January 2026: there is no clock yet, and zero is not a valid date.
    for at in [16, 18, 24] {
        put(&mut slot, at, (46u16 << 9 | 1 << 5 | 1).to_le_bytes());
    }
    slot
}

/// Reads from byte `from` of the sectors at `lba`.
fn read_bytes(disk: &mut dyn Disk, lba: u64, from: usize, out: &mut [u8]) -> Result<()> {
    let mut done = 0;
    while done < out.len() {
        let (lba, skip) = (
            lba + ((from + done) / SECTOR) as u64,
            (from + done) % SECTOR,
        );
        let rest = &mut out[done..];
        if skip == 0 && rest.len() >= SECTOR {
            let whole = rest.len() - rest.len() % SECTOR;
            disk.read(lba, &mut rest[..whole])?;
            done += whole;
        } else {
            let mut sector = [0; SECTOR];
            disk.read(lba, &mut sector)?;
            let count = rest.len().min(SECTOR - skip);
            rest[..count].copy_from_slice(&sector[skip..skip + count]);
            done += count;
        }
    }
    Ok(())
}
