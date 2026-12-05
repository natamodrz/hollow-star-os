//! Installs the system on a hard disk or SSD next to other systems (TBA-1.5).
//!
//! The system gets one region of the disk: 1 MiB for GRUB, then a FAT32 partition with GRUB and
//! the kernels, a DeltaFS partition for `/system` and one for `/user`. Partitions of other systems
//! stay where they are; only free primary slots of the MBR are used, and the boot code of the
//! MBR becomes GRUB's, which can start the other systems again.

use crate::deltafs::{DeltaFs, ROLE_SYSTEM, ROLE_USER};
use crate::disk::{Disk, Error, Partition, Result, SECTOR, put, u16_at, u32_at};
use crate::fat32::Fat32;
use crate::{FileSystem, PARTITION_DELTAFS, PARTITION_FAT32};

const MIB: u64 = 2048;
/// Partitions start on whole MiB, which also suits 4 KiB sectors.
const ALIGN: u64 = MIB;
const GRUB_AREA: u64 = MIB;
const BOOT_SIZE: u64 = 64 * MIB;
const SYSTEM_SIZE: u64 = 64 * MIB;
/// The MBR counts sectors in 32 bits, so a partition ends before 2 TiB.
const MBR_END: u64 = u32::MAX as u64;
const LEAST_USER: u64 = 32 * MIB;
/// What the system needs at least.
pub const LEAST_SECTORS: u64 = GRUB_AREA + BOOT_SIZE + SYSTEM_SIZE + LEAST_USER;
const PROTECTS_GPT: u8 = 0xEE;
const EXTENDED: [u8; 3] = [0x05, 0x0F, 0x85];

/// What is on a disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Table {
    /// No partition table.
    Empty,
    Mbr,
    /// Only the whole disk can be used (TBA-1.5).
    Gpt,
}

/// A primary partition of another system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Used {
    pub slot: usize,
    pub kind: u8,
    pub start: u64,
    pub sectors: u64,
    /// The BIOS can start it (it ends with `55 AA`), so GRUB offers it.
    pub bootable: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Survey {
    pub table: Table,
    pub sectors: u64,
    pub used: [Option<Used>; 4],
    /// Largest free space between and after the partitions: start and size.
    pub free: Option<(u64, u64)>,
}

/// Where to install.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Erase everything.
    WholeDisk,
    /// The largest free space. Other partitions stay.
    FreeSpace,
    /// In place of Hollow Star OS that is already on the disk, together with the free space
    /// next to it. Its files are erased; other systems stay.
    Reinstall,
}

/// Start and size of the parts of the system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Plan {
    pub grub: u64,
    pub boot: (u64, u64),
    pub system: (u64, u64),
    pub user: (u64, u64),
    /// MBR slots for boot, system and user.
    pub slots: [usize; 3],
    /// Partitions that stay. All others are erased.
    pub keep: [Option<Used>; 4],
}

/// GRUB for BIOSes, from `tools/make_grub.sh`.
pub struct Grub<'a> {
    pub boot_img: &'a [u8],
    pub core_img: &'a [u8],
}

/// Reads the partition table.
pub fn survey(disk: &mut dyn Disk) -> Result<Survey> {
    let sectors = disk.sectors();
    let mut first = [0; SECTOR];
    disk.read(0, &mut first)?;
    let mut survey = Survey {
        table: Table::Empty,
        sectors,
        used: [None; 4],
        free: None,
    };
    if u16_at(&first, 510) != 0xAA55 {
        survey.free = Some((ALIGN, sectors.saturating_sub(ALIGN)));
        return Ok(survey);
    }
    survey.table = Table::Mbr;
    for slot in 0..4 {
        let entry = &first[446 + slot * 16..][..16];
        let (kind, start, size) = (entry[4], u32_at(entry, 8).into(), u32_at(entry, 12).into());
        if kind == PROTECTS_GPT {
            survey.table = Table::Gpt;
            survey.used = [None; 4];
            return Ok(survey);
        }
        if kind == 0 || size == 0 {
            continue;
        }
        let mut boot_sector = [0; SECTOR];
        let bootable = disk.read(start, &mut boot_sector).is_ok()
            && u16_at(&boot_sector, 510) == 0xAA55
            && !EXTENDED.contains(&kind);
        survey.used[slot] = Some(Used {
            slot,
            kind,
            start,
            sectors: size,
            bootable,
        });
    }
    survey.free = largest_gap(&survey.used, sectors);
    Ok(survey)
}

fn largest_gap(used: &[Option<Used>; 4], sectors: u64) -> Option<(u64, u64)> {
    let mut parts: [(u64, u64); 4] = [(u64::MAX, 0); 4];
    for (part, used) in parts.iter_mut().zip(used) {
        if let Some(used) = used {
            *part = (used.start, used.start + used.sectors);
        }
    }
    parts.sort_unstable();
    let mut best: Option<(u64, u64)> = None;
    let mut from = ALIGN;
    for (start, end) in parts.iter().copied().chain([(sectors, sectors)]) {
        let start = start.min(sectors);
        let aligned = from.next_multiple_of(ALIGN);
        if start > aligned && best.is_none_or(|(_, size)| start - aligned > size) {
            best = Some((aligned, start - aligned));
        }
        from = from.max(end);
    }
    best
}

/// Slots of an earlier Hollow Star OS: its DeltaFS partitions and the FAT32 `/boot` that ends
/// where the first of them starts (the installer puts them one after another).
pub fn earlier(survey: &Survey) -> [bool; 4] {
    let mut ours = [false; 4];
    let parts = survey.used.iter().flatten();
    let Some(first) = parts
        .clone()
        .filter(|p| p.kind == PARTITION_DELTAFS)
        .map(|p| p.start)
        .min()
    else {
        return ours;
    };
    for part in parts {
        ours[part.slot] = part.kind == PARTITION_DELTAFS
            || (part.kind == PARTITION_FAT32 && part.start + part.sectors == first);
    }
    ours
}

/// Places the system. `NoSpace` if it does not fit or the MBR has too few free slots.
pub fn plan(survey: &Survey, choice: Choice) -> Result<Plan> {
    let (keep, (start, size)) = match choice {
        Choice::WholeDisk => ([None; 4], (ALIGN, survey.sectors.saturating_sub(ALIGN))),
        Choice::FreeSpace if survey.table == Table::Gpt => return Err(Error::NoSpace),
        Choice::FreeSpace => (survey.used, survey.free.ok_or(Error::NoSpace)?),
        Choice::Reinstall => {
            let ours = earlier(survey);
            if !ours.contains(&true) {
                return Err(Error::NoSpace);
            }
            let mut keep = survey.used;
            for (part, ours) in keep.iter_mut().zip(ours) {
                if ours {
                    *part = None;
                }
            }
            let free = largest_gap(&keep, survey.sectors).ok_or(Error::NoSpace)?;
            (keep, free)
        }
    };
    if size < LEAST_SECTORS {
        return Err(Error::NoSpace);
    }
    let mut free_slots = (0..4).filter(|&slot| keep[slot].is_none());
    let mut slot = || free_slots.next().ok_or(Error::NoSpace);
    let slots = [slot()?, slot()?, slot()?];
    let boot = start + GRUB_AREA;
    let system = boot + BOOT_SIZE;
    let user = system + SYSTEM_SIZE;
    // `/user` takes all the rest; the format sizes its bitmap to fit.
    let end = (start + size).min(MBR_END);
    let user_size = end.saturating_sub(user) / ALIGN * ALIGN;
    if user_size < LEAST_USER {
        return Err(Error::NoSpace);
    }
    Ok(Plan {
        grub: start,
        boot: (boot, BOOT_SIZE),
        system: (system, SYSTEM_SIZE),
        user: (user, user_size),
        slots,
        keep,
    })
}

/// Writes GRUB, the partition table and empty file systems. Afterwards the files go to
/// `/boot/hollow-star` (with an empty `installed`, so that GRUB loads no live disk) and `/system`. Returns the old first sector, to keep as a copy.
pub fn install(disk: &mut dyn Disk, plan: &Plan, grub: &Grub<'_>) -> Result<[u8; SECTOR]> {
    let mut old = [0; SECTOR];
    disk.read(0, &mut old)?;
    let core_sectors = grub.core_img.len().div_ceil(SECTOR) as u64;
    if grub.boot_img.len() != SECTOR || !(2..GRUB_AREA).contains(&core_sectors) {
        return Err(Error::Damaged);
    }
    // The first sector of core.img reads the others from the sectors after it.
    let mut core = [0; SECTOR];
    for (i, chunk) in grub.core_img.chunks(SECTOR).enumerate() {
        core[..chunk.len()].copy_from_slice(chunk);
        core[chunk.len()..].fill(0);
        if i == 0 {
            put(&mut core, 500, (plan.grub + 1).to_le_bytes());
        }
        disk.write(plan.grub + i as u64, &core)?;
    }

    let mut first = [0; SECTOR];
    first[..440].copy_from_slice(&grub.boot_img[..440]);
    // Where core.img starts.
    put(&mut first, 0x5C, plan.grub.to_le_bytes());
    // Some BIOSes give a wrong drive number. These instructions then correct it.
    put(&mut first, 0x66, [0x90, 0x90]);
    // The disk signature (Windows finds its disks by it) and the partitions that stay.
    first[440..446].copy_from_slice(&old[440..446]);
    for kept in plan.keep.iter().flatten() {
        let at = 446 + kept.slot * 16;
        first[at..at + 16].copy_from_slice(&old[at..at + 16]);
    }
    let parts = [
        (plan.boot, PARTITION_FAT32),
        (plan.system, PARTITION_DELTAFS),
        (plan.user, PARTITION_DELTAFS),
    ];
    for (&slot, ((start, sectors), kind)) in plan.slots.iter().zip(parts) {
        let entry = &mut first[446 + slot * 16..][..16];
        // Some BIOSes start only disks with an active partition.
        entry[0] = if kind == PARTITION_FAT32 { 0x80 } else { 0 };
        // No cylinder numbers: the disk is addressed by sector.
        put(entry, 1, [0xFE, 0xFF, 0xFF, kind, 0xFE, 0xFF, 0xFF]);
        put(entry, 8, (start as u32).to_le_bytes());
        put(entry, 12, (sectors as u32).to_le_bytes());
    }
    // The other systems are no longer active: GRUB starts them.
    for kept in plan.keep.iter().flatten() {
        first[446 + kept.slot * 16] = 0;
    }
    put(&mut first, 510, [0x55, 0xAA]);

    if plan.keep.iter().all(Option::is_none) {
        // Old GPT headers at both ends would describe partitions that are gone.
        let zero = [0; SECTOR];
        let last = disk.sectors();
        for lba in (1..34).chain(last.saturating_sub(33)..last) {
            if !(plan.grub..plan.grub + GRUB_AREA).contains(&lba) {
                disk.write(lba, &zero)?;
            }
        }
    }
    let mut format = |(start, sectors): (u64, u64), kind| {
        let mut partition = Partition {
            disk: &mut *disk,
            start,
            sectors,
        };
        match kind {
            0 => Fat32::format(&mut partition, "BOOT"),
            1 => DeltaFs::format(&mut partition, ROLE_SYSTEM, "SYSTEM"),
            _ => DeltaFs::format(&mut partition, ROLE_USER, "USER"),
        }
    };
    format(plan.boot, 0)?;
    format(plan.system, 1)?;
    format(plan.user, 2)?;
    // The table comes last, so that a failure leaves the disk as it was, apart from free space.
    disk.write(0, &first)?;
    disk.flush()?;
    Ok(old)
}

/// GRUB menu entries that start the other systems (BIOS only).
pub fn other_systems(plan: &Plan, out: &mut impl core::fmt::Write) -> core::fmt::Result {
    for kept in plan.keep.iter().flatten().filter(|used| used.bootable) {
        let number = kept.slot + 1;
        writeln!(
            out,
            "if [ \"$grub_platform\" = \"pc\" ]; then\n    \
             menuentry \"Other system (partition {number})\" {{ set root=(hd0,msdos{number}); chainloader +1 }}\nfi"
        )?;
    }
    Ok(())
}

/// The file systems of an installed system, by where they appear: `/boot`, `/system` and `/user`.
/// Other partitions of the disk are not touched, even if they could be mounted.
pub struct Files<'a> {
    disk: &'a mut dyn Disk,
    places: [(u64, u64); 3],
    boot: Fat32,
    system: DeltaFs,
    user: DeltaFs,
}

impl<'a> Files<'a> {
    pub fn open(disk: &'a mut dyn Disk, plan: &Plan) -> Result<Self> {
        let places = [plan.boot, plan.system, plan.user];
        fn part(disk: &mut dyn Disk, (start, sectors): (u64, u64)) -> Partition<'_> {
            Partition {
                disk,
                start,
                sectors,
            }
        }
        let boot = Fat32::mount(&mut part(disk, places[0]))?;
        let system = DeltaFs::mount(&mut part(disk, places[1]))?;
        let user = DeltaFs::mount(&mut part(disk, places[2]))?;
        Ok(Self {
            disk,
            places,
            boot,
            system,
            user,
        })
    }

    fn on<T>(
        &mut self,
        path: &str,
        job: impl FnOnce(&mut dyn FileSystem, &mut dyn Disk, &str) -> Result<T>,
    ) -> Result<T> {
        let path = path.trim_start_matches('/');
        let (top, rest) = path.split_once('/').unwrap_or((path, ""));
        let (place, fs): (_, &mut dyn FileSystem) = match top {
            "boot" => (self.places[0], &mut self.boot),
            "system" => (self.places[1], &mut self.system),
            "user" => (self.places[2], &mut self.user),
            _ => return Err(Error::NotFound),
        };
        let mut partition = Partition {
            disk: &mut *self.disk,
            start: place.0,
            sectors: place.1,
        };
        job(fs, &mut partition, rest)
    }

    /// Creates or replaces a file, and the directories above it.
    pub fn write(&mut self, path: &str, data: &[u8]) -> Result<()> {
        for (end, _) in path.match_indices('/').skip(2) {
            self.make_dir(&path[..end])?;
        }
        self.on(path, |fs, disk, path| fs.write(disk, path, data))
    }

    /// Creates a directory unless it exists.
    pub fn make_dir(&mut self, path: &str) -> Result<()> {
        self.on(path, |fs, disk, path| fs.make_dir(disk, path))
    }
}

/// Files that tell GRUB about the installed system: `installed` (no live disk), the kernel of
/// `arch` alone (`x86` or `x86_64`, as the programs on the disk), the other systems and a copy of
/// the old first sector.
pub fn describe(
    files: &mut Files<'_>,
    plan: &Plan,
    old: &[u8; SECTOR],
    arch: Option<&str>,
) -> Result<()> {
    let mut text = [0; 1024];
    let mut menu = Buffer {
        bytes: &mut text,
        len: 0,
    };
    other_systems(plan, &mut menu).map_err(|_| Error::NoSpace)?;
    let len = menu.len;
    files.write("/boot/hollow-star/installed", &[])?;
    files.write("/boot/hollow-star/old-mbr.bin", old)?;
    files.write("/boot/hollow-star/other.cfg", &text[..len])?;
    if let Some(arch) = arch {
        let mut text = [0; 64];
        let mut config = Buffer {
            bytes: &mut text,
            len: 0,
        };
        let _ = core::fmt::Write::write_fmt(
            &mut config,
            format_args!("set arch={arch}\nset one_arch=1\n"),
        );
        let len = config.len;
        files.write("/boot/hollow-star/arch.cfg", &text[..len])?;
    }
    Ok(())
}

struct Buffer<'a> {
    bytes: &'a mut [u8],
    len: usize,
}

impl core::fmt::Write for Buffer<'_> {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let place = self.bytes.get_mut(self.len..self.len + text.len());
        place
            .ok_or(core::fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len += text.len();
        Ok(())
    }
}
