//! Files of the DeltaFS partitions, found by number, as NFS and FUSE need them.

use std::collections::HashMap;
use std::fs::File;
use std::os::unix::fs::{FileExt, MetadataExt};
use std::path::Path;
use std::time::SystemTime;

use vfs_core::deltafs::{DeltaFs, MAX_NAME, ROLE_SYSTEM, ROLE_USER};
use vfs_core::disk::{self, Disk, Partition, SECTOR};
use vfs_core::{Entry, FileSystem, PARTITION_DELTAFS, partitions};

/// Error with its number in NFS, which is also the one of macOS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error(pub u32);

pub const ENOENT: Error = Error(2);
pub const EIO: Error = Error(5);
pub const EACCES: Error = Error(13);
pub const EEXIST: Error = Error(17);
pub const EXDEV: Error = Error(18);
pub const ENOTDIR: Error = Error(20);
pub const EISDIR: Error = Error(21);
pub const EINVAL: Error = Error(22);
pub const ENOSPC: Error = Error(28);
pub const ENAMETOOLONG: Error = Error(63);
pub const ENOTEMPTY: Error = Error(66);
pub const ESTALE: Error = Error(70);

impl From<disk::Error> for Error {
    fn from(error: disk::Error) -> Self {
        match error {
            disk::Error::Io | disk::Error::Damaged => EIO,
            disk::Error::NotFound => ENOENT,
            disk::Error::NotDir => ENOTDIR,
            disk::Error::IsDir => EISDIR,
            disk::Error::NotEmpty => ENOTEMPTY,
            disk::Error::NoSpace => ENOSPC,
            disk::Error::BadName => EINVAL,
            disk::Error::ReadOnly
            | disk::Error::Denied
            | disk::Error::Refused(_)
            | disk::Error::Later => EACCES,
            disk::Error::Exists => EEXIST,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

struct Image {
    file: File,
    sectors: u64,
}

impl Image {
    fn open(path: &Path) -> std::io::Result<Self> {
        let file = File::options().read(true).write(true).open(path)?;
        if file.try_lock().is_err() {
            return Err(std::io::Error::other("another program uses it"));
        }
        let mut bytes = file.metadata()?.len();
        if bytes == 0 {
            // A real disk does not tell its size this way. Find the last sector that can be read.
            let readable = |sector: u64| {
                let read = file.read_at(&mut [0; SECTOR], sector * SECTOR as u64);
                read.is_ok_and(|len| len == SECTOR)
            };
            let (mut low, mut high) = (0, 1 << 40);
            while low < high {
                let middle = (low + high) / 2;
                if readable(middle) {
                    low = middle + 1;
                } else {
                    high = middle;
                }
            }
            bytes = low * SECTOR as u64;
        }
        let sectors = bytes / SECTOR as u64;
        Ok(Self { file, sectors })
    }
}

impl Disk for Image {
    fn sectors(&self) -> u64 {
        self.sectors
    }

    fn read(&mut self, lba: u64, data: &mut [u8]) -> disk::Result<()> {
        let result = self.file.read_exact_at(data, lba * SECTOR as u64);
        result.map_err(|_| disk::Error::Io)
    }

    fn write(&mut self, lba: u64, data: &[u8]) -> disk::Result<()> {
        let result = self.file.write_all_at(data, lba * SECTOR as u64);
        result.map_err(|_| disk::Error::Io)
    }

    fn flush(&mut self) -> disk::Result<()> {
        keep_order(&self.file).map_err(|_| disk::Error::Io)
    }
}

/// Makes earlier writes reach the disk before later ones, which the journal needs. Waiting for all
/// of them takes a lot longer on macOS.
#[cfg(target_os = "macos")]
fn keep_order(file: &File) -> std::io::Result<()> {
    use std::ffi::{c_int, c_ulong};
    use std::os::fd::AsRawFd;

    unsafe extern "C" {
        fn fcntl(file: c_int, command: c_int, ...) -> c_int;
        fn fsync(file: c_int) -> c_int;
        fn ioctl(file: c_int, request: c_ulong, ...) -> c_int;
    }
    const F_BARRIERFSYNC: c_int = 85;
    const DKIOCSYNCHRONIZECACHE: c_ulong = 0x2000_6416;
    let number = file.as_raw_fd();
    // SAFETY: the file is open, and none of the calls has another argument.
    unsafe {
        if fcntl(number, F_BARRIERFSYNC) == 0 {
            return Ok(());
        }
        // Real disks only know this way.
        if fsync(number) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        ioctl(number, DKIOCSYNCHRONIZECACHE);
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
fn keep_order(file: &File) -> std::io::Result<()> {
    file.sync_data()
}

/// Creates an empty file system on a partition without data.
pub fn format(path: &Path) -> std::result::Result<(), String> {
    let name = path.display();
    let mut image = Image::open(path).map_err(|e| format!("{name}: {e}"))?;
    // Partition tables and all usual file systems start here.
    let mut start = [0; 128 * SECTOR];
    let read = image.read(0, &mut start);
    read.map_err(|_| format!("{name} is too small"))?;
    if start.iter().any(|byte| *byte != 0) {
        return Err(format!(
            "{name} has data. Fill its first 64 KiB with zeros if you do not need it"
        ));
    }
    DeltaFs::format(&mut image, 0, "DATA").map_err(|e| format!("{name}: {e:?}"))?;
    image.file.sync_all().map_err(|e| format!("{name}: {e}"))
}

struct Volume {
    name: String,
    start: u64,
    sectors: u64,
    fs: DeltaFs,
}

struct Node {
    parent: u64,
    name: String,
    is_dir: bool,
    changed: SystemTime,
    /// Contents that are not on the disk yet, or never will be.
    data: Option<Vec<u8>>,
    unsaved: bool,
    /// Exists only in memory.
    local: bool,
    removed: bool,
    open: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Attributes {
    pub is_dir: bool,
    pub size: u64,
    pub changed: SystemTime,
}

pub struct Tree {
    image: Image,
    volumes: Vec<Volume>,
    /// The number of a node is its place plus one.
    nodes: Vec<Node>,
    numbers: HashMap<(u64, String), u64>,
    pub user: u32,
    pub group: u32,
}

pub const ROOT: u64 = 1;

/// Files that macOS adds to every folder it shows. They do not belong on the disk.
fn is_clutter(name: &str) -> bool {
    cfg!(target_os = "macos") && (name.starts_with("._") || name == ".DS_Store")
}

impl Tree {
    /// Opens all DeltaFS partitions of a disk, or a partition alone. The files belong to the owner
    /// of `folder`.
    pub fn open(path: &Path, folder: &Path) -> std::result::Result<Self, String> {
        let mut image = Image::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let whole = Some((PARTITION_DELTAFS, 0, image.sectors));
        let mut volumes: Vec<Volume> = Vec::new();
        for (kind, start, sectors) in partitions(&mut image).into_iter().chain([whole]).flatten() {
            let mut partition = Partition {
                disk: &mut image,
                start,
                sectors,
            };
            if kind != PARTITION_DELTAFS {
                continue;
            }
            let Ok(fs) = DeltaFs::mount(&mut partition) else {
                continue;
            };
            let taken = |name: &str| volumes.iter().any(|v| v.name == name);
            let mut name = match fs.role() {
                ROLE_USER => "user",
                ROLE_SYSTEM => "system",
                _ if taken("system") => "user",
                _ => "system",
            }
            .to_string();
            if taken(&name) {
                name = format!("disk{}", volumes.len());
            }
            volumes.push(Volume {
                name,
                start,
                sectors,
                fs,
            });
        }
        if volumes.is_empty() {
            return Err(format!("{} has no DeltaFS partition", path.display()));
        }
        let owner = folder.metadata().map_err(|e| e.to_string())?;
        let mut tree = Self {
            image,
            volumes,
            nodes: Vec::new(),
            numbers: HashMap::new(),
            user: owner.uid(),
            group: owner.gid(),
        };
        tree.add(0, "", true);
        Ok(tree)
    }

    fn add(&mut self, parent: u64, name: &str, is_dir: bool) -> u64 {
        self.nodes.push(Node {
            parent,
            name: name.into(),
            is_dir,
            changed: SystemTime::now(),
            data: None,
            unsaved: false,
            local: false,
            removed: false,
            open: 0,
        });
        let id = self.nodes.len() as u64;
        self.numbers.insert((parent, name.into()), id);
        id
    }

    fn node(&mut self, id: u64) -> Result<&mut Node> {
        let index = id.checked_sub(1).ok_or(ESTALE)?;
        let node = self.nodes.get_mut(index as usize).ok_or(ESTALE)?;
        if node.removed && node.open == 0 {
            Err(ESTALE)
        } else {
            Ok(node)
        }
    }

    fn folder(&mut self, id: u64) -> Result<&mut Node> {
        let node = self.node(id)?;
        if node.is_dir { Ok(node) } else { Err(ENOTDIR) }
    }

    #[cfg(target_os = "macos")]
    pub fn parent(&mut self, id: u64) -> Result<u64> {
        Ok(self.node(id)?.parent.max(ROOT))
    }

    /// Volume and path of a node. The folder with all volumes has none.
    fn locate(&mut self, mut id: u64) -> Result<Option<(usize, String)>> {
        let mut names = Vec::new();
        while id != ROOT {
            let node = self.node(id)?;
            names.push(node.name.clone());
            id = node.parent;
        }
        if self.volumes.len() == 1 {
            names.push(self.volumes[0].name.clone());
        }
        let Some(first) = names.pop() else {
            return Ok(None);
        };
        names.reverse();
        let volume = self.volumes.iter().position(|v| v.name == first);
        Ok(volume.map(|volume| (volume, names.join("/"))))
    }

    /// Runs `action` with the file system of a node and the path inside it, followed by `name`.
    fn on<T>(
        &mut self,
        id: u64,
        name: &str,
        action: impl FnOnce(&mut DeltaFs, &mut dyn Disk, &str) -> disk::Result<T>,
    ) -> Result<T> {
        let (volume, mut path) = self.locate(id)?.ok_or(EACCES)?;
        if !name.is_empty() {
            path = format!("{path}/{name}");
        }
        let volume = &mut self.volumes[volume];
        let (start, sectors) = (volume.start, volume.sectors);
        let mut partition = Partition {
            disk: &mut self.image,
            start,
            sectors,
        };
        Ok(action(&mut volume.fs, &mut partition, &path)?)
    }

    pub fn lookup(&mut self, parent: u64, name: &str) -> Result<u64> {
        self.folder(parent)?;
        if let Some(id) = self.numbers.get(&(parent, name.into())) {
            return Ok(*id);
        }
        let entry = if self.locate(parent)?.is_some() {
            self.on(parent, name, |fs, disk, path| fs.stat(disk, path))?
        } else if self.volumes.iter().any(|v| v.name == name) {
            Entry::DIR
        } else {
            return Err(ENOENT);
        };
        Ok(self.add(parent, name, entry.is_dir))
    }

    pub fn attributes(&mut self, id: u64) -> Result<Attributes> {
        let node = self.node(id)?;
        let (is_dir, changed) = (node.is_dir, node.changed);
        let size = match &node.data {
            _ if is_dir => 4096,
            Some(data) => data.len() as u64,
            None => self.on(id, "", |fs, disk, path| fs.stat(disk, path))?.size,
        };
        Ok(Attributes {
            is_dir,
            size,
            changed,
        })
    }

    pub fn set_changed(&mut self, id: u64, time: SystemTime) -> Result<()> {
        self.node(id)?.changed = time;
        Ok(())
    }

    /// Numbers and names in a folder, in an order that stays the same.
    pub fn list(&mut self, id: u64) -> Result<Vec<(u64, String)>> {
        self.folder(id)?;
        let mut names = Vec::new();
        if self.locate(id)?.is_some() {
            self.on(id, "", |fs, disk, path| {
                fs.list(disk, path, &mut |name, entry| {
                    names.push((name.to_string(), entry.is_dir))
                })
            })?;
        } else {
            names.extend(self.volumes.iter().map(|v| (v.name.clone(), true)));
        }
        let mut entries: Vec<_> = (self.numbers.iter())
            .filter(|((parent, _), number)| {
                *parent == id && self.nodes[**number as usize - 1].local
            })
            .map(|((_, name), number)| (*number, name.clone()))
            .collect();
        for (name, is_dir) in names {
            let known = self.numbers.get(&(id, name.clone())).copied();
            let number = known.unwrap_or_else(|| self.add(id, &name, is_dir));
            entries.push((number, name));
        }
        entries.sort();
        Ok(entries)
    }

    pub fn read(&mut self, id: u64, offset: u64, len: usize) -> Result<Vec<u8>> {
        let node = self.node(id)?;
        if let Some(data) = &node.data {
            let start = data.len().min(offset as usize);
            return Ok(data[start..data.len().min(start + len)].to_vec());
        }
        let mut out = vec![0; len];
        let len = self.on(id, "", |fs, disk, path| {
            fs.read(disk, path, offset, &mut out)
        })?;
        out.truncate(len);
        Ok(out)
    }

    fn read_all(&mut self, id: u64) -> Result<Vec<u8>> {
        let size = self.attributes(id)?.size;
        self.read(id, 0, size as usize)
    }

    /// Lets `edit` change the contents of a file in memory, which then have `size` bytes. They are
    /// saved by `save`, because DeltaFS replaces whole files.
    fn edit(&mut self, id: u64, size: u64, edit: impl FnOnce(&mut Vec<u8>)) -> Result<()> {
        if self.node(id)?.is_dir {
            return Err(EISDIR);
        }
        let free = match self.node(id)?.local {
            true => 1 << 20,
            false => self.on(id, "", |fs, disk, _| fs.free_bytes(disk))?,
        };
        if size > free {
            return Err(ENOSPC);
        }
        if self.node(id)?.data.is_none() {
            let data = self.read_all(id)?;
            self.node(id)?.data = Some(data);
        }
        let node = self.node(id)?;
        edit(node.data.as_mut().expect("it was just read"));
        node.unsaved = true;
        node.changed = SystemTime::now();
        Ok(())
    }

    pub fn write(&mut self, id: u64, offset: u64, new: &[u8]) -> Result<()> {
        let end = offset.checked_add(new.len() as u64).ok_or(EINVAL)?;
        let size = self.attributes(id)?.size.max(end);
        self.edit(id, size, |data| {
            data.resize(size as usize, 0);
            data[offset as usize..end as usize].copy_from_slice(new);
        })
    }

    pub fn resize(&mut self, id: u64, size: u64) -> Result<()> {
        self.edit(id, size, |data| data.resize(size as usize, 0))
    }

    /// Writes the new contents of a file to the disk.
    pub fn save(&mut self, id: u64) -> Result<()> {
        let node = self.node(id)?;
        if !node.unsaved || node.local || node.removed {
            return Ok(());
        }
        let data = node.data.take().unwrap_or_default();
        node.unsaved = false;
        let result = self.on(id, "", |fs, disk, path| fs.write(disk, path, &data));
        if result == Err(EIO) {
            // The disk may work again later.
            let node = self.node(id)?;
            (node.data, node.unsaved) = (Some(data), true);
        }
        result
    }

    pub fn save_all(&mut self) {
        for id in ROOT..=self.nodes.len() as u64 {
            let _ = self.save(id);
        }
        let _ = self.image.file.sync_all();
    }

    /// Removed files stay readable for programs that have them open.
    #[cfg(target_os = "linux")]
    pub fn opened(&mut self, id: u64) -> Result<()> {
        self.node(id)?.open += 1;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    pub fn closed(&mut self, id: u64) -> Result<()> {
        let node = self.node(id)?;
        node.open = node.open.saturating_sub(1);
        if node.removed && node.open == 0 {
            node.data = None;
        }
        Ok(())
    }

    fn check_new(&mut self, parent: u64, name: &str) -> Result<()> {
        if name.len() > MAX_NAME {
            return Err(ENAMETOOLONG);
        }
        match self.lookup(parent, name) {
            Err(ENOENT) => Ok(()),
            Err(error) => Err(error),
            Ok(_) => Err(EEXIST),
        }
    }

    fn touch(&mut self, id: u64) {
        if let Ok(node) = self.node(id) {
            node.changed = SystemTime::now();
        }
    }

    pub fn create(&mut self, parent: u64, name: &str) -> Result<u64> {
        self.check_new(parent, name)?;
        let local = is_clutter(name);
        if !local {
            self.on(parent, name, |fs, disk, path| fs.write(disk, path, &[]))?;
        }
        self.touch(parent);
        let id = self.add(parent, name, false);
        let node = self.node(id)?;
        node.local = local;
        node.data = local.then(Vec::new);
        Ok(id)
    }

    pub fn make_dir(&mut self, parent: u64, name: &str) -> Result<u64> {
        self.check_new(parent, name)?;
        self.on(parent, name, |fs, disk, path| fs.make_dir(disk, path))?;
        self.touch(parent);
        Ok(self.add(parent, name, true))
    }

    pub fn remove(&mut self, parent: u64, name: &str, dir: bool) -> Result<()> {
        let id = self.lookup(parent, name)?;
        match (self.node(id)?.is_dir, dir) {
            (true, false) => return Err(EISDIR),
            (false, true) => return Err(ENOTDIR),
            _ => {}
        }
        self.keep_open(id)?;
        if !self.node(id)?.local {
            if self.locate(parent)?.is_none() {
                return Err(EACCES); // A whole volume.
            }
            self.on(id, "", |fs, disk, path| fs.remove(disk, path))?;
        }
        self.touch(parent);
        self.forget(id)
    }

    /// Keeps the contents of a file that is still open before it disappears from the disk.
    fn keep_open(&mut self, id: u64) -> Result<()> {
        if self.node(id)?.open > 0 && self.node(id)?.data.is_none() {
            let data = self.read_all(id)?;
            self.node(id)?.data = Some(data);
        }
        Ok(())
    }

    /// Takes a node and everything in it out of the tree.
    fn forget(&mut self, id: u64) -> Result<()> {
        let inside: Vec<_> = (self.numbers.iter())
            .filter(|((parent, _), _)| *parent == id)
            .map(|(_, number)| *number)
            .collect();
        for id in inside {
            self.forget(id)?;
        }
        let node = self.node(id)?;
        node.removed = true;
        if node.open == 0 {
            node.data = None;
        }
        let key = (node.parent, node.name.clone());
        self.numbers.remove(&key);
        Ok(())
    }

    pub fn rename(&mut self, from: u64, name: &str, to: u64, new_name: &str) -> Result<()> {
        let id = self.lookup(from, name)?;
        let old = match self.check_new(to, new_name) {
            Ok(()) => None,
            Err(EEXIST) => Some(self.lookup(to, new_name)?),
            Err(error) => return Err(error),
        };
        if old == Some(id) {
            return Ok(());
        }
        let (is_dir, local) = (self.node(id)?.is_dir, self.node(id)?.local);
        if let Some(old) = old {
            match (self.node(old)?.is_dir, is_dir) {
                (true, false) => return Err(EISDIR),
                (false, true) => return Err(ENOTDIR),
                _ => {}
            }
        }
        let volume = |place: Option<(usize, _)>| place.map(|(volume, _): (_, String)| volume);
        let source_volume = volume(self.locate(from)?);
        let same_volume = source_volume.is_some() && source_volume == volume(self.locate(to)?);
        let to_local = !is_dir && is_clutter(new_name);

        if is_dir {
            if !same_volume {
                return Err(EXDEV);
            }
            if old.is_some() {
                self.remove(to, new_name, true)?;
            }
        }
        if is_dir || (old.is_none() && same_volume && !local && !to_local) {
            let (_, target) = self.locate(to)?.ok_or(EACCES)?;
            let target = format!("{target}/{new_name}");
            self.on(id, "", |fs, disk, path| fs.rename(disk, path, &target))?;
        } else {
            // Writing is the only way to replace a file without a moment in which it is missing.
            let data = self.read_all(id)?;
            if let Some(old) = old {
                self.keep_open(old)?;
            }
            if to_local {
                if old.is_some() {
                    self.remove(to, new_name, false)?;
                }
            } else {
                self.on(to, new_name, |fs, disk, path| fs.write(disk, path, &data))?;
                if let Some(old) = old {
                    self.forget(old)?;
                }
            }
            if !local {
                self.on(id, "", |fs, disk, path| fs.remove(disk, path))?;
            }
            let node = self.node(id)?;
            node.local = to_local;
            node.data = to_local.then_some(data);
            node.unsaved = false;
        }
        self.numbers.remove(&(from, name.into()));
        self.numbers.insert((to, new_name.into()), id);
        let node = self.node(id)?;
        (node.parent, node.name) = (to, new_name.into());
        self.touch(from);
        self.touch(to);
        Ok(())
    }

    /// Total and free bytes. Files cannot use the space of another volume, so this shows the one
    /// with the most free space.
    pub fn space(&mut self) -> Result<(u64, u64)> {
        let mut best = (0, 0);
        for volume in &mut self.volumes {
            let free = volume.fs.free_bytes(&mut self.image)?;
            if free >= best.1 {
                best = (volume.sectors * SECTOR as u64, free);
            }
        }
        Ok(best)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_survive_changes_and_a_new_start() {
        let folder = std::env::temp_dir();
        let path = folder.join(format!("deltafs-test-{}.img", std::process::id()));
        let file = File::create(&path).unwrap();
        file.set_len(4 << 20).unwrap();
        format(&path).unwrap();
        assert!(format(&path).unwrap_err().contains("has data"));

        let mut tree = Tree::open(&path, &folder).unwrap();
        let first = tree.create(ROOT, "first").unwrap();
        tree.write(first, 3, b"text").unwrap();
        tree.save(first).unwrap();
        let second = tree.create(ROOT, "second").unwrap();
        tree.write(second, 0, b"new").unwrap();
        // The new contents have not been saved yet.
        tree.rename(ROOT, "second", ROOT, "first").unwrap();
        assert_eq!(tree.read(second, 0, 100).unwrap(), b"new");
        assert_eq!(tree.attributes(first).err(), Some(ESTALE));
        assert_eq!(tree.lookup(ROOT, "second"), Err(ENOENT));
        assert_eq!(tree.resize(second, 5 << 20), Err(ENOSPC));

        let dir = tree.make_dir(ROOT, "folder").unwrap();
        tree.rename(ROOT, "first", dir, "third").unwrap();
        assert_eq!(tree.remove(ROOT, "folder", true), Err(ENOTEMPTY));
        assert_eq!(tree.remove(ROOT, "folder", false), Err(EISDIR));
        assert_eq!(tree.create(dir, "third"), Err(EEXIST));
        tree.resize(second, 1).unwrap();
        tree.save_all();
        drop(tree);

        let mut tree = Tree::open(&path, &folder).unwrap();
        let dir = tree.lookup(ROOT, "folder").unwrap();
        let names: Vec<_> = tree
            .list(dir)
            .unwrap()
            .into_iter()
            .map(|(_, name)| name)
            .collect();
        assert_eq!(names, ["third"]);
        let file = tree.lookup(dir, "third").unwrap();
        assert_eq!(tree.read(file, 0, 100).unwrap(), b"n");
        std::fs::remove_file(path).unwrap();
    }
}
