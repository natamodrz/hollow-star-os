//! New partition tables: the whole disk becomes one partition with a file system, behind a
//! table of MBR or of GPT. Used to format USB disks and memory cards.

use crate::deltafs::{self, DeltaFs, crc32};
use crate::disk::{Disk, Error, Partition, Result, SECTOR, put};
use crate::fat32::Fat32;
use crate::{PARTITION_DELTAFS, PARTITION_FAT32};

/// Kinds of partition tables.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Table {
    /// The old table of the PC: every computer reads it, but only up to 2 TiB.
    Mbr,
    /// GUID partition table: needed by many UEFI computers and for disks above 2 TiB.
    Gpt,
}

/// The partition starts after 1 MiB, as on other systems, which suits flash memory.
pub const FIRST: u64 = 2048;
/// Sectors of the table of GPT partitions: 128 entries of 128 bytes.
const GPT_ENTRIES: u64 = 32;
const ENTRY: usize = 128;
const PROTECTS_GPT: u8 = 0xEE;

/// Type identifier of Microsoft's basic data partitions, as it is stored on disk. Every system
/// reads FAT32 in such a partition.
pub const GPT_DATA: [u8; 16] = [
    0xA2, 0xA0, 0xD0, 0xEB, 0xE5, 0xB9, 0x33, 0x44, 0x87, 0xC0, 0x68, 0xB6, 0xB7, 0x26, 0x99, 0xC7,
];
/// Type identifier of DeltaFS partitions, chosen for Hollow Star OS.
pub const GPT_DELTAFS: [u8; 16] = [
    0x53, 0x48, 0x54, 0x44, 0x46, 0x53, 0x4F, 0x48, 0x9A, 0x21, 0x5C, 0x7E, 0x10, 0x3B, 0xD4, 0x6F,
];

/// Erases the disk: writes a new table with one partition of `kind` over all of it and formats
/// that. Returns the start and size of the partition. `seed` makes the identifiers of a GPT
/// differ from those of other disks.
pub fn erase(
    disk: &mut dyn Disk,
    table: Table,
    kind: u8,
    label: &str,
    seed: u64,
) -> Result<(u64, u64)> {
    let total = disk.sectors();
    let end = match table {
        Table::Mbr => total.min(u64::from(u32::MAX)),
        // The second copy of the table is at the end.
        Table::Gpt => total.saturating_sub(GPT_ENTRIES + 1),
    };
    // Whole MiB, as the start.
    let end = end / FIRST * FIRST;
    if end <= FIRST * 2 {
        return Err(Error::NoSpace);
    }
    let sectors = end - FIRST;
    // Old tables, also the copy of a GPT at the end, must not be found again.
    crate::disk::write_zeros(disk, 0, FIRST)?;
    let last = total.saturating_sub(GPT_ENTRIES + 1);
    crate::disk::write_zeros(disk, last, total - last)?;
    let mut partition = Partition {
        disk: &mut *disk,
        start: FIRST,
        sectors,
    };
    match kind {
        PARTITION_FAT32 => Fat32::format(&mut partition, label)?,
        PARTITION_DELTAFS => DeltaFs::format(&mut partition, deltafs::ROLE_DATA, label)?,
        _ => return Err(Error::BadName),
    }
    match table {
        Table::Mbr => write_mbr(disk, kind, FIRST, sectors)?,
        Table::Gpt => write_gpt(disk, kind, label, seed, sectors)?,
    }
    disk.flush()?;
    Ok((FIRST, sectors))
}

/// An entry of the MBR at `place` (0 to 3). Its CHS fields say "use the LBA ones", as on other
/// systems.
fn mbr_entry(sector: &mut [u8; SECTOR], place: usize, kind: u8, start: u64, sectors: u64) {
    let entry = &mut sector[446 + place * 16..][..16];
    entry[1..4].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
    entry[4] = kind;
    entry[5..8].copy_from_slice(&[0xFE, 0xFF, 0xFF]);
    put(entry, 8, (start.min(u32::MAX.into()) as u32).to_le_bytes());
    put(
        entry,
        12,
        (sectors.min(u32::MAX.into()) as u32).to_le_bytes(),
    );
}

fn write_mbr(disk: &mut dyn Disk, kind: u8, start: u64, sectors: u64) -> Result<()> {
    let mut sector = [0; SECTOR];
    mbr_entry(&mut sector, 0, kind, start, sectors);
    put(&mut sector, 510, [0x55, 0xAA]);
    disk.write(0, &sector)
}

/// A random identifier of version 4, from `seed` and `salt`.
fn guid(seed: u64, salt: u64) -> [u8; 16] {
    let mut state = seed ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut id = [0; 16];
    id[..8].copy_from_slice(&next().to_le_bytes());
    id[8..].copy_from_slice(&next().to_le_bytes());
    id[7] = id[7] & 0x0F | 0x40;
    id[8] = id[8] & 0x3F | 0x80;
    id
}

fn write_gpt(disk: &mut dyn Disk, kind: u8, label: &str, seed: u64, sectors: u64) -> Result<()> {
    let total = disk.sectors();
    let last = total - 1;
    // The first and last sectors that partitions may use.
    let (first_usable, last_usable) = (2 + GPT_ENTRIES, last - GPT_ENTRIES - 1);

    // The MBR only protects the disk from programs that know no GPT.
    let mut sector = [0; SECTOR];
    mbr_entry(&mut sector, 0, PROTECTS_GPT, 1, total - 1);
    sector[447..450].copy_from_slice(&[0x00, 0x02, 0x00]);
    put(&mut sector, 510, [0x55, 0xAA]);
    disk.write(0, &sector)?;

    let mut entries = [0; GPT_ENTRIES as usize * SECTOR];
    let entry = &mut entries[..ENTRY];
    entry[..16].copy_from_slice(match kind {
        PARTITION_DELTAFS => &GPT_DELTAFS,
        _ => &GPT_DATA,
    });
    entry[16..32].copy_from_slice(&guid(seed, 2));
    put(entry, 32, FIRST.to_le_bytes());
    put(entry, 40, (FIRST + sectors - 1).to_le_bytes());
    // The name, in UTF-16.
    for (i, unit) in label.encode_utf16().take(36).enumerate() {
        put(entry, 56 + 2 * i, unit.to_le_bytes());
    }
    let entries_crc = !crc32(!0, &entries);

    let disk_id = guid(seed, 1);
    let header = |me: u64, other: u64, table: u64| {
        let mut header = [0; SECTOR];
        put(&mut header, 0, *b"EFI PART");
        put(&mut header, 8, 0x0001_0000u32.to_le_bytes());
        put(&mut header, 12, 92u32.to_le_bytes());
        put(&mut header, 24, me.to_le_bytes());
        put(&mut header, 32, other.to_le_bytes());
        put(&mut header, 40, first_usable.to_le_bytes());
        put(&mut header, 48, last_usable.to_le_bytes());
        put(&mut header, 56, disk_id);
        put(&mut header, 72, table.to_le_bytes());
        put(&mut header, 80, 128u32.to_le_bytes());
        put(&mut header, 84, (ENTRY as u32).to_le_bytes());
        put(&mut header, 88, entries_crc.to_le_bytes());
        let crc = !crc32(!0, &header[..92]);
        put(&mut header, 16, crc.to_le_bytes());
        header
    };
    let copy = last - GPT_ENTRIES;
    disk.write(2, &entries)?;
    disk.write(copy, &entries)?;
    disk.write(last, &header(last, 1, copy))?;
    disk.write(1, &header(1, last, 2))
}
