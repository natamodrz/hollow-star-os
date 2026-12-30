#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Files of all disks in one tree: `/boot`, `/system`, `/user`, other partitions, `/dev` and
//! `/proc`. Independent of hardware and covered by host tests.

pub mod accounts;
pub mod audio;
pub mod batch;
pub mod deltafs;
pub mod disk;
pub mod drivers;
pub mod ext2;
pub mod fat32;
pub mod install;
pub mod iso9660;
pub mod linux;
pub mod package;
pub mod proc;
pub mod releases;
pub mod sha256;
mod soon;
pub mod table;
pub mod watch;

use core::fmt::{self, Write};

use delta_abi::VfsPartitionStat;

use audio::AudioCd;

use accounts::{Account, Caller, Change, Names, Refusal, Session, Slow};

use batch::{Batch, Step};
use deltafs::{DeltaFs, Grouped, ROLE_DATA, ROLE_SYSTEM, ROLE_USER, Waiting};
use disk::{Disk, Error, Partition, Result, SECTOR, Unflushed, u16_at, u32_at};
use ext2::Ext2;
use fat32::Fat32;
use iso9660::Iso9660;

const USER: &str = "user/";
/// Room for [`Vfs::whole_path`].
pub const WHOLE_PATH: usize = USER.len() + accounts::PLACE_BYTES;

pub const MAX_DISKS: usize = 4;
/// Disks that can be plugged in later. Their numbers follow those of the others.
pub const MAX_REMOVABLE: usize = 3;
const ALL_DISKS: usize = MAX_DISKS + MAX_REMOVABLE;
pub const MAX_MOUNTS: usize = 12;
/// Maximum partitions read from a single disk (4 on MBR, up to 16 on GPT dual-boot disks).
pub const MAX_PARTITIONS: usize = 16;

pub const PARTITION_FAT32: u8 = 0x0C;
pub const PARTITION_DELTAFS: u8 = 0xDF;
pub const PARTITION_LINUX: u8 = 0x83;
/// Not a partition: a CD or DVD, or the image of one, from its first sector.
pub const PARTITION_ISO9660: u8 = 0x96;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub size: u64,
    pub is_dir: bool,
}

impl Entry {
    pub const DIR: Self = Self {
        size: 0,
        is_dir: true,
    };
}

pub type Visit<'a> = &'a mut dyn FnMut(&str, Entry);

/// Paths are relative to the root of the file system.
pub trait FileSystem {
    fn name(&self) -> &'static str;
    /// What its maker called it, if that is known.
    fn label(&self) -> &str {
        ""
    }
    fn writable(&self) -> bool;
    fn free_bytes(&mut self, disk: &mut dyn Disk) -> Result<u64>;
    fn stat(&mut self, disk: &mut dyn Disk, path: &str) -> Result<Entry>;
    /// Calls `visit` for each entry of a directory.
    fn list(&mut self, disk: &mut dyn Disk, path: &str, visit: Visit) -> Result<()>;
    /// Reads from byte `offset` of a file and returns the number of bytes.
    fn read(
        &mut self,
        disk: &mut dyn Disk,
        path: &str,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize>;

    /// Creates or replaces a file.
    fn write(&mut self, _: &mut dyn Disk, _path: &str, _data: &[u8]) -> Result<()> {
        Err(Error::ReadOnly)
    }

    /// Creates or replaces a file of `size` bytes whose contents come later from [`write_at`].
    ///
    /// [`write_at`]: FileSystem::write_at
    fn create(&mut self, _: &mut dyn Disk, _path: &str, _size: u64) -> Result<()> {
        Err(Error::ReadOnly)
    }

    /// Writes inside a file, whose size stays. `offset` is a multiple of 64 KiB.
    fn write_at(
        &mut self,
        _: &mut dyn Disk,
        _path: &str,
        _offset: u64,
        _data: &[u8],
    ) -> Result<()> {
        Err(Error::ReadOnly)
    }

    /// Writes `data` into a file from any byte `offset` on, which is at most its size. The file
    /// grows if `data` ends behind it, and may then have more room than it needs until
    /// [`shorten`]. Does not wait until the data survives a power failure.
    ///
    /// [`shorten`]: FileSystem::shorten
    fn modify(&mut self, _: &mut dyn Disk, _path: &str, _offset: u64, _data: &[u8]) -> Result<()> {
        Err(Error::ReadOnly)
    }

    /// Cuts a file off behind `size` bytes. A shorter one stays as it is.
    fn shorten(&mut self, _: &mut dyn Disk, _path: &str, _size: u64) -> Result<()> {
        Err(Error::ReadOnly)
    }

    /// Creates a directory unless it exists.
    fn make_dir(&mut self, _: &mut dyn Disk, _path: &str) -> Result<()> {
        Err(Error::ReadOnly)
    }

    /// Removes a file or an empty directory.
    fn remove(&mut self, _: &mut dyn Disk, _path: &str) -> Result<()> {
        Err(Error::ReadOnly)
    }

    /// Does all steps of `batch`. After an error, some of them may be done.
    fn batch(&mut self, disk: &mut dyn Disk, batch: &Batch) -> Result<()> {
        batch.each(|step| match step {
            Step::Write(path, data) => self.write(disk, path, data),
            Step::MakeDir(path) => self.make_dir(disk, path),
            Step::Remove(path) => match self.remove(disk, path) {
                Err(Error::NotFound | Error::NotEmpty) => Ok(()),
                other => other,
            },
        })
    }

    /// Moves a file or directory to a path that is free.
    fn rename(&mut self, _: &mut dyn Disk, _from: &str, _to: &str) -> Result<()> {
        Err(Error::ReadOnly)
    }

    /// Gives the file system a new name, which may be empty.
    fn set_label(&mut self, _: &mut dyn Disk, _label: &str) -> Result<()> {
        Err(Error::ReadOnly)
    }

    /// Whether a power failure would take away changes that were made already.
    fn is_waiting(&self) -> bool {
        false
    }

    /// Writes changes that wait in memory, and returns when the disk really has them.
    fn sync(&mut self, _: &mut dyn Disk) -> Result<()> {
        Ok(())
    }
}

/// Splits a path into the parent directory and the last name.
fn split_path(path: &str) -> Result<(&str, &str)> {
    let path = path.trim_end_matches('/');
    let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
    match name {
        "" => Err(Error::IsDir),
        "." | ".." => Err(Error::BadName),
        _ => Ok((parent, name)),
    }
}

enum AnyFs {
    Delta(DeltaFs),
    Grouped(Grouped),
    Fat(Fat32),
    Ext(Ext2),
    Iso(Iso9660),
    Audio(AudioCd),
}

impl AnyFs {
    fn mount(kind: u8, disk: &mut dyn Disk) -> Result<Self> {
        match kind {
            0x0B | PARTITION_FAT32 => Fat32::mount(disk).map(Self::Fat),
            PARTITION_DELTAFS => DeltaFs::mount(disk).map(Self::Delta),
            PARTITION_LINUX => Ext2::mount(disk).map(Self::Ext),
            PARTITION_ISO9660 => match AudioCd::mount(disk) {
                Ok(cd) => Ok(Self::Audio(cd)),
                Err(_) => Iso9660::mount(disk).map(Self::Iso),
            },
            _ => Err(Error::Damaged),
        }
    }

    /// Where the first file system of its kind appears. As on Deck, DeltaFS without a role is
    /// `/system` first and `/user` second. Data partitions have no usual name.
    fn usual_name(&self, has_system: bool) -> &'static str {
        match self {
            Self::Grouped(_) => "user",
            Self::Delta(fs) => match fs.role() {
                ROLE_DATA => "",
                ROLE_USER => "user",
                ROLE_SYSTEM => "system",
                _ if has_system => "user",
                _ => "system",
            },
            Self::Fat(_) => "boot",
            Self::Ext(_) => "ext2",
            Self::Iso(_) | Self::Audio(_) => "cd",
        }
    }

    fn get(&mut self) -> &mut dyn FileSystem {
        match self {
            Self::Delta(fs) => fs,
            Self::Grouped(fs) => fs,
            Self::Fat(fs) => fs,
            Self::Ext(fs) => fs,
            Self::Iso(fs) => fs,
            Self::Audio(fs) => fs,
        }
    }
}

struct Mount {
    name: &'static str,
    disk: usize,
    start: u64,
    sectors: u64,
    fs: AnyFs,
}

/// More than `/user/accounts` can have.
const ACCOUNTS_MAX: usize = 4096;
/// User number of the first login; those below are free for the system.
pub const FIRST_USER: u32 = 1000;

pub struct Vfs<D> {
    disks: [Option<D>; ALL_DISKS],
    mounts: [Option<Mount>; MAX_MOUNTS],
    /// Accounts that are logged in, with the user numbers of their programs, which are new for
    /// every login. All but `current` wait behind the login screen.
    logins: [Option<(Session, u32)>; accounts::MAX],
    /// User number of the account that uses the computer now, or 0.
    current: u32,
    last_user: u32,
    /// The account of the present request, whose folder `/user` shows, and its user number.
    session: Option<Session>,
    user: u32,
    names: Names,
    /// Knows what is in `/proc` about programs and the computer.
    kernel: Option<&'static dyn proc::Kernel>,
    reader: proc::Reader,
}

impl<D: Disk> Vfs<D> {
    /// Mounts all partitions with a known file system.
    pub fn mount(disks: [Option<D>; MAX_DISKS]) -> Self {
        const OTHER_NAMES: [&str; 8] = [
            "disk1", "disk2", "disk3", "disk4", "disk5", "disk6", "disk7", "disk8",
        ];
        let mut all_disks = [const { None }; ALL_DISKS];
        for (place, disk) in all_disks.iter_mut().zip(disks) {
            *place = disk;
        }
        let mut vfs = Self {
            disks: all_disks,
            mounts: [const { None }; MAX_MOUNTS],
            logins: [None; accounts::MAX],
            current: 0,
            last_user: FIRST_USER - 1,
            session: None,
            user: 0,
            names: Names::default(),
            kernel: None,
            reader: proc::Reader::default(),
        };
        let mut other_names = OTHER_NAMES.iter();
        let mut count = 0;
        for (index, disk) in vfs.disks.iter_mut().enumerate() {
            let Some(disk) = disk else { continue };
            // A disc has partitions inside it for booting. Other disks are a disc image only
            // without partitions: a disk that once held one may still have its descriptors.
            let disc = disk.is_disc();
            let list = if disc {
                [None; MAX_PARTITIONS]
            } else {
                partitions(disk)
            };
            let whole = [Some((PARTITION_ISO9660, 0, disk.sectors()))];
            let mut found = false;
            for (kind, start, sectors) in list.into_iter().chain(whole).flatten() {
                if start == 0 && found {
                    break;
                }
                let mut partition = Partition {
                    disk,
                    start,
                    sectors,
                };
                let Ok(fs) = AnyFs::mount(kind, &mut partition) else {
                    continue;
                };
                let taken = |name| vfs.mounts.iter().flatten().any(|m| m.name == name);
                let usual = fs.usual_name(taken("system"));
                let name = if usual.is_empty() || taken(usual) {
                    other_names.next().copied()
                } else {
                    Some(usual)
                };
                let (Some(name), Some(free)) = (name, vfs.mounts.get_mut(count)) else {
                    break;
                };
                *free = Some(Mount {
                    name,
                    disk: index,
                    start,
                    sectors,
                    fs,
                });
                count += 1;
                found = true;
            }
        }
        vfs
    }

    /// Whether a removable disk is in this place.
    pub fn removable(&self, place: usize) -> Option<&D> {
        self.disks[MAX_DISKS + place].as_ref()
    }

    /// Mounts a disk that was plugged in. Its partitions are `usb1` and so on, or `sd1` on
    /// memory cards, so that they never take the place of those that the system needs.
    pub fn attach(&mut self, place: usize, mut disk: D) {
        let names = match disk.is_card() {
            true => ["sd1", "sd2", "sd3", "sd4"],
            false => ["usb1", "usb2", "usb3", "usb4"],
        };
        let index = MAX_DISKS + place;
        let table = partitions(&mut disk);
        // Some disks have no partitions.
        let whole = [
            PARTITION_ISO9660,
            PARTITION_FAT32,
            PARTITION_DELTAFS,
            PARTITION_LINUX,
        ];
        let whole = whole.map(|kind| Some((kind, 0, disk.sectors())));
        for (kind, start, sectors) in table.into_iter().chain(whole).flatten() {
            let mounted = |m: &Mount| m.disk == index;
            if start == 0 && self.mounts.iter().flatten().any(mounted) {
                break;
            }
            let mut partition = Partition {
                disk: &mut disk,
                start,
                sectors,
            };
            let Ok(fs) = AnyFs::mount(kind, &mut partition) else {
                continue;
            };
            let taken = |name: &&str| self.mounts.iter().flatten().any(|m| m.name == *name);
            let name = names.into_iter().find(|name| !taken(name));
            let free = self.mounts.iter_mut().find(|m| m.is_none());
            if let (Some(name), Some(free)) = (name, free) {
                *free = Some(Mount {
                    name,
                    disk: index,
                    start,
                    sectors,
                    fs,
                });
            }
        }
        self.disks[index] = Some(disk);
    }

    /// Forgets a removable disk. Everything is on it already, unless it was unplugged meanwhile.
    pub fn detach(&mut self, place: usize) -> Option<D> {
        let index = MAX_DISKS + place;
        for mount in &mut self.mounts {
            mount.take_if(|m| m.disk == index);
        }
        let mut disk = self.disks[index].take();
        if let Some(disk) = &mut disk {
            let _ = disk.flush();
        }
        disk
    }

    /// Fixed disk `index`, for example to look at the disc of a CD drive.
    pub fn disk(&self, index: usize) -> Option<&D> {
        self.disks.get(index)?.as_ref()
    }

    /// Fixed disk `index`, for example to look at the disc of a CD drive.
    pub fn disk_mut(&mut self, index: usize) -> Option<&mut D> {
        self.disks.get_mut(index)?.as_mut()
    }

    /// The disk with the partition `name`, such as `user`.
    pub fn disk_of(&mut self, name: &str) -> Option<&mut D> {
        let mount = self.mounts.iter().flatten().find(|m| m.name == name)?;
        self.disks[mount.disk].as_mut()
    }

    /// Lets changes of the partition `name` wait in `memory`, if it has DeltaFS, until [`sync`]
    /// writes them together.
    ///
    /// [`sync`]: Self::sync
    pub fn group_changes(&mut self, name: &str, memory: &'static mut Waiting) {
        let mount = self.mounts.iter_mut().flatten().find(|m| m.name == name);
        if let Some(mount) = mount
            && let AnyFs::Delta(fs) = mount.fs
        {
            mount.fs = AnyFs::Grouped(Grouped::new(fs, memory));
        }
    }

    /// Whether changes wait for [`Self::sync`].
    pub fn is_waiting(&mut self) -> bool {
        let mut mounts = self.mounts.iter_mut().flatten();
        mounts.any(|mount| mount.fs.get().is_waiting())
    }

    /// Writes the changes that wait. Afterwards they survive a power failure.
    pub fn sync(&mut self) -> Result<()> {
        let mut result = Ok(());
        self.each_mount(|_, _, fs, partition| {
            if fs.is_waiting() {
                result = result.and(fs.sync(partition));
            }
        });
        result
    }

    /// Mounts the disc of CD drive `index` again after it changed, as `/cd` if that is free.
    pub fn change_disc(&mut self, index: usize) {
        const NAMES: [&str; 2] = ["cd", "cd2"];
        for mount in &mut self.mounts {
            mount.take_if(|m| m.disk == index);
        }
        let Some(disk) = self.disks.get_mut(index).and_then(Option::as_mut) else {
            return;
        };
        let sectors = disk.sectors();
        let Ok(fs) = AnyFs::mount(PARTITION_ISO9660, &mut Partition::whole(disk)) else {
            return;
        };
        let taken = |name: &&str| self.mounts.iter().flatten().any(|m| m.name == *name);
        let name = NAMES.into_iter().find(|name| !taken(name));
        let free = self.mounts.iter_mut().find(|m| m.is_none());
        if let (Some(name), Some(free)) = (name, free) {
            *free = Some(Mount {
                name,
                disk: index,
                start: 0,
                sectors,
                fs,
            });
        }
    }

    /// Number of the CD drive whose disc is at `path`, or matching `/dev/cd` (`/dev/cd/<n>`).
    pub fn drive_of(&self, path: &str) -> Option<usize> {
        if let Some(rest) = path.strip_prefix("/dev/cd") {
            let nth = match rest.strip_prefix('/') {
                None if rest.is_empty() => 0,
                Some(n) => n.parse().ok()?,
                None => return None,
            };
            let drive = (0..MAX_DISKS)
                .filter(|&i| self.disks[i].as_ref().is_some_and(Disk::is_disc))
                .nth(nth)?;
            // Do not open the drive if the system itself runs from another partition on it.
            let busy = self
                .mounts
                .iter()
                .flatten()
                .any(|m| m.disk == drive && !matches!(m.name, "cd" | "cd2"));
            return (!busy).then_some(drive);
        }
        let name = path.trim_matches('/');
        let mount = self.mounts.iter().flatten().find(|m| m.name == name)?;
        let disk = self.disks[mount.disk].as_ref()?;
        // The system may run from the disc.
        let mut others = self.mounts.iter().flatten();
        let only = !others.any(|m| m.disk == mount.disk && m.name != name);
        (disk.is_disc() && only).then_some(mount.disk)
    }

    /// Place of the removable disk that has a partition.
    pub fn place_of(&self, path: &str) -> Result<usize> {
        let name = path.trim_matches('/');
        let mut mounts = self.mounts.iter().flatten();
        let mount = mounts.find(|m| m.name == name).ok_or(Error::NotFound)?;
        mount.disk.checked_sub(MAX_DISKS).ok_or(Error::ReadOnly)
    }

    /// Makes an empty file system of `kind` ([`PARTITION_FAT32`] or [`PARTITION_DELTAFS`]) on the
    /// partition at `path`, which keeps its name. Not those that the system needs.
    pub fn format(&mut self, path: &str, kind: u8, label: &str) -> Result<()> {
        let name = path.trim_matches('/');
        if matches!(name, "system" | "user" | "boot") {
            return Err(Error::ReadOnly);
        }
        let mount = self.mounts.iter_mut().flatten().find(|m| m.name == name);
        let mount = mount.ok_or(Error::NotFound)?;
        let disk = self.disks[mount.disk].as_mut().ok_or(Error::Io)?;
        // Its entry in the table says what it is, unless it is the whole disk.
        let mut table = [0; SECTOR];
        let entry = if mount.start == 0 {
            None
        } else {
            disk.read(0, &mut table)?;
            let place = (0..4).find(|i| {
                let entry = &table[446 + i * 16..][..16];
                u64::from(u32_at(entry, 8)) == mount.start
            });
            // On a GPT disk only FAT32 partitions are found again.
            Some(place.ok_or(Error::ReadOnly)?)
        };
        let mut partition = Partition {
            disk,
            start: mount.start,
            sectors: mount.sectors,
        };
        match kind {
            PARTITION_FAT32 => Fat32::format(&mut partition, label)?,
            PARTITION_DELTAFS => DeltaFs::format(&mut partition, ROLE_DATA, label)?,
            _ => return Err(Error::BadName),
        }
        if let Some(i) = entry {
            table[446 + i * 16 + 4] = kind;
            partition.disk.write(0, &table)?;
        }
        partition.disk.flush()?;
        mount.fs = AnyFs::mount(kind, &mut partition)?;
        Ok(())
    }

    /// Erases the whole removable disk with partition `path`: a new `table` with one partition of
    /// `kind` over all of it. See [`table::erase`].
    pub fn format_disk(
        &mut self,
        path: &str,
        table: table::Table,
        kind: u8,
        label: &str,
        seed: u64,
    ) -> Result<()> {
        self.format_place(self.place_of(path)?, table, kind, label, seed)
    }

    /// The same for the removable disk in `place`, which needs no partition that can be read.
    pub fn format_place(
        &mut self,
        place: usize,
        table: table::Table,
        kind: u8,
        label: &str,
        seed: u64,
    ) -> Result<()> {
        let index = MAX_DISKS + place;
        let needed = |m: &Mount| m.disk == index && matches!(m.name, "system" | "user" | "boot");
        if self.mounts.iter().flatten().any(needed) {
            return Err(Error::ReadOnly);
        }
        let mut disk = self.detach(place).ok_or(Error::NotFound)?;
        let erased = table::erase(&mut disk, table, kind, label, seed);
        // Mounted again in any case: what is on it now.
        self.attach(place, disk);
        erased.map(drop)
    }

    /// Gives the partition at `path` a new name.
    pub fn set_label(&mut self, path: &str, label: &str) -> Result<()> {
        if label.contains(char::is_control) {
            return Err(Error::BadName);
        }
        self.on(path, |fs, disk, _| {
            fs.set_label(disk, label)?;
            disk.flush()
        })
    }

    /// Runs `action` with the file system responsible for `path` and the path inside it.
    fn on<T>(
        &mut self,
        path: &str,
        action: impl FnOnce(&mut dyn FileSystem, &mut dyn Disk, &str) -> Result<T>,
    ) -> Result<T> {
        let path = path.trim_start_matches('/');
        let (first, rest) = path.split_once('/').unwrap_or((path, ""));
        if matches!(first, "" | "dev" | "proc") {
            return Err(Error::ReadOnly);
        }
        let mut buffer = [0; accounts::PLACE_BYTES];
        let rest = match first {
            "user" => accounts::place(self.session.as_ref(), &self.names, rest, &mut buffer),
            _ => rest,
        };
        let mut mounts = self.mounts.iter_mut().flatten();
        let mount = mounts.find(|m| m.name == first).ok_or(Error::NotFound)?;
        let disk = self.disks[mount.disk].as_mut().ok_or(Error::Io)?;
        let mut partition = Partition {
            disk,
            start: mount.start,
            sectors: mount.sectors,
        };
        action(mount.fs.get(), &mut partition, rest)
    }

    /// Where `/proc` learns about programs and the computer.
    pub fn set_kernel(&mut self, kernel: &'static dyn proc::Kernel) {
        self.kernel = Some(kernel);
    }

    /// Who makes the next requests, for `/proc/self`.
    pub fn set_reader(&mut self, reader: proc::Reader) {
        self.reader = reader;
    }

    /// User number of the program that `path` is about, or 0.
    pub fn owner(&self, path: &str) -> u32 {
        let inside = path.trim_matches('/').strip_prefix("proc/");
        let program = self
            .kernel
            .zip(inside)
            .and_then(|(kernel, path)| proc::program(kernel, path, self.reader));
        program.map_or(0, |(_, status)| status.user)
    }

    /// Whether `path` without slashes around it is a folder inside `/proc`.
    fn is_proc_folder(&self, path: &str) -> bool {
        let inside = self.kernel.zip(path.strip_prefix("proc/"));
        inside.is_some_and(|(kernel, path)| proc::is_folder(kernel, path, self.reader))
    }

    /// Reads the accounts again, after `/user/accounts` may have changed.
    pub fn read_accounts(&mut self) {
        let mut text = [0; ACCOUNTS_MAX];
        let len = self.read(accounts::FILE, 0, &mut text).unwrap_or(0);
        let text = core::str::from_utf8(&text[..len.min(text.len())]).unwrap_or("");
        self.names = Names::read(text);
    }

    /// Whether `password` belongs to the account `name`: `Denied` if not. An old hash of it is
    /// replaced with a new one. Returns whether the account is an administrator.
    pub fn check_password(&mut self, name: &str, password: &str, slow: Slow) -> Result<bool> {
        let mut text = [0; ACCOUNTS_MAX];
        let len = self.read(accounts::FILE, 0, &mut text)?;
        let text = core::str::from_utf8(&text[..len.min(text.len())]).unwrap_or("");
        self.names = Names::read(text);
        let account = accounts::find(text, name).ok_or(Error::NotFound)?;
        if !account.check(password, slow).ok_or(Error::Later)? {
            return Err(Error::Denied);
        }
        self.renew(text, &account, password, slow)?;
        Ok(account.admin)
    }

    /// Replaces an old hash of the right `password` in the file `text`.
    fn renew(&mut self, text: &str, account: &Account, password: &str, slow: Slow) -> Result<()> {
        if account.is_old() {
            let line = account.renewed(password, slow).ok_or(Error::Later)?;
            let mut new = [0; ACCOUNTS_MAX];
            let len = accounts::change(text, account.name, Some(&line), &mut new);
            // The old one still works if this disk cannot be written.
            let _ = self.write(accounts::FILE, &new[..len]);
        }
        Ok(())
    }

    /// Chooses the account whose folder `/user` is for the next requests: the one of the
    /// program with the user number `user`, or for the system the one that uses the computer.
    pub fn select(&mut self, user: u32) {
        let user = if user == 0 { self.current } else { user };
        let login = self.logins.iter().flatten().find(|login| login.1 == user);
        self.session = login.map(|login| login.0);
        self.user = login.map_or(0, |login| login.1);
    }

    fn set_current(&mut self, user: u32) {
        self.current = user;
        self.select(0);
    }

    /// Logs out the account that uses the computer. Its programs lose their rights.
    pub fn log_out(&mut self) {
        let current = self.current;
        for login in &mut self.logins {
            login.take_if(|login| login.1 == current);
        }
        self.set_current(0);
    }

    pub fn log_out_all(&mut self) {
        self.logins = [None; accounts::MAX];
        self.set_current(0);
    }

    /// Nobody uses the computer until the next login, but the programs of the account go on.
    pub fn lock(&mut self) {
        self.set_current(0);
    }

    /// Logs in to the account `name`, whose folder then is `/user`, or goes back to it if it is
    /// still logged in. An empty name logs out.
    pub fn log_in(&mut self, name: &str, password: &str, slow: Slow) -> Result<()> {
        if name.is_empty() {
            self.log_out();
            return Ok(());
        }
        let admin = self.check_password(name, password, slow)?;
        let folder = self.stat_raw(name);
        if !folder.is_ok_and(|entry| entry.is_dir) {
            return Err(Error::NotFound);
        }
        let session = Session::new(name, admin).ok_or(Error::NotFound)?;
        let mut logins = self.logins.iter_mut().flatten();
        let user = match logins.find(|login| login.0.name() == name) {
            Some(login) => {
                login.0 = session;
                login.1
            }
            None => {
                let free = self.logins.iter_mut().find(|login| login.is_none());
                let free = free.ok_or(Error::NoSpace)?;
                self.last_user = self.last_user.wrapping_add(1).max(FIRST_USER);
                *free = Some((session, self.last_user));
                self.last_user
            }
        };
        self.set_current(user);
        Ok(())
    }

    /// Whether `name` and `password` open the kernel console (see [`accounts::opens_console`]), as
    /// an error code if not.
    pub fn check_console(
        &mut self,
        system: bool,
        name: &str,
        password: &str,
        slow: Slow,
    ) -> core::result::Result<(), isize> {
        let mut text = [0; ACCOUNTS_MAX];
        let len = match self.read(accounts::FILE, 0, &mut text) {
            Err(Error::NotFound) => 0,
            other => other.map_err(Error::errno)?,
        };
        let text = str::from_utf8(&text[..len.min(text.len())]).map_err(|_| -13_isize)?;
        accounts::opens_console(text, system, name, password, slow)
            .map_err(accounts::ConsoleRefusal::errno)?;
        match accounts::find(text, name) {
            Some(account) => self.renew(text, &account, password, slow),
            None => Ok(()),
        }
        .map_err(Error::errno)
    }

    pub fn session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    /// User number that the programs of the account logged in get from the desktop.
    pub fn session_user(&self) -> u32 {
        if self.session.is_some() { self.user } else { 0 }
    }

    /// Who a program with the user number `user` (from the kernel) is.
    pub fn caller(&self, user: u32) -> Caller {
        let mut logins = self.logins.iter().flatten();
        match logins.find(|login| login.1 == user) {
            _ if user == 0 => Caller::System,
            Some(login) => Caller::Account(login.0),
            None => Caller::Nobody,
        }
    }

    /// The account of [`Self::select`].
    pub fn user(&self) -> u32 {
        self.user
    }

    pub fn names(&self) -> &Names {
        &self.names
    }

    /// The folder of an account in `/user`.
    fn stat_raw(&mut self, name: &str) -> Result<Entry> {
        let mounts = self.mounts.iter_mut().flatten();
        let mount = mounts.into_iter().find(|m| m.name == "user");
        let mount = mount.ok_or(Error::NotFound)?;
        let disk = self.disks[mount.disk].as_mut().ok_or(Error::Io)?;
        let mut partition = Partition {
            disk,
            start: mount.start,
            sectors: mount.sectors,
        };
        mount.fs.get().stat(&mut partition, name)
    }

    pub fn stat(&mut self, path: &str) -> Result<Entry> {
        match virtual_path(path) {
            Some("" | "dev" | "proc") => Ok(Entry::DIR),
            Some(folder) if self.is_proc_folder(folder) => Ok(Entry::DIR),
            Some(file) => Ok(Entry {
                size: self.virtual_file(file, 0, &mut Text::new(&mut []))? as u64,
                is_dir: false,
            }),
            None => self.on(path, |fs, disk, path| fs.stat(disk, path)),
        }
    }

    /// Writes one line for each entry and returns the length of the text.
    pub fn list(&mut self, path: &str, out: &mut [u8]) -> Result<usize> {
        let mut text = Text::new(out);
        match virtual_path(path) {
            Some("") => {
                for mount in self.mounts.iter().flatten() {
                    text.line(mount.name, Entry::DIR);
                }
                text.line("dev", Entry::DIR);
                text.line("proc", Entry::DIR);
            }
            Some("dev") => {
                for number in (0..ALL_DISKS).filter(|i| self.disks[*i].is_some()) {
                    let _ = writeln!(text, "[DEV]  disk{number}");
                }
            }
            Some("proc") => {
                let _ = write!(text, "[PROC] version\n[PROC] mounts\n[PROC] disks\n");
                let _ = write!(
                    text,
                    "[PROC] session\n[PROC] logins\n[PROC] users\n[PROC] accounts\n"
                );
                if let Some(kernel) = self.kernel {
                    proc::list(kernel, "", self.reader, &mut text)?;
                }
            }
            Some(folder) if self.is_proc_folder(folder) => {
                if let Some((kernel, path)) = self.kernel.zip(folder.strip_prefix("proc/")) {
                    proc::list(kernel, path, self.reader, &mut text)?;
                }
            }
            Some(file) => {
                self.virtual_file(file, 0, &mut Text::new(&mut []))?;
                return Err(Error::NotDir);
            }
            None => {
                let session = self.session.filter(|_| path.trim_matches('/') == "user");
                let Some(session) = session else {
                    self.on(path, |fs, disk, path| {
                        fs.list(disk, path, &mut |name, entry| text.line(name, entry))
                    })?;
                    return Ok(text.len);
                };
                // `/user` has one folder for each account, and what all of them share. Plain
                // accounts see only their own.
                let names = self.names;
                let visible = |name: &&str| session.admin || *name == session.name();
                let accounts = names.iter().filter(visible);
                for name in accounts.chain(accounts::shared()) {
                    let mut path = [0; 6 + accounts::NAME_MAX];
                    path[..6].copy_from_slice(b"/user/");
                    path[6..6 + name.len()].copy_from_slice(name.as_bytes());
                    let path = core::str::from_utf8(&path[..6 + name.len()]).unwrap_or("");
                    if let Ok(entry) = self.stat(path) {
                        text.line(name, entry);
                    }
                }
            }
        }
        Ok(text.len)
    }

    /// Reads from byte `offset` of a file and returns the number of bytes.
    pub fn read(&mut self, path: &str, offset: u64, out: &mut [u8]) -> Result<usize> {
        match virtual_path(path) {
            Some("" | "dev" | "proc") => Err(Error::IsDir),
            Some(folder) if self.is_proc_folder(folder) => Err(Error::IsDir),
            Some(file) => {
                let mut text = Text::new(out);
                self.virtual_file(file, offset as usize, &mut text)?;
                Ok(text.len)
            }
            None => self.on(path, |fs, disk, path| fs.read(disk, path, offset, out)),
        }
    }

    pub fn write(&mut self, path: &str, data: &[u8]) -> Result<()> {
        self.on(path, |fs, disk, path| fs.write(disk, path, data))
    }

    pub fn create(&mut self, path: &str, size: u64) -> Result<()> {
        self.on(path, |fs, disk, path| fs.create(disk, path, size))
    }

    pub fn write_at(&mut self, path: &str, offset: u64, data: &[u8]) -> Result<()> {
        self.on(path, |fs, disk, path| fs.write_at(disk, path, offset, data))
    }

    /// As [`Self::write_at`], but does not wait until the data survives a power failure.
    pub fn write_at_soon(&mut self, path: &str, offset: u64, data: &[u8]) -> Result<()> {
        self.on(path, |fs, disk, path| {
            fs.write_at(&mut Unflushed(disk), path, offset, data)
        })
    }

    pub fn modify(&mut self, path: &str, offset: u64, data: &[u8]) -> Result<()> {
        self.on(path, |fs, disk, path| fs.modify(disk, path, offset, data))
    }

    pub fn shorten(&mut self, path: &str, size: u64) -> Result<()> {
        self.on(path, |fs, disk, path| fs.shorten(disk, path, size))
    }

    pub fn make_dir(&mut self, path: &str) -> Result<()> {
        self.on(path, |fs, disk, path| fs.make_dir(disk, path))
    }

    pub fn remove(&mut self, path: &str) -> Result<()> {
        self.on(path, |fs, disk, path| fs.remove(disk, path))
    }

    /// Does the steps in `data` (`MSG_VFS_BATCH`), all on the partition of `path`.
    pub fn batch(
        &mut self,
        path: &str,
        data: &[u8],
        allowed: &dyn Fn(&str, bool) -> bool,
    ) -> Result<()> {
        let batch = self.steps(path, data, allowed);
        self.on(path, |fs, disk, _| fs.batch(disk, &batch))
    }

    /// The steps of a [`Self::batch`].
    pub fn steps<'a>(
        &self,
        path: &'a str,
        data: &'a [u8],
        allowed: &'a dyn Fn(&str, bool) -> bool,
    ) -> Batch<'a> {
        let mount = path.trim_start_matches('/').split('/').next();
        Batch {
            data,
            mount: mount.unwrap_or(""),
            session: self.session,
            names: self.names,
            allowed,
        }
    }

    /// The one name of `path` for all accounts, without `/` at its ends.
    pub fn whole_path<'a>(&self, path: &'a str, buffer: &'a mut [u8; WHOLE_PATH]) -> &'a str {
        let path = path.trim_matches('/');
        let rest = match path.strip_prefix("user") {
            Some("") => "",
            Some(rest) if rest.starts_with('/') => &rest[1..],
            _ => return path,
        };
        let mut place = [0; accounts::PLACE_BYTES];
        let place = accounts::place(self.session.as_ref(), &self.names, rest, &mut place);
        let len = USER.len() + place.len();
        buffer[..USER.len()].copy_from_slice(USER.as_bytes());
        buffer[USER.len()..len].copy_from_slice(place.as_bytes());
        core::str::from_utf8(&buffer[..len])
            .unwrap_or(path)
            .trim_end_matches('/')
    }

    /// Moves a file or directory to a free path on the same partition.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<()> {
        let split = |path| str::split_once(str::trim_start_matches(path, '/'), '/');
        let (Some((source, _)), Some((target, to))) = (split(from), split(to)) else {
            return Err(Error::BadName);
        };
        if source != target {
            return Err(Error::ReadOnly);
        }
        // In `/user` the target is in the folder of the account too.
        let mut buffer = [0; accounts::PLACE_BYTES];
        let to = match target {
            "user" => accounts::place(self.session.as_ref(), &self.names, to, &mut buffer),
            _ => to,
        };
        let mut copy = [0; accounts::PLACE_BYTES];
        let len = to.len().min(copy.len());
        copy[..len].copy_from_slice(&to.as_bytes()[..len]);
        let to = str::from_utf8(&copy[..len]).map_err(|_| Error::BadName)?;
        self.on(from, |fs, disk, path| fs.rename(disk, path, to))
    }

    /// Makes `change` to the account `name` for the one logged in, with its folder: a new account
    /// gets `config` with the settings of the one who made it and an empty `desktop`; the folder
    /// of a removed one goes to `/user/trash` of the one who removed it.
    pub fn change_account(
        &mut self,
        name: &str,
        change: Change,
        seed: u64,
        slow: Slow,
    ) -> Result<()> {
        let mut text = [0; ACCOUNTS_MAX];
        let len = match self.read(accounts::FILE, 0, &mut text) {
            Err(Error::NotFound) => 0,
            other => other?,
        };
        let old = str::from_utf8(&text[..len.min(text.len())]).map_err(|_| Error::Damaged)?;
        let mut new = [0; ACCOUNTS_MAX];
        let me = self.session.as_ref();
        let len =
            accounts::apply(old, me, name, change, seed, &mut new, slow).map_err(Error::Refused)?;
        let mut logins = self.logins.iter_mut().flatten();
        let login = logins.find(|login| login.0.name() == name);
        match (change, login) {
            // Its programs are still running.
            (Change::Remove, Some(_)) => return Err(Error::Refused(Refusal::LoggedIn)),
            (Change::Kind { admin }, Some(login)) => login.0.admin = admin,
            _ => {}
        }
        let mut folder = Path::default();
        let _ = write!(folder, "/user/{name}");
        if change == Change::Remove {
            let mut trash = Path::default();
            let _ = write!(trash, "/user/trash");
            if self.stat(trash.as_str()).is_err() {
                self.make_dir(trash.as_str())?;
            }
            // A folder of the same name may already be in the Trash.
            for number in 0..100 {
                let mut place = trash;
                match number {
                    0 => write!(place, "/{name}"),
                    _ => write!(place, "/{name}-{number}"),
                }
                .map_err(|_| Error::BadName)?;
                if self.stat(place.as_str()).is_err() {
                    if self.stat(folder.as_str()).is_ok() {
                        self.rename(folder.as_str(), place.as_str())?;
                    }
                    break;
                }
            }
        }
        self.write(accounts::FILE, &new[..len])?;
        self.read_accounts();
        if let Change::Add { .. } = change {
            for part in ["", "/config", "/desktop"] {
                let mut path = folder;
                let _ = write!(path, "{part}");
                if self.stat(path.as_str()).is_err() {
                    self.make_dir(path.as_str())?;
                }
            }
            self.copy_settings(name)?;
        }
        Ok(())
    }

    /// Copies the files of `/user/config` of the one logged in into the new account `name`.
    fn copy_settings(&mut self, name: &str) -> Result<()> {
        let mut list = [0; 2048];
        let len = self.list("/user/config", &mut list).unwrap_or(0);
        let list = str::from_utf8(&list[..len]).unwrap_or("");
        for entry in list.lines() {
            let Some(file) = entry.strip_prefix("[FILE] ") else {
                continue;
            };
            let file = file.rsplit_once(" (").map_or(file, |(file, _)| file);
            let (mut from, mut to) = (Path::default(), Path::default());
            let _ = write!(from, "/user/config/{file}");
            let _ = write!(to, "/user/{name}/config/{file}");
            if self.stat(to.as_str()).is_ok() {
                continue;
            }
            let size = self.stat(from.as_str())?.size;
            self.create(to.as_str(), size)?;
            let mut chunk = [0; 2048];
            let mut offset = 0;
            while offset < size {
                let len = self.read(from.as_str(), offset, &mut chunk)?;
                if len == 0 {
                    break;
                }
                self.write_at(to.as_str(), offset, &chunk[..len])?;
                offset += len as u64;
            }
        }
        Ok(())
    }

    fn each_mount(
        &mut self,
        mut visit: impl FnMut(&'static str, usize, &mut dyn FileSystem, &mut Partition),
    ) {
        for mount in self.mounts.iter_mut().flatten() {
            let Some(disk) = &mut self.disks[mount.disk] else {
                continue;
            };
            let mut partition = Partition {
                disk,
                start: mount.start,
                sectors: mount.sectors,
            };
            visit(mount.name, mount.disk, mount.fs.get(), &mut partition);
        }
    }

    /// Calls `visit` for each mounted partition.
    pub fn statistics(&mut self, mut visit: impl FnMut(VfsPartitionStat)) {
        self.each_mount(|name, _, fs, partition| {
            let mut stat = VfsPartitionStat {
                total_bytes: partition.sectors * SECTOR as u64,
                free_bytes: fs.free_bytes(partition).unwrap_or(0),
                mount_len: name.len() as u8 + 1,
                fs_len: fs.name().len() as u8,
                writable: fs.writable().into(),
                expandable: 0,
                mount: [0; 16],
                fs_type: [0; 12],
            };
            stat.mount[0] = b'/';
            stat.mount[1..=name.len()].copy_from_slice(name.as_bytes());
            stat.fs_type[..fs.name().len()].copy_from_slice(fs.name().as_bytes());
            visit(stat);
        });
    }

    /// Writes a file of `/proc` without its first `skip` bytes. Returns its whole length.
    fn virtual_file(&mut self, name: &str, skip: usize, text: &mut Text) -> Result<usize> {
        text.skip = skip;
        match name {
            "proc/version" => {
                let version = env!("CARGO_PKG_VERSION");
                let _ = writeln!(text, "Hollow Star OS v{version} (Delta Kernel)");
            }
            // The account that is logged in: its name and kind, or nothing.
            "proc/session" => {
                if let Some(session) = self.session {
                    let kind = if session.admin { "admin" } else { "user" };
                    let _ = writeln!(text, "{} {kind} {}", session.name(), self.user);
                }
            }
            // All accounts that are logged in, one name in each line.
            "proc/logins" => {
                for (session, _) in self.logins.iter().flatten() {
                    let _ = writeln!(text, "{}", session.name());
                }
            }
            // Their user numbers.
            "proc/users" => {
                for (_, user) in self.logins.iter().flatten() {
                    let _ = writeln!(text, "{user}");
                }
            }
            // All accounts without what is needed to guess passwords (see `accounts::LIST`).
            "proc/accounts" => {
                let mut file = [0; ACCOUNTS_MAX];
                let len = match self.read(accounts::FILE, 0, &mut file) {
                    Err(Error::NotFound) => 0,
                    other => other?,
                };
                let lines = file[..len.min(file.len())].split(|b| *b == b'\n');
                for line in lines.filter(|line| !line.trim_ascii().is_empty()) {
                    let account = str::from_utf8(line).ok().and_then(Account::parse);
                    let _ = match account {
                        Some(account) => writeln!(text, "{}", account.public().as_str()),
                        // Nobody may think that there are no accounts.
                        None => writeln!(text, "?"),
                    };
                }
            }
            "proc/mounts" => {
                for mount in self.mounts.iter_mut().flatten() {
                    let (name, disk) = (mount.name, mount.disk);
                    let fs = mount.fs.get();
                    let access = if fs.writable() { "rw" } else { "ro" };
                    let _ = writeln!(text, "/dev/disk{disk} /{name} {} {access}", fs.name());
                }
            }
            // The folder to open for each disk, its size and free space, and its name.
            "proc/disks" => {
                for number in 0..ALL_DISKS {
                    let (mut total, mut free, mut folder, mut largest) = (0, 0, "", 0);
                    let mut label = Path::default();
                    self.each_mount(|name, disk, fs, partition| {
                        if disk == number {
                            total += partition.sectors * SECTOR as u64;
                            free += fs.free_bytes(partition).unwrap_or(0);
                            // Other disks may start with a small partition for booting.
                            let usual = matches!(name, "user" | "system");
                            if usual || partition.sectors > largest {
                                folder = name;
                                // The disk of the system keeps the name of its maker.
                                label = Path::default();
                                if !usual {
                                    let _ = write!(label, "{}", fs.label());
                                }
                                largest = if usual { u64::MAX } else { partition.sectors };
                            }
                        }
                    });
                    if let Some(disk) = self.disks[number].as_ref().filter(|_| total > 0) {
                        let name = match label.as_str() {
                            "" => disk.name(),
                            label => label,
                        };
                        let _ = writeln!(text, "/{folder} {total} {free} {name}");
                    }
                }
            }
            _ => {
                let inside = self.kernel.zip(name.strip_prefix("proc/"));
                let (kernel, path) = inside.ok_or(Error::NotFound)?;
                proc::file(kernel, path, self.reader, text)?;
            }
        }
        Ok(text.total)
    }
}

/// The path without leading and trailing slashes if it does not belong to a disk.
fn virtual_path(path: &str) -> Option<&str> {
    let path = path.trim_matches('/');
    let first = path.split('/').next().unwrap_or("");
    matches!(first, "" | "dev" | "proc").then_some(path)
}

/// Type, start and size of the primary partitions (MBR) or up to [`MAX_PARTITIONS`] recognized
/// partitions of a GPT disk (including EFI System Partitions for dual-boot).
pub fn partitions(disk: &mut dyn Disk) -> [Option<(u8, u64, u64)>; MAX_PARTITIONS] {
    const PROTECTS_GPT: u8 = 0xEE;
    let mut sector = [0; SECTOR];
    if disk.read(0, &mut sector).is_err() || u16_at(&sector, 510) != 0xAA55 {
        return [None; MAX_PARTITIONS];
    }
    if (0..4).any(|i| sector[450 + i * 16] == PROTECTS_GPT) {
        return gpt_partitions(disk);
    }
    let mut found = [None; MAX_PARTITIONS];
    for (i, slot) in found.iter_mut().take(4).enumerate() {
        let entry = &sector[446 + i * 16..][..16];
        let (start, sectors) = (u32_at(entry, 8).into(), u32_at(entry, 12).into());
        let valid = start > 0 && sectors > 0 && start + sectors <= disk.sectors();
        *slot = valid.then_some((entry[4], start, sectors));
    }
    found
}

fn gpt_partitions(disk: &mut dyn Disk) -> [Option<(u8, u64, u64)>; MAX_PARTITIONS] {
    // Beginning of GPT partition type GUIDs (little-endian).
    // EFI System Partition: C12A7328-F81F-11D2-BA4B-00A0C93EC93B (FAT32 /boot in dual-boot).
    const EFI: [u8; 8] = [0x28, 0x73, 0x2A, 0xC1, 0x1F, 0xF8, 0xD2, 0x11];
    // Microsoft Basic Data: EBD0A0A2-B9E5-4433-87C0-68B6B72699C7 (FAT32, NTFS, exFAT).
    const DATA: [u8; 8] = [0xA2, 0xA0, 0xD0, 0xEB, 0xE5, 0xB9, 0x33, 0x44];
    // Linux filesystem data: 0FC63DAF-8483-4772-8E79-3D69D8477DE4.
    const LINUX: [u8; 8] = [0xAF, 0x3D, 0xC6, 0x0F, 0x83, 0x84, 0x72, 0x47];
    const ENTRY: usize = 128;
    let mut found = [None; MAX_PARTITIONS];
    let mut sector = [0; SECTOR];
    if disk.read(1, &mut sector).is_err() || !sector.starts_with(b"EFI PART") {
        return found;
    }
    let number =
        |data: &[u8], at| u64::from(u32_at(data, at)) | u64::from(u32_at(data, at + 4)) << 32;
    let (table, size) = (number(&sector, 72), u32_at(&sector, 84));
    if size as usize != ENTRY {
        return found;
    }
    let count = u32_at(&sector, 80).min(128) as usize;
    let mut places = found.iter_mut();
    for i in 0..count.div_ceil(SECTOR / ENTRY) as u64 {
        if table
            .checked_add(i)
            .is_none_or(|at| disk.read(at, &mut sector).is_err())
        {
            break;
        }
        for entry in sector.as_chunks::<ENTRY>().0 {
            let kind = match entry {
                _ if entry.starts_with(&EFI) || entry.starts_with(&DATA) => PARTITION_FAT32,
                _ if entry.starts_with(&table::GPT_DELTAFS) => PARTITION_DELTAFS,
                _ if entry.starts_with(&LINUX) => PARTITION_LINUX,
                _ => continue,
            };
            let (start, last) = (number(entry, 32), number(entry, 40));
            if start > 0
                && (start..disk.sectors()).contains(&last)
                && let Some(place) = places.next()
            {
                *place = Some((kind, start, last - start + 1));
            }
        }
    }
    found
}

/// Text that is cut off at the end of the buffer.
struct Text<'a> {
    out: &'a mut [u8],
    len: usize,
    /// Bytes to leave out at the beginning.
    skip: usize,
    total: usize,
}

impl<'a> Text<'a> {
    fn new(out: &'a mut [u8]) -> Self {
        Self {
            out,
            len: 0,
            skip: 0,
            total: 0,
        }
    }

    /// The format that programs for Hollow Star OS+ read.
    fn line(&mut self, name: &str, entry: Entry) {
        let _ = if entry.is_dir {
            writeln!(self, "[DIR]  {name}/")
        } else {
            writeln!(self, "[FILE] {name} ({} B)", entry.size)
        };
    }
}

impl Text<'_> {
    fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if self.total >= self.skip && self.len < self.out.len() {
                self.out[self.len] = byte;
                self.len += 1;
            }
            self.total += 1;
        }
    }
}

impl Write for Text<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.bytes(text.as_bytes());
        Ok(())
    }
}

/// A path of at most 128 bytes, written with `write!`. Too long paths fail.
#[derive(Clone, Copy)]
struct Path {
    bytes: [u8; 128],
    len: usize,
}

impl Default for Path {
    fn default() -> Self {
        Self {
            bytes: [0; 128],
            len: 0,
        }
    }
}

impl Path {
    fn as_str(&self) -> &str {
        str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl Write for Path {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        let place = self.bytes.get_mut(self.len..end).ok_or(fmt::Error)?;
        place.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
