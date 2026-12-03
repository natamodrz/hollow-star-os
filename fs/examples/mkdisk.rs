//! Creates a disk image on the development computer:
//! `mkdisk <image> [<file>=</system/path>]...`

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};

use vfs_core::deltafs::{DeltaFs, ROLE_SYSTEM, ROLE_USER};
use vfs_core::disk::{Disk, Error, Partition, Result, SECTOR, put};
use vfs_core::fat32::Fat32;
use vfs_core::{PARTITION_DELTAFS, PARTITION_FAT32, Vfs};

const MIB: u32 = 2048;
/// Type, first sector and number of sectors.
const PARTITIONS: [(u8, u32, u32); 3] = [
    (PARTITION_FAT32, MIB, 64 * MIB),
    (PARTITION_DELTAFS, 65 * MIB, 64 * MIB),
    (PARTITION_DELTAFS, 129 * MIB, 127 * MIB),
];
const SECTORS: u64 = 256 * MIB as u64;

struct Image(File);

impl Image {
    fn seek(&mut self, lba: u64) -> Result<&mut File> {
        let position = SeekFrom::Start(lba * SECTOR as u64);
        self.0.seek(position).map_err(|_| Error::Io)?;
        Ok(&mut self.0)
    }
}

impl Disk for Image {
    fn sectors(&self) -> u64 {
        SECTORS
    }

    fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
        self.seek(lba)?.read_exact(data).map_err(|_| Error::Io)
    }

    fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        self.seek(lba)?.write_all(data).map_err(|_| Error::Io)
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

fn main() {
    let mut arguments = std::env::args().skip(1);
    let path = arguments
        .next()
        .expect("usage: mkdisk <image> [<file>=<path>]...");
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path);
    let file = file.expect("the image can be created");
    file.set_len(SECTORS * SECTOR as u64).expect("enough space");
    let mut image = Image(file);

    let mut table = [0; SECTOR];
    put(&mut table, 510, [0x55, 0xAA]);
    for (i, (kind, start, sectors)) in PARTITIONS.into_iter().enumerate() {
        let entry = &mut table[446 + i * 16..][..16];
        // No cylinder numbers: the disk is addressed by sector.
        put(entry, 1, [0xFE, 0xFF, 0xFF, kind, 0xFE, 0xFF, 0xFF]);
        put(entry, 8, start.to_le_bytes());
        put(entry, 12, sectors.to_le_bytes());
        let mut partition = Partition {
            disk: &mut image,
            start: start.into(),
            sectors: sectors.into(),
        };
        match i {
            0 => Fat32::format(&mut partition, "BOOT"),
            1 => DeltaFs::format(&mut partition, ROLE_SYSTEM, "SYSTEM"),
            _ => DeltaFs::format(&mut partition, ROLE_USER, "USER"),
        }
        .expect("the partition can be formatted");
    }
    image.write(0, &table).expect("the image is writable");

    let mut files = Vfs::mount([Some(image), None, None, None]);
    for argument in arguments {
        let (source, target) = argument.split_once('=').expect("<file>=<path>");
        for (i, _) in target.match_indices('/').skip(2) {
            files
                .make_dir(&target[..i])
                .expect("the directory can be created");
        }
        let data = fs::read(source).expect("the file is readable");
        files.write(target, &data).expect("the file fits");
    }
}
