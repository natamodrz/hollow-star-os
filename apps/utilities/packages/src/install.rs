//! Checks and installs packages, for the Packages program and the command `hspkg`.

use core::fmt::Write;

use guardian_core::signed::{self, Author, Kind, Own};
use libdelta::delta_abi::errno;
use libdelta::fs::Batch;
use libdelta::{Result, Shm, fs};
use libdelta_ui::Text;
use libdelta_ui::i18n::tr;
use vfs_core::package::{self, Entry, Error, Package, RECORDS};
use vfs_core::sha256::Sha256;

/// A file is already there (`EEXIST`, which `delta_abi::errno` does not have).
pub const EXISTS: isize = -17;
/// The disk is full (`ENOSPC`).
pub const NO_SPACE: isize = -28;
pub const ARCH: &str = if cfg!(target_arch = "x86_64") {
    "x86_64"
} else {
    "x86"
};

pub type Path = Text<220>;
/// Hears of so many bytes of work that are done.
pub type Progress<'a> = &'a mut dyn FnMut(usize);

/// Who made the package. `own` is the file `signed::OWN_KEYS`.
pub fn author<'a>(package: &Package<'a>, own: &'a str) -> Author<'a> {
    signed::author(Kind::Package, package.manifest, Own(own))
}

/// Why `package` cannot be installed, after [`Package::check_layout`].
pub fn refusal(package: &Package, error: Error) -> &'static str {
    let (english, polish) = match error {
        // With Debian in `/user/linux`, from before 0.7.168.
        Error::Place(_) | Error::Manifest(_) if package.name() == "lin-compat" => (
            "Hollow Star OS runs Linux programs without this package now. Open the program Linux.",
            "Hollow Star OS uruchamia programy z Linuksa już bez tej paczki. Otwórz program Linux.",
        ),
        _ => error.describe(),
    };
    tr(english, polish)
}

/// The first package that `package` needs and that is not installed.
pub fn missing_need(package: &Package) -> Option<Text<48>> {
    package.values("needs").find_map(|need| {
        let record = record_path(need);
        fs::stat(&record).is_err().then(|| Text::from(need))
    })
}

pub fn record_path(name: &str) -> Path {
    let mut path = Path::default();
    let _ = write!(path, "{RECORDS}/{name}.list");
    path
}

/// Version of `name` already recorded in [`RECORDS`], if installed.
pub fn installed_version(name: &str) -> Option<Text<32>> {
    let data = fs::read(&record_path(name)).ok()?;
    let manifest = core::str::from_utf8(&data).ok()?;
    let version = match manifest_value(manifest.as_bytes(), "version") {
        "" => "?",
        version => version,
    };
    Some(Text::from(version))
}

pub fn manifest_value<'a>(manifest: &'a [u8], key: &str) -> &'a str {
    let text = core::str::from_utf8(manifest).unwrap_or("");
    text.lines()
        .find_map(|line| {
            let (k, value) = line.split_once('=')?;
            (k.trim() == key).then(|| value.trim())
        })
        .unwrap_or("")
}

/// Whether installing `package` touches `/system/` (drivers, system binaries, etc.).
pub fn needs_admin(package: &Package) -> bool {
    package
        .files()
        .flatten()
        .any(|entry| !entry.path.starts_with("/user/"))
}

pub fn is_admin() -> bool {
    fs::session().is_none_or(|session| session.admin)
}

/// The beginning of a package, with its manifest, and the size of the whole file. The contents
/// are read in parts, so that a package may be larger than the memory.
pub fn read_head(path: &str) -> Result<core::result::Result<(Shm, usize), Error>> {
    let size = fs::stat(path)?.size;
    if size < package::HEAD {
        return Ok(Err(Error::NotPackage));
    }
    let head = fs::read_part(path, 0, package::HEAD)?;
    match Package::head_len(&head) {
        Ok(len) if len <= size => Ok(Ok((fs::read_part(path, 0, len)?, size))),
        Ok(_) => Ok(Err(Error::Damaged)),
        Err(error) => Ok(Err(error)),
    }
}

/// Reads the file `entry` of the package at `path`, whose contents start at `place`, in parts,
/// gives each with its offset to `part` and tells whether the digest is right.
fn each_part(
    path: &str,
    (place, entry): (usize, Entry),
    mut part: impl FnMut(usize, &[u8]) -> Result<()>,
) -> Result<bool> {
    let mut sum = Sha256::new();
    let mut done = 0;
    while done < entry.size {
        let len = fs::PART.min(entry.size - done);
        let data = fs::read_part(path, (place + done) as u64, len)?;
        if data.len() != len {
            return Err(errno::EIO);
        }
        sum.update(&data);
        part(done, &data)?;
        done += len;
    }
    Ok(sum.finish() == entry.sum)
}

/// The digests of all files.
pub fn check_sums(
    path: &str,
    package: &Package,
    progress: Progress,
) -> Result<core::result::Result<(), Error>> {
    for (number, file) in package.placed().enumerate() {
        let good = each_part(path, file, |_, data| {
            progress(data.len());
            Ok(())
        })?;
        if !good {
            return Ok(Err(Error::Sum(number)));
        }
        progress(FILE_COST);
    }
    Ok(Ok(()))
}

/// So many bytes take as long as creating a file.
const FILE_COST: usize = 64 * 1024;

/// The work of reading or writing all files of `package`.
pub fn cost(package: &Package) -> usize {
    package.total_size() + package.files().count() * FILE_COST
}

/// Writes the files of a checked package and its record.
pub fn install(source: &str, package: &Package, progress: Progress) -> Result<()> {
    if !is_admin() && needs_admin(package) {
        return Err(errno::EPERM);
    }
    let old = fs::read(&record_path(package.name())).ok();
    let old_manifest = old.as_deref().and_then(|o| core::str::from_utf8(o).ok());
    let mut old_files = Paths::new(old_manifest.unwrap_or(""));
    let mut owned = |path: &str| old_files.contains(path);
    // Nothing of another package or of the user is replaced.
    for entry in package.files().flatten() {
        if fs::stat(entry.path).is_ok() && !owned(entry.path) {
            return Err(EXISTS);
        }
    }
    if !has_space(package) {
        return Err(NO_SPACE);
    }
    let _ = fs::make_dir(RECORDS);
    let record = record_path(package.name());
    if old.is_none() {
        // First of all: if the computer is turned off in the middle, the files that are there belong
        // to the package, so it can be installed again or removed.
        fs::write(&record, package.manifest.as_bytes())?;
    }
    let mut written = 0;
    let mut result = Ok(());
    let mut batch = Batch::new()?;
    let mut folder = "";
    for file in package.placed() {
        let parent = file.1.path.rsplit_once('/').map_or("", |p| p.0);
        if parent != folder {
            result = make_parents(&mut batch, file.1.path);
            folder = parent;
        }
        result = result.and_then(|()| write_file(source, file, &mut batch, progress));
        progress(FILE_COST);
        // Also a file that is only partly there is removed.
        written += 1;
        if result.is_err() {
            break;
        }
    }
    let finished = batch.finish();
    if let Err(code) = result.and(finished) {
        for entry in package.files().flatten().take(written) {
            if !owned(entry.path) {
                batch.remove(entry.path)?;
            }
        }
        batch.finish()?;
        if old.is_none() {
            let _ = fs::remove(&record);
        }
        return Err(code);
    }
    for folder in package.values("folder") {
        make_parents(&mut batch, folder)?;
        batch.make_dir(folder)?;
    }
    // Files of the older version that the new one no longer has.
    if let Some(old) = old_manifest {
        let mut new_files = Paths::new(package.manifest);
        for entry in package::files(old).flatten() {
            if !new_files.contains(entry.path) {
                remove_file(&mut batch, entry.path)?;
            }
        }
    }
    batch.finish()?;
    fs::write(&record, package.manifest.as_bytes())
}

/// Whether the files of `package` fit into the free space of `/user` and `/system`.
fn has_space(package: &Package) -> bool {
    const BLOCK: usize = 4096;
    let mut enough = true;
    let _ = fs::partitions(|part| {
        let files = package.files().flatten().filter(|entry| {
            let rest = entry.path.strip_prefix(part.path);
            rest.is_some_and(|rest| rest.starts_with('/'))
        });
        // Every file and its name also need a little.
        let needed = files.map(|entry| (entry.size.div_ceil(BLOCK).max(1) * BLOCK + 256) as u64);
        enough &= needed.sum::<u64>() <= part.free_bytes;
    });
    enough
}

/// The paths of the files in a manifest. Asked in their order, each is found at once.
struct Paths<'a> {
    manifest: &'a str,
    /// Bytes in front of the line to look at first.
    next: usize,
}

impl<'a> Paths<'a> {
    fn new(manifest: &'a str) -> Self {
        Self { manifest, next: 0 }
    }

    fn contains(&mut self, path: &str) -> bool {
        for (from, to) in [(self.next, self.manifest.len()), (0, self.next)] {
            let mut place = from;
            while place < to {
                let line = self.manifest[place..].lines().next().unwrap_or("");
                place += line.len() + 1;
                // `file=<size> <sha256> <path>`
                if line.starts_with("file=") && line.splitn(3, ' ').nth(2) == Some(path) {
                    self.next = place.min(self.manifest.len());
                    return true;
                }
            }
        }
        false
    }
}

/// Writes `entry` of the package at `source`, in parts if it is large.
fn write_file(
    source: &str,
    file: (usize, Entry),
    batch: &mut Batch,
    progress: Progress,
) -> Result<()> {
    let entry = file.1;
    let large = entry.size > fs::PART;
    if large {
        // Its folder may still be missing.
        batch.finish()?;
        fs::create(entry.path, entry.size as u64)?;
    } else if entry.size == 0 {
        batch.write(entry.path, &[])?;
    }
    let good = each_part(source, file, |offset, data| {
        progress(data.len());
        if large {
            batch.write_part(entry.path, offset as u64, data)
        } else {
            batch.write(entry.path, data)
        }
    })?;
    // Checked before, so the package changed in the meantime.
    if good { Ok(()) } else { Err(errno::EIO) }
}

/// Creates the folders above `path` that are missing.
pub fn make_parents(batch: &mut Batch, path: &str) -> Result<()> {
    let mut end = 0;
    while let Some(next) = path[end + 1..].find('/') {
        end += 1 + next;
        let dir = &path[..end];
        if fs::stat(dir).is_err() {
            batch.make_dir(dir)?;
        }
    }
    Ok(())
}

/// Removes a file of a package and the folders above it that it leaves empty.
pub fn remove_file(batch: &mut Batch, path: &str) -> Result<()> {
    if package::allowed(path) {
        batch.remove(path)?;
        remove_parents(batch, path)?;
    }
    Ok(())
}

/// Removes the folders of `path` that are empty now.
pub fn remove_parents(batch: &mut Batch, path: &str) -> Result<()> {
    let mut dir = path;
    while let Some((parent, _)) = dir.rsplit_once('/')
        && package::allowed(parent)
    {
        batch.remove(parent)?;
        dir = parent;
    }
    Ok(())
}
