//! Creates a disk image on the development computer:
//! `mkdisk [--add | --get | --live | --usb <GRUB folder> | --install <GRUB folder>] <image>
//! [<file>=</system/path>]...`
//!
//! `--add` puts files on a disk that exists, and `--get` copies them from there.
//! `--install` installs the system in the free space of a disk that exists, like the installer.
//! `--live` makes a small disk that fits into memory, for a system started from a USB stick.
//! `--usb` makes the USB stick, which starts on PCs with BIOS or UEFI.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};

use vfs_core::deltafs::{DeltaFs, ROLE_SYSTEM, ROLE_USER};
use vfs_core::disk::{Disk, Error, Partition, Result, SECTOR, put};
use vfs_core::fat32::Fat32;
use vfs_core::install::{self, Choice, Grub, Table};
use vfs_core::{PARTITION_DELTAFS, PARTITION_FAT32, Vfs};

const MIB: u32 = 2048;
/// Type, first sector and number of sectors.
type Layout = (u8, u32, u32);
/// The user part of a disk for QEMU, or as many MiB as `DELTA_USER_MIB` says.
const USER_MIB: u32 = 127;
/// The parts of a live disk have at least this many MiB, more when their files need it. The system
/// part also holds what the installer puts on a disk (GRUB and the kernel).
const LIVE_SYSTEM_MIB: u32 = 24;
const LIVE_USER_MIB: u32 = 20;
/// The FAT32 part of a USB stick: at least this many MiB, more when its files need it (music).
const USB_MIB: u32 = 64;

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
    let get = arguments.next_if_eq("--get").is_some();
    let live = arguments.next_if_eq("--live").is_some();
    let usb = arguments.next_if_eq("--usb").is_some();
    let installs = arguments.next_if_eq("--install").is_some();
    let grub = (usb || installs).then(|| arguments.next().expect("GRUB folder"));
    let path = arguments
        .next()
        .expect("usage: mkdisk [--add | --live | --usb <GRUB folder>] <image> [<file>=<path>]...");
    let arguments: Vec<String> = arguments.collect();
    // MiB for the files below a folder, with an eighth more for the tables of the file system.
    let needed = |folder: &str| {
        let files = arguments.iter().filter_map(|a| a.split_once('='));
        let files = files.filter(|(_, target)| target.starts_with(folder));
        let sizes = files.filter_map(|(source, _)| fs::metadata(source).ok());
        // Whole blocks of 4 KiB.
        let bytes: u64 = sizes.map(|file| file.len().next_multiple_of(4096)).sum();
        (bytes + bytes / 8).div_ceil(MIB as u64 * SECTOR as u64) as u32
    };
    // Some is left for tests.
    let usb_mib = USB_MIB.max(needed("/") + 16);
    let usb_partitions = [(PARTITION_FAT32, MIB, usb_mib * MIB)];
    // The live disk is in memory, so little is left there.
    let system = LIVE_SYSTEM_MIB.max(needed("/system/") + 4) * MIB;
    let user = LIVE_USER_MIB.max(needed("/user/") + 8) * MIB;
    let live_partitions = [
        (PARTITION_DELTAFS, MIB, system),
        (PARTITION_DELTAFS, MIB + system, user),
    ];
    let wanted = std::env::var("DELTA_USER_MIB").ok();
    let user = wanted.map_or(USER_MIB, |n| n.parse().expect("MiB"));
    let disk_partitions = [
        (PARTITION_FAT32, MIB, 64 * MIB),
        (PARTITION_DELTAFS, 65 * MIB, 64 * MIB),
        (PARTITION_DELTAFS, 129 * MIB, user * MIB),
    ];
    let partitions: &[Layout] = match (live, usb) {
        (true, _) => &live_partitions,
        (_, true) => &usb_partitions,
        _ => &disk_partitions,
    };
    let arguments = arguments.into_iter();
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(!add && !installs && !get)
        .open(&path);
    let file = file.expect("the image can be created");
    if add || installs || get {
        let sectors = file.metadata().expect("the image exists").len() / SECTOR as u64;
        let mut image = Image { file, sectors };
        if let Some(folder) = grub.filter(|_| installs) {
            return install_here(&mut image, &folder, arguments);
        }
        if get {
            return get_files(image, arguments);
        }
        return add_files(image, arguments);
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

fn get_files(image: Image, arguments: impl Iterator<Item = String>) {
    let mut files = Vfs::mount([Some(image), None, None, None]);
    for argument in arguments {
        let (target, source) = argument.split_once('=').expect("<file>=<path>");
        let size = files.stat(source).expect("the file is on the disk").size;
        let mut data = vec![0; size as usize];
        let mut done = 0;
        while done < data.len() {
            match files.read(source, done as u64, &mut data[done..]) {
                Ok(count) if count > 0 => done += count,
                result => panic!("{source}: {result:?} at {done}"),
            }
        }
        fs::write(target, data).expect("the file is writable");
    }
}

/// Installs the system like the installer does, with the files of the arguments.
fn install_here(image: &mut Image, folder: &str, arguments: impl Iterator<Item = String>) {
    let read = |name: &str| fs::read(format!("{folder}/{name}")).expect(name);
    let found = install::survey(image).expect("the image is readable");
    let choice = match found.table {
        Table::Mbr => Choice::FreeSpace,
        Table::Empty | Table::Gpt => Choice::WholeDisk,
    };
    let plan = install::plan(&found, choice).expect("enough free space and MBR slots");
    let (boot_img, core_img) = (read("boot.img"), read("core.img"));
    let grub = Grub {
        boot_img: &boot_img,
        core_img: &core_img,
    };
    let old = install::install(image, &plan, &grub).expect("the system is installed");
    let mut files = install::Files::open(image, &plan).expect("new file systems");
    install::describe(&mut files, &plan, &old, None).expect("space");
    for argument in arguments {
        let (source, target) = argument.split_once('=').expect("<file>=<path>");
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
