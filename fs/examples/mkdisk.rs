//! Creates a disk image on the development computer:
//! `mkdisk [--add | --live | --usb <GRUB folder>] <image> [<file>=</system/path>]...`
//!
//! `--add` puts files on a disk that exists.
//! `--live` makes a small disk that fits into memory, for a system started from a USB stick.
//! `--usb` makes the USB stick, which starts on PCs with BIOS or UEFI.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};

use vfs_core::deltafs::{DeltaFs, ROLE_SYSTEM, ROLE_USER};
use vfs_core::disk::{Disk, Error, Partition, Result, SECTOR, put};
use vfs_core::fat32::Fat32;
use vfs_core::{PARTITION_DELTAFS, PARTITION_FAT32, Vfs};

const MIB: u32 = 2048;
/// Type, first sector and number of sectors.
type Layout = (u8, u32, u32);
const PARTITIONS: [Layout; 3] = [
    (PARTITION_FAT32, MIB, 64 * MIB),
    (PARTITION_DELTAFS, 65 * MIB, 64 * MIB),
    (PARTITION_DELTAFS, 129 * MIB, 127 * MIB),
];
const LIVE_PARTITIONS: [Layout; 2] = [
    (PARTITION_DELTAFS, MIB, 11 * MIB),
    (PARTITION_DELTAFS, 12 * MIB, 20 * MIB),
];
const USB_PARTITIONS: [Layout; 1] = [(PARTITION_FAT32, MIB, 64 * MIB)];

struct Image {
    file: File,
    sectors: u64,
}

impl Image {
    fn seek(&mut self, lba: u64) -> Result<&mut File> {
        let position = SeekFrom::Start(lba * SECTOR as u64);
        self.file.seek(position).map_err(|_| Error::Io)?;
        Ok(&mut self.file)
    }
}

impl Disk for Image {
    fn sectors(&self) -> u64 {
        self.sectors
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
    let mut arguments = std::env::args().skip(1).peekable();
    let add = arguments.next_if_eq("--add").is_some();
    let live = arguments.next_if_eq("--live").is_some();
    let usb = arguments.next_if_eq("--usb").is_some();
    let grub = usb.then(|| arguments.next().expect("GRUB folder"));
    let partitions: &[Layout] = match (live, usb) {
        (true, _) => &LIVE_PARTITIONS,
        (_, true) => &USB_PARTITIONS,
        _ => &PARTITIONS,
    };
    let path = arguments
        .next()
        .expect("usage: mkdisk [--add | --live | --usb <GRUB folder>] <image> [<file>=<path>]...");
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(!add)
        .open(&path);
    let file = file.expect("the image can be created");
    if add {
        let sectors = file.metadata().expect("the image exists").len() / SECTOR as u64;
        return add_files(Image { file, sectors }, arguments);
    }
    let sectors = partitions.last().map_or(0, |last| last.1 + last.2).into();
    file.set_len(sectors * SECTOR as u64).expect("enough space");
    let mut image = Image { file, sectors };

    let mut table = [0; SECTOR];
    if let Some(folder) = &grub {
        table = install_grub(&mut image, folder);
    }
    put(&mut table, 510, [0x55, 0xAA]);
    for (i, &(kind, start, sectors)) in partitions.iter().enumerate() {
        let entry = &mut table[446 + i * 16..][..16];
        // No cylinder numbers: the disk is addressed by sector.
        if usb {
            entry[0] = 0x80; // Some BIOSes start only disks with an active partition.
        }
        put(entry, 1, [0xFE, 0xFF, 0xFF, kind, 0xFE, 0xFF, 0xFF]);
        put(entry, 8, start.to_le_bytes());
        put(entry, 12, sectors.to_le_bytes());
        let mut partition = Partition {
            disk: &mut image,
            start: start.into(),
            sectors: sectors.into(),
        };
        match kind {
            PARTITION_FAT32 => Fat32::format(&mut partition, "BOOT"),
            _ if i + 2 == partitions.len() => {
                DeltaFs::format(&mut partition, ROLE_SYSTEM, "SYSTEM")
            }
            _ => DeltaFs::format(&mut partition, ROLE_USER, "USER"),
        }
        .expect("the partition can be formatted");
    }
    image.write(0, &table).expect("the image is writable");

    add_files(image, arguments);
}

fn add_files(image: Image, arguments: impl Iterator<Item = String>) {
    let mut files = Vfs::mount([Some(image), None, None, None]);
    for argument in arguments {
        let (source, target) = argument.split_once('=').expect("<file>=<path>");
        for (i, _) in target.match_indices('/').skip(2) {
            // It may exist already.
            let _ = files.make_dir(&target[..i]);
        }
        let data = fs::read(source).expect("the file is readable");
        files.write(target, &data).expect("the file fits");
    }
}

/// Writes GRUB for BIOSes between the partition table and the first partition. Returns the first
/// sector, which still needs the partition table.
fn install_grub(image: &mut Image, folder: &str) -> [u8; SECTOR] {
    let read = |name: &str| fs::read(format!("{folder}/{name}")).expect(name);
    let mut first = [0; SECTOR];
    first.copy_from_slice(&read("boot.img"));
    // Some BIOSes give a wrong drive number. These instructions then correct it.
    put(&mut first, 0x66, [0x90, 0x90]);
    // `boot.img` has code for floppy disks in the place of the partition table.
    first[0x1B8..0x1FE].fill(0);
    let mut core = read("core.img");
    core.resize(core.len().next_multiple_of(SECTOR), 0);
    assert!(core.len() < (MIB as usize - 1) * SECTOR);
    image.write(1, &core).expect("the image is writable");
    first
}
