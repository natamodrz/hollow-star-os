//! Finds, downloads, checks and installs an update, for the window of Update and for the command
//! `update`.

use core::fmt::Write;

use guardian_core::signed::{self, Author, Kind, OWN_KEYS, Own};
use libdelta::delta_abi::{
    HOST_KERNEL_FAILED, HOST_KERNEL_FILE, HOST_KERNEL_NONE, HOST_KERNEL_TAKE, HOST_KERNEL_TAKEN,
    errno,
};
use libdelta::{Result, Shm, fs, net, println, sleep_ms, uptime_ms, yield_now};
use libdelta_ui::Text;
use libdelta_ui::i18n::tr;
use vfs_core::package::Package;
use vfs_core::releases::{self, Version};
use vfs_core::sha256::{self, Sha256};

use crate::https;
use crate::source::{
    self, BOOT, RELEASE_FILES, RELEASES, address, host_kernel, read_text, version_text,
};

/// With what went wrong, for the user.
pub type Answer<T> = core::result::Result<T, &'static str>;

/// Shows how far an update is.
pub trait Screen {
    /// Called often, also when there is nothing new.
    fn rest(&mut self) {}

    /// What happens now, and how much of all is done, of 1000.
    fn show(&mut self, line: &str, done: usize, part: Part);
}

/// Where a part of the update is.
#[derive(Clone, Copy, PartialEq)]
pub enum Part {
    Begins,
    GoesOn,
    Ends,
}

fn not_downloaded() -> &'static str {
    tr(
        "The update cannot be downloaded. Check the network and the address.",
        "Nie można pobrać aktualizacji. Sprawdź sieć i adres.",
    )
}

/// Downloads go here before they are checked.
pub const DOWNLOADS: &str = "/user/update";
/// Largest file of an update whose length the server does not tell.
const LARGEST: usize = 24 << 20;
/// Chunk size for disk I/O and hashing: a multiple of both DeltaFS blocks (4 KiB) and every FAT32
/// cluster size (up to 64 KiB), small enough to keep `vfsd` and the desktop responsive.
const CHUNK: usize = 256 * 1024;
/// The kernel that the installer of a live system puts on disks.
const INSTALLER_KERNEL: &str = "/system/install/kernel.elf";
/// Packages with the files below `/system`: `<name>-<arch>.hspkg`.
const PACKAGES: [&str; 3] = ["system", "apps", "share"];
/// Steps of a download.
const STEPS: usize = 4 + PACKAGES.len();

#[derive(Clone, Copy, PartialEq)]
pub enum State {
    /// Running from the stick or the network, not from a disk.
    Live,
    NoStick,
    /// No stick, but a network and an update address.
    Online,
    /// The address offers no newer system.
    Current,
    Ready,
    Done,
    Failed(&'static str),
}

pub struct Update {
    pub state: State,
    pub current: Version,
    /// Files of this version are missing, so it may be installed again.
    pub is_incomplete: bool,
    pub offered: Version,
    /// Where the new system is, such as `/usb1/hollow-star`.
    pub source: Text<32>,
    /// `x86` or `x86_64`: the kernel that is installed.
    pub arch: &'static str,
    /// Whether to take test versions from GitHub, and whether the offered one is one.
    pub tests: bool,
    pub is_test: bool,
    /// The app Hollow Star VM starts this system with a kernel of its own.
    pub is_vm: bool,
    /// Where to look on the network instead of the usual place.
    pub address: Option<Text<128>>,
}

impl Update {
    /// Looks at this system, and for a stick.
    pub fn new() -> Self {
        let mut update = Self {
            state: State::NoStick,
            current: Version::default(),
            is_incomplete: false,
            offered: Version::default(),
            source: Text::default(),
            arch: "x86",
            tests: source::wants_tests(),
            is_test: false,
            is_vm: false,
            address: None,
        };
        update.look();
        update
    }

    pub fn is_needed(&self, version: Version) -> bool {
        version > source::newer_than(self.current, self.is_incomplete)
    }

    pub fn look(&mut self) {
        self.current = source::current();
        self.is_incomplete = source::is_incomplete();
        let installed = source::is_installed();
        self.arch = if fs::stat(&path(&[BOOT, "/kernel-x86_64.elf"])).is_ok() {
            "x86_64"
        } else {
            "x86"
        };
        if !installed {
            self.is_vm = source::is_vm();
            if !self.is_vm {
                self.state = State::Live;
                return;
            }
            self.arch = if cfg!(target_arch = "x86_64") {
                "x86_64"
            } else {
                "x86"
            };
        }
        self.state = State::NoStick;
        let mut found = None;
        let _ = fs::partitions(|p| {
            if found.is_none() && fs::is_removable(p.path) {
                let folder = path(&[p.path, "/hollow-star"]);
                let mut buffer = [0; 64];
                let len = read_text(&path(&[&folder, "/version"]), &mut buffer).unwrap_or(0);
                let text = core::str::from_utf8(&buffer[..len]).unwrap_or("");
                if let Some(version) = Version::find(text) {
                    found = Some((Text::from(&*folder), version));
                }
            }
        });
        if let Some((source, version)) = found {
            self.source = source;
            self.offered = version;
            self.state = State::Ready;
        } else if net::status().is_ok_and(|n| n.link != 0) {
            self.state = State::Online;
        }
    }

    /// Asks the network for the newest version. If this system needs it, returns the address of its
    /// files and the one with its number.
    pub fn ask(&mut self, screen: &mut dyn Screen) -> Answer<Option<(Text<128>, Shm)>> {
        let failed = not_downloaded();
        let _ = fs::make_dir(DOWNLOADS);
        let mut url: Text<128> = Text::default();
        self.is_test = false;
        if let Some(set) = self.address.or_else(address) {
            url = set;
        } else {
            let what = tr("Asking GitHub for versions", "Pytanie GitHuba o wersje");
            let answer = fetch_one(screen, RELEASES, "", what, 0, STEPS, failed)?;
            let answer = core::str::from_utf8(&answer).map_err(|_| failed)?;
            let Some((version, is_test)) = releases::newest(answer, self.tests) else {
                println!("[update] GitHub has no version with the files of an update");
                return Err(tr(
                    "GitHub has no version with the files of an update yet.",
                    "Na GitHubie nie ma jeszcze wersji z plikami aktualizacji.",
                ));
            };
            println!("[update] newest on GitHub: {}", &*version_text(version));
            self.is_test = is_test;
            if !self.is_needed(version) {
                self.offered = version;
                return Ok(None);
            }
            let _ = write!(url, "{RELEASE_FILES}{}", &*version_text(version));
        }
        let what = tr("Checking the version", "Sprawdzanie wersji");
        let data = fetch_one(screen, &url, "version", what, 0, STEPS, failed)?;
        let text = core::str::from_utf8(&data).unwrap_or("");
        self.offered = Version::find(text).ok_or(failed)?;
        Ok(self.is_needed(self.offered).then_some((url, data)))
    }

    /// Downloads the files of the newest version if this system needs it. Returns whether it does.
    pub fn download(&mut self, screen: &mut dyn Screen) -> Answer<bool> {
        let failed = not_downloaded();
        let Some((url, data)) = self.ask(screen)? else {
            return Ok(false);
        };
        let mut kernel: Text<32> = Text::default();
        let _ = write!(kernel, "kernel-{}.elf", self.arch);
        let what = tr("Downloading the checksums", "Pobieranie sum kontrolnych");
        let sums = fetch_one(screen, &url, "sums", what, 1, STEPS, failed)?;
        let sums = core::str::from_utf8(&sums).map_err(|_| failed)?;
        self.check_author(sums, &data)?;
        let what = tr("Downloading the boot menu", "Pobieranie menu startowego");
        fetch_one(screen, &url, "grub.cfg", what, 2, STEPS, failed)?;
        let what = tr("Downloading the system", "Pobieranie systemu");
        fetch_one(screen, &url, &kernel, what, 3, STEPS, failed)?;
        for (step, package) in PACKAGES.iter().enumerate() {
            let name = package_name(package, self.arch);
            if sha256::expected(sums, &name).is_some() {
                let what = tr("Downloading programs", "Pobieranie programów");
                fetch_one(screen, &url, &name, what, 4 + step, STEPS, failed)?;
            } else {
                let _ = fs::remove(&path(&[DOWNLOADS, "/", &name]));
            }
        }
        self.source = Text::from(DOWNLOADS);
        Ok(true)
    }

    /// Whether somebody trusted has signed what the stick has.
    pub fn check_stick(&self) -> Answer<()> {
        let read = |name| {
            fs::read(&path(&[&self.source, name])).map_err(|_| {
                tr(
                    "The update source cannot be read.",
                    "Nie można odczytać źródła aktualizacji.",
                )
            })
        };
        let (sums, version) = (read("/sums")?, read("/version")?);
        self.check_author(core::str::from_utf8(&sums).unwrap_or(""), &version)
    }

    /// Whether somebody trusted has signed the list `sums`, and for this version. `version` is the
    /// file of that name.
    fn check_author(&self, sums: &str, version: &[u8]) -> Answer<()> {
        let keys = fs::read(OWN_KEYS);
        let keys = keys
            .as_deref()
            .map_or("", |keys| core::str::from_utf8(keys).unwrap_or(""));
        let author = signed::author(Kind::Update, sums, Own(keys));
        println!("[update] signed by: {author:?}");
        let right = sha256::expected(sums, "version") == Some(sha256::digest(version))
            && Version::find(core::str::from_utf8(version).unwrap_or("")) == Some(self.offered);
        match author {
            Author::Nobody | Author::Unknown(_) => Err(tr(
                "Hollow Star OS has not signed this version yet. Nothing was changed.",
                "Hollow Star OS nie podpisał jeszcze tej wersji. Nic nie zmieniono.",
            )),
            Author::System | Author::Own(_) if right => Ok(()),
            _ => Err(tr(
                "Somebody changed the files of the update. Nothing was changed.",
                "Ktoś zmienił pliki aktualizacji. Nic nie zmieniono.",
            )),
        }
    }

    /// Verifies every file in chunks, atomically replaces the kernel and boot menu while keeping
    /// the old kernel for rollback, and syncs `/system/tray/*`, `/system/bin/*` and `/system/etc/*`.
    pub fn run(&mut self, screen: &mut dyn Screen) -> Answer<()> {
        let unreadable = tr(
            "The update source cannot be read.",
            "Nie można odczytać źródła aktualizacji.",
        );
        let damaged = tr(
            "The update files are damaged. Nothing was changed.",
            "Pliki aktualizacji są uszkodzone. Nic nie zmieniono.",
        );
        let mut progress =
            Progress::new(screen, tr("Checking the files", "Sprawdzanie plików"), 0, 5);
        let sums = fs::read(&path(&[&self.source, "/sums"])).map_err(|_| unreadable)?;
        let sums = core::str::from_utf8(&sums).map_err(|_| damaged)?;
        let version = fs::read(&path(&[&self.source, "/version"])).map_err(|_| unreadable)?;
        self.check_author(sums, &version)?;

        let mut kernel_name: Text<32> = Text::default();
        let _ = write!(kernel_name, "kernel-{}.elf", self.arch);
        let expected_kernel = sha256::expected(sums, &kernel_name).ok_or(damaged)?;

        let grub_expected = sha256::expected(sums, "grub.cfg").ok_or(damaged)?;
        let grub = fs::read(&path(&[&self.source, "/grub.cfg"])).map_err(|_| unreadable)?;
        if sha256::digest(&grub) != grub_expected
            || !core::str::from_utf8(&grub).is_ok_and(|g| g.contains("multiboot"))
        {
            println!("[update] grub.cfg: invalid or wrong SHA-256");
            return Err(damaged);
        }

        // Those that are there and right.
        let mut packages = [None; PACKAGES.len()];
        for (package, is_there) in PACKAGES.iter().zip(&mut packages) {
            let name = package_name(package, self.arch);
            let file = path(&[&self.source, "/", &name]);
            // Older versions do not have all of them.
            let Some(expected) = sha256::expected(sums, &name) else {
                continue;
            };
            let actual = hash_file_chunked(&file, &mut progress).map_err(|_| unreadable)?;
            if actual != expected {
                println!("[update] {}: wrong SHA-256", &*name);
                return Err(damaged);
            }
            *is_there = Some(expected);
        }
        progress.show(1, 1);

        // After an update that could not replace all programs, the kernel is the new one already,
        // and the one to go back to must stay.
        let installed = path(&[BOOT, "/", &kernel_name]);
        let given = path(&[&self.source, "/", &kernel_name]);
        let has_installer = self.is_vm && fs::stat(INSTALLER_KERNEL).is_ok();
        if self.is_vm {
            give_kernel(screen, &given, expected_kernel)?;
            // The small disk of a live system may be full, and most of it is the kernel for the
            // installer.
            let _ = fs::remove(INSTALLER_KERNEL);
        } else if !hash_file_chunked(&installed, &mut progress)
            .is_ok_and(|sum| sum == expected_kernel)
        {
            self.replace_kernel(screen, &kernel_name, expected_kernel, &grub)?;
        }

        // Then everything below `/system`.
        let mut progress = Progress::new(
            screen,
            tr("Updating programs", "Aktualizacja programów"),
            4,
            5,
        );
        let mut fine = true;
        for (package, sum) in PACKAGES.iter().zip(packages) {
            let Some(sum) = sum else { continue };
            let file = path(&[&self.source, "/", &package_name(package, self.arch)]);
            fine &= install_package(&file, self.arch, sum, &mut progress);
        }
        if has_installer {
            let copied =
                copy_and_hash_chunked(&given, INSTALLER_KERNEL, true, &mut progress, "", "", "");
            if copied.is_err() {
                println!("[update] no room for the kernel of the installer");
            }
        }
        if !fine {
            return Err(tr(
                "The system is updated, but some programs could not be replaced. Try again.",
                "System jest zaktualizowany, ale nie udało się podmienić części programów. Spróbuj ponownie.",
            ));
        }
        if self.source.starts_with(DOWNLOADS) {
            for name in ["version", "sums", "grub.cfg", &*kernel_name] {
                let _ = fs::remove(&path(&[DOWNLOADS, "/", name]));
            }
            for package in PACKAGES {
                let _ = fs::remove(&path(&[DOWNLOADS, "/", &package_name(package, self.arch)]));
            }
        }
        progress.show(1, 1);
        println!(
            "[update] {} -> {}",
            &*version_text(self.current),
            &*version_text(self.offered)
        );
        Ok(())
    }

    /// Writes the new kernel, checks it, and swaps it and the boot menu.
    fn replace_kernel(
        &mut self,
        screen: &mut dyn Screen,
        kernel_name: &str,
        expected_kernel: [u8; 32],
        grub: &[u8],
    ) -> Answer<()> {
        let unreadable = tr(
            "The update source cannot be read.",
            "Nie można odczytać źródła aktualizacji.",
        );
        let damaged = tr(
            "The update files are damaged. Nothing was changed.",
            "Pliki aktualizacji są uszkodzone. Nic nie zmieniono.",
        );
        let unwritable = tr(
            "The disk cannot be written. Nothing was changed.",
            "Nie można zapisać dysku. Nic nie zmieniono.",
        );

        // Stream the kernel in 256 KiB chunks straight to `kernel-<arch>.new.elf` while checking
        // the ELF header and computing its SHA-256, so we never hold 15 MiB in RAM or block vfsd.
        let installed = path(&[BOOT, "/", kernel_name]);
        let mut old: Text<64> = Text::default();
        let _ = write!(old, "{BOOT}/kernel-{}.old.elf", self.arch);
        let mut new: Text<64> = Text::default();
        let _ = write!(new, "{BOOT}/kernel-{}.new.elf", self.arch);
        let src_kernel = path(&[&self.source, "/", kernel_name]);

        let mut progress = Progress::new(
            screen,
            tr("Writing the new system", "Zapisywanie nowego systemu"),
            1,
            5,
        );
        let copied_sum = copy_and_hash_chunked(
            &src_kernel,
            &new,
            true,
            &mut progress,
            unreadable,
            damaged,
            unwritable,
        )?;
        if copied_sum != expected_kernel {
            let _ = fs::remove(&new);
            println!("[update] {kernel_name}: wrong SHA-256");
            return Err(damaged);
        }

        // Read back the written kernel from disk in chunks to verify it was stored intact.
        let mut progress = Progress::new(
            screen,
            tr("Checking what was written", "Sprawdzanie zapisu"),
            2,
            5,
        );
        let written_sum = hash_file_chunked(&new, &mut progress).map_err(|_| {
            let _ = fs::remove(&new);
            unwritable
        })?;
        if written_sum != expected_kernel {
            let _ = fs::remove(&new);
            println!("[update] {}: read-back SHA-256 mismatch", &*new);
            return Err(unwritable);
        }

        // Atomically swap kernels and boot menu; the old kernel stays as `kernel-<arch>.old.elf`.
        let mut progress = Progress::new(
            screen,
            tr("Keeping the old system", "Zachowywanie starego systemu"),
            3,
            5,
        );
        let _ = fs::remove(&old);
        fs::rename(&installed, &old).map_err(|_| unwritable)?;
        if fs::rename(&new, &installed).is_err() {
            let _ = fs::rename(&old, &installed);
            return Err(unwritable);
        }
        let grub_new = path(&[BOOT, "/grub.cfg.new"]);
        let grub_dst = path(&[BOOT, "/grub.cfg"]);
        if fs::write(&grub_new, grub).is_ok() {
            let _ = fs::remove(&grub_dst);
            if fs::rename(&grub_new, &grub_dst).is_err() {
                let _ = fs::write(&grub_dst, grub);
                let _ = fs::remove(&grub_new);
            }
        }
        let _ = fs::write(
            &path(&[BOOT, "/version"]),
            version_text(self.offered).as_bytes(),
        );
        progress.show(1, 1);

        Ok(())
    }
}

/// Gives the kernel in `file` to the app, which checks it too and uses it from the next start on.
fn give_kernel(screen: &mut dyn Screen, file: &str, expected: [u8; 32]) -> Answer<()> {
    let failed = tr(
        "Hollow Star VM could not take the new system. Nothing was changed.",
        "Hollow Star VM nie przyjęła nowego systemu. Nic nie zmieniono.",
    );
    let what = tr("Writing the new system", "Zapisywanie nowego systemu");
    let mut progress = Progress::new(screen, what, 1, 5);
    let sum = copy_and_hash_chunked(
        file,
        HOST_KERNEL_FILE,
        true,
        &mut progress,
        failed,
        failed,
        failed,
    )?;
    if sum != expected {
        let _ = fs::remove(HOST_KERNEL_FILE);
        return Err(failed);
    }
    let mut state = host_kernel(HOST_KERNEL_TAKE, sum);
    let end = uptime_ms() + 120_000;
    let mut progress = Progress::new(screen, what, 2, 5);
    while state == HOST_KERNEL_TAKE && uptime_ms() < end {
        sleep_ms(100);
        progress.show(0, 0);
        state = host_kernel(HOST_KERNEL_NONE, sum);
    }
    let _ = fs::remove(HOST_KERNEL_FILE);
    if state != HOST_KERNEL_TAKEN {
        println!(
            "[update] the app did not take the kernel{}",
            if state == HOST_KERNEL_FAILED {
                ": refused"
            } else {
                ""
            }
        );
        return Err(failed);
    }
    Ok(())
}

/// `<package>-<arch>.hspkg`
fn package_name(package: &str, arch: &str) -> Text<32> {
    let mut name = Text::default();
    let _ = write!(name, "{package}-{arch}.hspkg");
    name
}

/// Downloads one update file into `/user/update/<name>` in chunks. Without a name it only gives
/// what is at `url`.
fn fetch_one(
    screen: &mut dyn Screen,
    url: &str,
    name: &str,
    what: &'static str,
    step: usize,
    steps: usize,
    failed: &'static str,
) -> Answer<Shm> {
    let mut from: Text<200> = Text::default();
    let _ = match name {
        "" => write!(from, "{url}"),
        name => write!(from, "{}/{name}", url.trim_end_matches('/')),
    };
    let mut progress = Progress::new(screen, what, step, steps);
    progress.half = Some(0);
    let data = fetch(&from, &mut progress).map_err(|failure| {
        println!("[update] {}: {failure:?}", &*from);
        match failure {
            https::Failure::Status(403 | 429) if name.is_empty() => tr(
                "GitHub does not answer more questions from this network now. Try again in an hour.",
                "GitHub nie przyjmuje teraz więcej pytań z tej sieci. Spróbuj za godzinę.",
            ),
            https::Failure::Status(404) if step == 0 => tr(
                "No update has been published at the address yet.",
                "Pod tym adresem nie opublikowano jeszcze aktualizacji.",
            ),
            https::Failure::Secure(_) | https::Failure::NoRoots => tr(
                "The server of the update could not be trusted. Nothing was downloaded.",
                "Serwer aktualizacji nie jest zaufany. Niczego nie pobrano.",
            ),
            _ => failed,
        }
    })?;
    if name.is_empty() {
        return Ok(data);
    }
    // The bar goes on from the half where the download has ended.
    progress.half = Some(1);
    progress.what = tr("Saving the files", "Zapisywanie plików");
    write_chunked(&path(&[DOWNLOADS, "/", name]), &data, &mut progress).map_err(|_| failed)?;
    Ok(data)
}

/// A file of the update in memory, over HTTP or HTTPS.
fn fetch(url: &str, progress: &mut Progress) -> core::result::Result<Shm, https::Failure> {
    let mut sink = Memory {
        data: None,
        len: 0,
        progress,
    };
    if url.starts_with("https://") {
        let options = https::Options {
            check: true,
            roots: https::ROOTS,
        };
        https::fetch(url, options, &mut sink, &mut |to, _| {
            // Without what follows `?`, which is long and may be a key for this download.
            println!("[update] moved to {}", to.split('?').next().unwrap_or(""));
        })?;
    } else {
        let mut started = false;
        net::http_get(url, |length, part| {
            if !core::mem::replace(&mut started, true) {
                https::Sink::begin(&mut sink, length)?;
            }
            https::Sink::save(&mut sink, part)
        })?;
    }
    let len = sink.len;
    let mut data = match sink.data {
        Some(shm) => shm,
        None => Shm::new(1).map_err(https::Failure::Code)?,
    };
    data.truncate(len);
    Ok(data)
}

/// Writes `data` to `path` in `CHUNK`-sized pieces, yielding between chunks so `vfsd` and the
/// desktop stay responsive.
fn write_chunked(path: &str, data: &[u8], progress: &mut Progress) -> Result<()> {
    let _ = fs::remove(path);
    if data.len() <= CHUNK {
        fs::write(path, data)?;
        progress.show(data.len(), data.len().max(1));
        yield_now();
        return Ok(());
    }
    fs::create(path, data.len() as u64)?;
    let mut off = 0;
    while off < data.len() {
        let end = (off + CHUNK).min(data.len());
        if let Err(err) = fs::write_part(path, off as u64, &data[off..end]) {
            let _ = fs::remove(path);
            return Err(err);
        }
        off = end;
        progress.show(off, data.len());
        yield_now();
    }
    Ok(())
}

/// Copies `from` to `to` in `CHUNK`-sized pieces while hashing the stream and optionally checking
/// the ELF header. Removes `to` on any error.
fn copy_and_hash_chunked(
    from: &str,
    to: &str,
    require_elf: bool,
    progress: &mut Progress,
    unreadable: &'static str,
    damaged: &'static str,
    unwritable: &'static str,
) -> Answer<[u8; 32]> {
    let total = fs::stat(from).map_err(|_| unreadable)?.size;
    if total == 0 {
        return Err(damaged);
    }
    let _ = fs::remove(to);
    fs::create(to, total as u64).map_err(|_| unwritable)?;
    let mut hasher = Sha256::new();
    let mut off = 0;
    while off < total {
        let take = (total - off).min(CHUNK);
        let part = fs::read_part(from, off as u64, take).map_err(|_| {
            let _ = fs::remove(to);
            unreadable
        })?;
        if part.len() != take {
            let _ = fs::remove(to);
            return Err(unreadable);
        }
        if off == 0 && require_elf && !part.starts_with(b"\x7fELF") {
            let _ = fs::remove(to);
            println!("[update] {from}: missing ELF magic");
            return Err(damaged);
        }
        hasher.update(&part);
        if fs::write_part(to, off as u64, &part).is_err() {
            let _ = fs::remove(to);
            return Err(unwritable);
        }
        off += take;
        progress.show(off, total);
        yield_now();
    }
    Ok(hasher.finish())
}

/// Computes the SHA-256 digest of a file in `CHUNK`-sized pieces, yielding between chunks.
fn hash_file_chunked(path: &str, progress: &mut Progress) -> Result<[u8; 32]> {
    let total = fs::stat(path)?.size;
    let mut hasher = Sha256::new();
    let mut off = 0;
    while off < total {
        let take = (total - off).min(CHUNK);
        let part = fs::read_part(path, off as u64, take)?;
        if part.len() != take {
            return Err(errno::EIO);
        }
        hasher.update(&part);
        off += take;
        progress.show(off, total);
        yield_now();
    }
    Ok(hasher.finish())
}

/// Creates every parent directory of `file_path` (e.g. `/system`, `/system/tray`).
fn make_parents(file_path: &str) {
    let bytes = file_path.as_bytes();
    for i in 1..bytes.len() {
        if bytes[i] == b'/' {
            let _ = fs::make_dir(&file_path[..i]);
        }
    }
}

/// Puts the files of a package in their places, one after another. Returns whether all are there.
/// `sum` is its digest.
fn install_package(pkg_path: &str, arch: &str, sum: [u8; 32], progress: &mut Progress) -> bool {
    let Ok(raw) = fs::read(pkg_path) else {
        println!("[update] cannot read {pkg_path}");
        return false;
    };
    // Other programs can write to the folder of downloads, also since the first check.
    if sha256::digest(&raw) != sum {
        println!("[update] {pkg_path}: it has changed");
        return false;
    }
    let Ok(package) = Package::parse(&raw) else {
        println!("[update] {pkg_path}: invalid package");
        return false;
    };
    if let Err(err) = package.check_system(arch) {
        println!("[update] {pkg_path}: check failed ({err:?})");
        return false;
    }
    let mut fine = true;
    let total = package.total_size().max(1);
    let mut done = 0;
    for (idx, entry) in package.files().enumerate() {
        let (Ok(entry), Some(data)) = (entry, package.content(idx)) else {
            continue;
        };
        make_parents(entry.path);
        let tmp = path(&[entry.path, ".new"]);
        let mut replaced = write_chunked(&tmp, data, progress);
        if replaced.is_ok() {
            let _ = fs::remove(entry.path);
            replaced = fs::rename(&tmp, entry.path);
        }
        if let Err(code) = replaced {
            let _ = fs::remove(&tmp);
            println!("[update] {}: error {code}", entry.path);
            fine = false;
        }
        done += entry.size;
        progress.show(done, total);
        yield_now();
    }
    fine
}

/// Collects a download and shows how far it is.
struct Memory<'a, 'w> {
    data: Option<Shm>,
    len: usize,
    progress: &'a mut Progress<'w>,
}

impl https::Sink for Memory<'_, '_> {
    fn begin(&mut self, length: Option<usize>) -> core::result::Result<(), isize> {
        let size = length.unwrap_or(LARGEST);
        if size > LARGEST {
            return Err(errno::ENOMEM);
        }
        self.data = Some(Shm::new(size.max(1))?);
        self.progress.total = length;
        Ok(())
    }

    fn save(&mut self, part: &[u8]) -> core::result::Result<(), isize> {
        let data = self.data.as_mut().ok_or(errno::EIO)?;
        let place = data
            .get_mut(self.len..self.len + part.len())
            .ok_or(errno::ENOMEM)?;
        place.copy_from_slice(part);
        self.len += part.len();
        let total = self.progress.total.unwrap_or(0);
        self.progress.show(self.len, total);
        yield_now();
        Ok(())
    }
}

/// The bar under the message while the update downloads or installs: step `step` of `steps`.
struct Progress<'w> {
    screen: &'w mut dyn Screen,
    what: &'static str,
    step: usize,
    steps: usize,
    /// First or second half of the step, if it has two.
    half: Option<usize>,
    total: Option<usize>,
}

impl<'w> Progress<'w> {
    fn new(screen: &'w mut dyn Screen, what: &'static str, step: usize, steps: usize) -> Self {
        let mut progress = Self {
            screen,
            what,
            step,
            steps,
            half: None,
            total: None,
        };
        progress.show(0, 0);
        progress
    }

    /// `done` of `total` bytes; the total may be unknown (0).
    fn show(&mut self, done: usize, total: usize) {
        self.screen.rest();
        let mut line: Text<96> = Text::default();
        let _ = write!(line, "{}", self.what);
        if total > 100_000 {
            let mb = |bytes: usize| (bytes / 100_000) as u32;
            let (a, b) = (mb(done), mb(total));
            let _ = write!(line, ": {}.{} / {}.{} MB", a / 10, a % 10, b / 10, b % 10);
        } else if done > 100_000 {
            let _ = write!(line, ": {} KB", done / 1000);
        }
        // The steps before this one are full; this one moves with its bytes.
        let part = match total {
            0 => 0,
            total => (done.min(total) as u64 * 1000 / total as u64) as usize,
        };
        let part = self.half.map_or(part, |half| (half * 1000 + part) / 2);
        let whole = (self.step * 1000 + part) / self.steps.max(1);
        let part = match total {
            0 if done == 0 => Part::Begins,
            1.. if done >= total => Part::Ends,
            _ => Part::GoesOn,
        };
        self.screen.show(&line, whole, part);
    }
}

fn path(parts: &[&str]) -> Text<96> {
    let mut text = Text::default();
    for part in parts {
        text.push_str(part);
    }
    text
}
