//! Installs a Linux system from an archive with its files (a "root file system" or rootfs), which
//! may be on the computer or on a server.

use core::cell::Cell;
use core::fmt::Write;

use libdelta::delta_abi::errno;
use libdelta::fs::Batch;
use libdelta::{Result, Shm, fs, net};
use libdelta_ui::{Text, linux};
use libunpack::tar::{Archive, Kind};
use libunpack::{Reader, Source};

use crate::files::{self, Path, copy_file, each, joined, make_way, mark, unmark};
use crate::systems::{self, Partitions, State, about};
use crate::{Failure, Step, Watch, https};

type Done<T> = core::result::Result<T, Failure>;

/// Systems that can be downloaded, one in each line: a short name, the name, MiB and the address,
/// with `|` between them. An administrator can add others in the second file.
const OFFERS: [&str; 2] = ["/system/share/linux/systems", "/system/etc/linux-systems"];

#[derive(Clone, Copy, Debug, Default)]
pub struct Offer {
    pub id: Text<24>,
    pub name: Text<48>,
    pub mib: u32,
    pub url: Text<240>,
}

pub fn offers<const N: usize>() -> ([Offer; N], usize) {
    let mut list = [Offer::default(); N];
    let mut count = 0;
    for path in OFFERS {
        let file = fs::read(path).ok();
        let text = file.as_deref().and_then(|f| core::str::from_utf8(f).ok());
        for line in text.unwrap_or("").lines() {
            let mut parts = line.split('|').map(str::trim);
            let (Some(id), Some(name), Some(mib), Some(url)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            if count < N && !id.starts_with('#') && url.len() <= 240 {
                list[count] = Offer {
                    id: Text::from(id),
                    name: Text::from(name),
                    mib: mib.parse().unwrap_or(0),
                    url: Text::from(url),
                };
                count += 1;
            }
        }
    }
    (list, count)
}

/// A link of Linux: a small file that only `linux` follows (lin-compat/src/names.c).
const LINK: &[u8] = b"\x7fSYMLINK\n";
/// `linux` gives the programs ours instead.
const OURS: [&str; 4] = ["dev", "proc", "sys", "tmp"];
const DOWNLOAD: &str = ".download";
const MIB: u64 = 1 << 20;

pub fn is_address(source: &str) -> bool {
    source.starts_with("http://") || source.starts_with("https://")
}

/// Installs the archive `source`, a file or an address, in the folder `root`. If that fails or is
/// stopped, nothing of it stays.
pub fn install(source: &str, root: &str, watch: Watch) -> Done<()> {
    if !systems::is_place(root) {
        return Err(Failure::Path);
    }
    if !matches!(systems::state(root), State::Empty | State::Unfinished) {
        return Err(Failure::Taken);
    }
    if !is_address(source) {
        fs::stat(source)?;
    }
    let was_there = fs::stat(root).is_ok();
    make_way(root)?;
    mark(root)?;
    let result = fill(source, root, watch);
    if result.is_err() {
        // The folder had nothing, or only what is left of such a try.
        let _ = files::remove(root, watch);
        if was_there {
            let _ = make_way(root);
        }
    }
    result
}

fn fill(source: &str, root: &str, watch: Watch) -> Done<()> {
    if is_address(source) {
        let file = joined(root, DOWNLOAD)?;
        download(source, &file, watch)?;
        unpack(&file, root, watch)?;
        fs::remove(&file)?;
    } else {
        unpack(source, root, watch)?;
    }
    if !linux::is_system(root) {
        return Err(Failure::NotLinux);
    }
    settle(root)?;
    unmark(root)?;
    Ok(fs::sync()?)
}

/// Writes what comes from a server to a file, in parts of [`fs::PART`].
struct Download<'a, 'w> {
    path: &'a str,
    part: Shm,
    filled: usize,
    written: u64,
    all: u64,
    /// Failures that have no error number.
    failure: Option<Failure>,
    /// The server has sent us to one without encryption.
    unsafe_now: &'a Cell<bool>,
    watch: Watch<'w>,
}

impl Download<'_, '_> {
    fn flush(&mut self) -> Result<()> {
        if self.filled > 0 {
            fs::write_part(self.path, self.written, &self.part[..self.filled])?;
            self.written += self.filled as u64;
            self.filled = 0;
        }
        Ok(())
    }
}

impl https::Sink for Download<'_, '_> {
    fn begin(&mut self, length: Option<usize>) -> Result<()> {
        let free = Partitions::now().free(self.path);
        self.failure = match length {
            _ if self.unsafe_now.get() => Some(Failure::Trust),
            None => Some(Failure::NoSize),
            Some(length) => check_space(length as u64, free).err(),
        };
        if self.failure.is_some() {
            return Err(errno::EINVAL);
        }
        self.all = length.unwrap_or(0) as u64;
        fs::create(self.path, self.all)
    }

    fn save(&mut self, mut data: &[u8]) -> Result<()> {
        while !data.is_empty() {
            let len = data.len().min(self.part.len() - self.filled);
            self.part[self.filled..self.filled + len].copy_from_slice(&data[..len]);
            self.filled += len;
            data = &data[len..];
            if self.filled == self.part.len() {
                self.flush()?;
            }
        }
        let part = self.written + self.filled as u64;
        let goes_on = (self.watch)(Step::Download {
            part,
            all: self.all,
        });
        goes_on.then_some(()).ok_or(errno::EINTR)
    }
}

fn check_space(needed: u64, free: Option<u64>) -> Done<()> {
    match free {
        Some(free) if free < needed => Err(Failure::Space(needed.div_ceil(MIB), free / MIB)),
        _ => Ok(()),
    }
}

fn download(url: &str, path: &str, watch: Watch) -> Done<()> {
    let unsafe_now = Cell::new(false);
    let mut file = Download {
        path,
        part: Shm::new(fs::PART)?,
        filled: 0,
        written: 0,
        all: 0,
        failure: None,
        unsafe_now: &unsafe_now,
        watch,
    };
    let result = if url.starts_with("https://") {
        let options = https::Options {
            check: true,
            roots: https::ROOTS,
        };
        https::fetch(url, options, &mut file, &mut |_, is_unsafe| {
            unsafe_now.set(is_unsafe);
        })
    } else {
        let mut begun = false;
        let result = net::http_get(url, |length, part| {
            if !core::mem::replace(&mut begun, true) {
                https::Sink::begin(&mut file, length)?;
            }
            https::Sink::save(&mut file, part)
        });
        result.map_err(https::Failure::Code)
    };
    if let Some(failure) = file.failure {
        return Err(failure);
    }
    result.map_err(|failure| match failure {
        https::Failure::Code(code) => Failure::Code(code),
        https::Failure::Status(status) => Failure::Status(status),
        https::Failure::Secure(_) | https::Failure::NoRoots => Failure::Trust,
        https::Failure::TooManyRedirects => Failure::Code(errno::EIO),
    })?;
    file.flush()?;
    match file.written == file.all {
        true => Ok(()),
        false => Err(Failure::Code(errno::EIO)),
    }
}

/// Reads an archive in parts of [`fs::PART`].
struct File<'a> {
    path: &'a str,
    size: u64,
    place: u64,
    part: Option<Shm>,
    next: usize,
}

impl Source for File<'_> {
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        let empty = self
            .part
            .as_ref()
            .is_none_or(|part| self.next == part.len());
        if empty {
            let len = (self.size - self.place).min(fs::PART as u64) as usize;
            if len == 0 {
                return Ok(0);
            }
            // The old one goes first, as both would need memory.
            self.part = None;
            let part = fs::read_part(self.path, self.place, len)?;
            if part.is_empty() {
                return Err(errno::EIO);
            }
            self.place += part.len() as u64;
            self.next = 0;
            self.part = Some(part);
        }
        let rest = self.part.as_deref().map_or(&[][..], |p| &p[self.next..]);
        let len = rest.len().min(out.len());
        out[..len].copy_from_slice(&rest[..len]);
        self.next += len;
        Ok(len)
    }
}

/// Bytes that a file with an archive needs at least on the disk, if it says so.
fn unpacked_size(path: &str, size: u64) -> Result<u64> {
    if size < 18 || fs::read_part(path, 0, 2)?[..] != [0x1F, 0x8B] {
        return Ok(size);
    }
    let end = fs::read_part(path, size - 4, 4)?;
    let end = u64::from(u32::from_le_bytes(*end.first_chunk().ok_or(errno::EIO)?));
    // No system becomes this much smaller: the end of the file is missing. Unpacking tells it.
    Ok(if end > size * 30 { size } else { end })
}

fn unpack(path: &str, root: &str, watch: Watch) -> Done<()> {
    let size = fs::stat(path)?.size as u64;
    check_space(unpacked_size(path, size)?, Partitions::now().free(root))?;
    let file = File {
        path,
        size,
        place: 0,
        part: None,
        next: 0,
    };
    let reader = Reader::new(file, |bytes| Shm::new(bytes).ok())?;
    let mut archive = Archive::new(reader);
    let mut batch = Batch::new()?;
    let mut buffer = Shm::new(fs::PART)?;
    // The folder of the last file, which is there.
    let mut last = Path::default();
    while let Some(member) = archive.next_member()? {
        let part = archive.place();
        if !watch(Step::Unpack { part, all: size }) {
            return Err(Failure::Code(errno::EINTR));
        }
        // Nothing may lead out of the folder, and names that are too long are left out.
        let Some(name) = member.name.as_str().and_then(clean) else {
            continue;
        };
        let Ok(target) = joined(root, name) else {
            continue;
        };
        if OURS.contains(&name.split('/').next().unwrap_or("")) {
            continue;
        }
        let folder = match member.kind {
            Kind::Folder => &*target,
            _ => target.rsplit_once('/').map_or("", |parts| parts.0),
        };
        if *last != *folder {
            for (end, _) in folder.match_indices('/').filter(|(i, _)| *i > root.len()) {
                batch.make_dir(&folder[..end])?;
            }
            if folder.len() > root.len() {
                batch.make_dir(folder)?;
            }
            last = Path::from(folder);
        }
        match member.kind {
            Kind::File => {
                let large = member.size > fs::PART as u64;
                if large {
                    // The folder may still be missing.
                    batch.finish()?;
                    fs::create(&target, member.size)?;
                }
                let mut place = 0;
                loop {
                    let mut filled = 0;
                    while filled < buffer.len() {
                        match archive.read(&mut buffer[filled..])? {
                            0 => break,
                            len => filled += len,
                        }
                    }
                    if !large {
                        batch.write(&target, &buffer[..filled])?;
                        break;
                    }
                    if filled == 0 {
                        break;
                    }
                    fs::write_part(&target, place, &buffer[..filled])?;
                    place += filled as u64;
                }
            }
            Kind::Link => {
                let Some(to) = member.target.as_str() else {
                    continue;
                };
                let end = LINK.len() + to.len();
                buffer[..LINK.len()].copy_from_slice(LINK);
                buffer[LINK.len()..end].copy_from_slice(to.as_bytes());
                batch.write(&target, &buffer[..end])?;
            }
            Kind::SameFile => {
                // Files have one name here, so the other one is a copy.
                let first = member.target.as_str().and_then(clean);
                if let Some(Ok(first)) = first.map(|first| joined(root, first)) {
                    batch.finish()?;
                    copy_file(&first, &target, &mut batch)?;
                }
            }
            Kind::Folder | Kind::Other => {}
        }
    }
    Ok(batch.finish()?)
}

/// A name in an archive without what stands for its first folder. `None` for that folder, and for a
/// name that leads out of it.
fn clean(name: &str) -> Option<&str> {
    let mut name = name.trim_end_matches('/');
    loop {
        name = match name.strip_prefix("./").or(name.strip_prefix('/')) {
            Some(rest) => rest,
            None => break,
        };
    }
    let good = name.split('/').all(|part| !matches!(part, "" | "." | ".."));
    good.then_some(name)
}

/// Changes settings that do not fit here.
fn settle(root: &str) -> Result<()> {
    let mut batch = Batch::new()?;
    let folder = joined(root, "etc/apt/apt.conf.d")?;
    if fs::stat(&folder).is_ok() {
        // Made for containers. Without the cache that they turn off, every start of apt takes long.
        each(&folder, |name, _| match name.starts_with("docker-") {
            true => batch.remove(&joined(&folder, name)?),
            false => Ok(()),
        })?;
        // apt cannot give up the rights of user 0 here.
        let text = b"APT::Sandbox::User \"root\";\nAPT::Keep-Downloaded-Packages \"false\";\n\
                     Acquire::Languages \"none\";\n";
        batch.write(&joined(&folder, "99hollow-star")?, text)?;
    }
    let folder = joined(root, "etc/dpkg/dpkg.cfg.d")?;
    if fs::stat(&folder).is_ok() {
        // The file server writes safely anyway.
        batch.write(&joined(&folder, "99hollow-star")?, b"force-unsafe-io\n")?;
    }
    if fs::stat(&joined(root, "etc/debian_version")?).is_ok() {
        // Bash of Debian and Ubuntu shows this in front of the prompt.
        let mut name = about(root, "NAME");
        let end = name.find(' ').unwrap_or(name.len());
        name = Text::from(&name[..end]);
        let _ = writeln!(name);
        batch.write(&joined(root, "etc/debian_chroot")?, name.as_bytes())?;
    }
    ask_in_plain_text(root, &mut batch)?;
    batch.finish()
}

/// Nothing that shows windows in a terminal is in a small Debian, and debconf would say so each time.
fn ask_in_plain_text(root: &str, batch: &mut Batch) -> Result<()> {
    const OLD: &str = "\nValue: Dialog\n";
    const NEW: &str = "\nValue: Teletype\n";
    let path = joined(root, "var/cache/debconf/config.dat")?;
    let Ok(old) = fs::read(&path) else {
        return Ok(());
    };
    let Ok(text) = core::str::from_utf8(&old) else {
        return Ok(());
    };
    let more = text.matches(OLD).count() * (NEW.len() - OLD.len());
    let mut new = Shm::new(text.len() + more)?;
    let mut len = 0;
    for (number, part) in text.split(OLD).enumerate() {
        for piece in [if number > 0 { NEW } else { "" }, part] {
            new[len..len + piece.len()].copy_from_slice(piece.as_bytes());
            len += piece.len();
        }
    }
    batch.write(&path, &new[..len])
}
