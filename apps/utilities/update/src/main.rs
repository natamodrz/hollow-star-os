#![no_std]
#![no_main]

//! Update: puts a newer system from a USB stick or over the network on the installed disk.
//!
//! A stick made by `./delta.sh usb` (or `./delta.sh update-folder` on a web server) has
//! `version`, `sums` (SHA-256 digests), `grub.cfg`, `kernel-<arch>.elf`, and `system-<arch>.hspkg`
//! (updated `/system/tray/*`, `/system/bin/*` and `/system/etc/*`) and `apps-<arch>.hspkg` (the
//! programs, settings and extensions) and `share-<arch>.hspkg` (`/system/share`, since 0.7.157).
//! Each release on GitHub has the same files. Without an address of its own,
//! Update asks GitHub for the list of releases and takes the newest that has them.
//!
//! Every large read, write and hash runs in 256 KiB chunks with `yield_now()` and event pumping so
//! `vfsd` and the desktop stay responsive during an update. The new kernel is written to
//! `kernel-<arch>.new.elf`, read back and verified against `sums` before swapping atomically; the
//! previous kernel remains as `kernel-<arch>.old.elf` ("Previous version" in the boot menu).
//!
//! `sums` ends with a signature of Hollow Star OS (`tools/sign.py`), or of a key of the owner in
//! developer mode. Without one nothing is installed: whoever controls the server, the network or the
//! stick could put anything into the system. It has the digest of `version` too, so that nobody can
//! offer an old system with known faults as a new one.
//!
//! In Hollow Star VM the app starts the kernel from a file of its own. It gets the new one with
//! `MSG_HOST_KERNEL`, and keeps the old one too.

use core::fmt::Write;

#[path = "../../nettools/src/https.rs"]
#[allow(dead_code, reason = "shared with wget, which uses all of it")]
mod https;
mod source;

use guardian_core::signed::{self, Author, Kind, OWN_KEYS, Own};
use libdelta::delta_abi::{
    HOST_KERNEL_FAILED, HOST_KERNEL_FILE, HOST_KERNEL_NONE, HOST_KERNEL_TAKE, HOST_KERNEL_TAKEN,
    KeyCode, POWER_CMD_REBOOT, errno,
};
use libdelta::{Result, Shm, fs, net, println, reboot, sleep_ms, uptime_ms, yield_now};
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::theme::{OK_GREEN, WARN_RED};
use libdelta_ui::{ACCENT, ACCENT_AMBER, Align, BG, MUTED, PANEL_ALT, Rect, TEXT, Text, font};
use source::{
    BOOT, RELEASE_FILES, RELEASES, TESTS_FILE, address, host_kernel, read_text, version_text,
};
use vfs_core::package::Package;
use vfs_core::releases::{self, Version};
use vfs_core::sha256::{self, Sha256};

const WIDTH: i32 = 520;
const HEIGHT: i32 = 300;
const MARGIN: i32 = 20;
/// Downloads go here before they are checked.
const DOWNLOADS: &str = "/user/update";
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
/// How often the progress is drawn.
const DRAW_MS: u64 = 120;

#[derive(Clone, Copy, PartialEq)]
enum State {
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

struct Update {
    state: State,
    current: Version,
    /// Files of this version are missing, so it may be installed again.
    is_incomplete: bool,
    offered: Version,
    /// Where the new system is, such as `/usb1/hollow-star`.
    source: Text<32>,
    /// `x86` or `x86_64`: the kernel that is installed.
    arch: &'static str,
    /// Whether to take test versions from GitHub, and whether the offered one is one.
    tests: bool,
    is_test: bool,
    /// The app Hollow Star VM starts this system with a kernel of its own.
    is_vm: bool,
}

impl Update {
    fn is_needed(&self, version: Version) -> bool {
        version > source::newer_than(self.current, self.is_incomplete)
    }

    fn look(&mut self) {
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

    /// Looks at the version on the network first, and downloads the files of the update only
    /// if it is newer. Returns whether it is.
    fn download(&mut self, window: &mut Window) -> core::result::Result<bool, &'static str> {
        let failed = tr(
            "The update cannot be downloaded. Check the network and the address.",
            "Nie można pobrać aktualizacji. Sprawdź sieć i adres.",
        );
        let _ = fs::make_dir(DOWNLOADS);
        let mut url: Text<128> = Text::default();
        self.is_test = false;
        if let Some(set) = address() {
            url = set;
        } else {
            let what = tr("Asking GitHub for versions", "Pytanie GitHuba o wersje");
            let answer = fetch_one(window, RELEASES, "", what, 0, STEPS, failed)?;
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
                return Ok(false);
            }
            let _ = write!(url, "{RELEASE_FILES}{}", &*version_text(version));
        }
        let mut kernel: Text<32> = Text::default();
        let _ = write!(kernel, "kernel-{}.elf", self.arch);
        let what = tr("Checking the version", "Sprawdzanie wersji");
        let data = fetch_one(window, &url, "version", what, 0, STEPS, failed)?;
        let text = core::str::from_utf8(&data).unwrap_or("");
        self.offered = Version::find(text).ok_or(failed)?;
        if !self.is_needed(self.offered) {
            return Ok(false);
        }
        let what = tr("Downloading the checksums", "Pobieranie sum kontrolnych");
        let sums = fetch_one(window, &url, "sums", what, 1, STEPS, failed)?;
        let sums = core::str::from_utf8(&sums).map_err(|_| failed)?;
        self.check_author(sums, &data)?;
        let what = tr("Downloading the boot menu", "Pobieranie menu startowego");
        fetch_one(window, &url, "grub.cfg", what, 2, STEPS, failed)?;
        let what = tr("Downloading the system", "Pobieranie systemu");
        fetch_one(window, &url, &kernel, what, 3, STEPS, failed)?;
        for (step, package) in PACKAGES.iter().enumerate() {
            let name = package_name(package, self.arch);
            if sha256::expected(sums, &name).is_some() {
                let what = tr("Downloading programs", "Pobieranie programów");
                fetch_one(window, &url, &name, what, 4 + step, STEPS, failed)?;
            } else {
                let _ = fs::remove(&path(&[DOWNLOADS, "/", &name]));
            }
        }
        self.source = Text::from(DOWNLOADS);
        Ok(true)
    }

    /// Whether somebody trusted has signed the list `sums`, and for this version. `version` is the
    /// file of that name.
    fn check_author(&self, sums: &str, version: &[u8]) -> core::result::Result<(), &'static str> {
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
    fn run(&mut self, window: &mut Window) -> core::result::Result<(), &'static str> {
        let unreadable = tr(
            "The update source cannot be read.",
            "Nie można odczytać źródła aktualizacji.",
        );
        let damaged = tr(
            "The update files are damaged. Nothing was changed.",
            "Pliki aktualizacji są uszkodzone. Nic nie zmieniono.",
        );
        let mut progress =
            Progress::new(window, tr("Checking the files", "Sprawdzanie plików"), 0, 5);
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
            give_kernel(window, &given, expected_kernel)?;
            // The small disk of a live system may be full, and most of it is the kernel for the
            // installer.
            let _ = fs::remove(INSTALLER_KERNEL);
        } else if !hash_file_chunked(&installed, &mut progress)
            .is_ok_and(|sum| sum == expected_kernel)
        {
            self.replace_kernel(window, &kernel_name, expected_kernel, &grub)?;
        }

        // Then everything below `/system`.
        let mut progress = Progress::new(
            window,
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
        window: &mut Window,
        kernel_name: &str,
        expected_kernel: [u8; 32],
        grub: &[u8],
    ) -> core::result::Result<(), &'static str> {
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
            window,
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
            window,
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
            window,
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
fn give_kernel(
    window: &mut Window,
    file: &str,
    expected: [u8; 32],
) -> core::result::Result<(), &'static str> {
    let failed = tr(
        "Hollow Star VM could not take the new system. Nothing was changed.",
        "Hollow Star VM nie przyjęła nowego systemu. Nic nie zmieniono.",
    );
    let what = tr("Writing the new system", "Zapisywanie nowego systemu");
    let mut progress = Progress::new(window, what, 1, 5);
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
    let mut progress = Progress::new(window, what, 2, 5);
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
    window: &mut Window,
    url: &str,
    name: &str,
    what: &'static str,
    step: usize,
    steps: usize,
    failed: &'static str,
) -> core::result::Result<Shm, &'static str> {
    let mut from: Text<200> = Text::default();
    let _ = match name {
        "" => write!(from, "{url}"),
        name => write!(from, "{}/{name}", url.trim_end_matches('/')),
    };
    let mut progress = Progress::new(window, what, step, steps);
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
            println!("[update] moved to {to}");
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
) -> core::result::Result<[u8; 32], &'static str> {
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
    window: &'w mut Window,
    what: &'static str,
    step: usize,
    steps: usize,
    /// First or second half of the step, if it has two.
    half: Option<usize>,
    total: Option<usize>,
    drawn: u64,
}

impl<'w> Progress<'w> {
    fn new(window: &'w mut Window, what: &'static str, step: usize, steps: usize) -> Self {
        let mut progress = Self {
            window,
            what,
            step,
            steps,
            half: None,
            total: None,
            drawn: 0,
        };
        progress.show(0, 0);
        progress
    }

    /// `done` of `total` bytes; the total may be unknown (0).
    fn show(&mut self, done: usize, total: usize) {
        // Drain pending compositor events so the desktop stays responsive while updating.
        while self.window.event(0).is_some() {}
        let now = uptime_ms();
        if self.drawn != 0 && now < self.drawn + DRAW_MS && done < total {
            return;
        }
        self.drawn = now.max(1);
        let canvas = &mut self.window.canvas();
        let area = Rect::new(MARGIN, 172, WIDTH - 2 * MARGIN, 64);
        canvas.fill(area, BG);
        let mut line: Text<96> = Text::default();
        let _ = write!(line, "{}", self.what);
        if total > 100_000 {
            let mb = |bytes: usize| (bytes / 100_000) as u32;
            let (a, b) = (mb(done), mb(total));
            let _ = write!(line, ": {}.{} / {}.{} MB", a / 10, a % 10, b / 10, b % 10);
        } else if done > 100_000 {
            let _ = write!(line, ": {} KB", done / 1000);
        }
        canvas.text(&font::TEXT, area.x, area.y, &line, TEXT);
        // The steps before this one are full; this one moves with its bytes.
        let part = match total {
            0 => 0,
            total => (done.min(total) as u64 * 1000 / total as u64) as usize,
        };
        let part = self.half.map_or(part, |half| (half * 1000 + part) / 2);
        let whole = (self.step * 1000 + part) / self.steps.max(1);
        let bar = Rect::new(area.x, area.y + 28, area.w, 12);
        canvas.rounded(bar, 6, PANEL_ALT, 255);
        let filled = (bar.w as usize * whole / 1000) as i32;
        if filled > 0 {
            canvas.rounded(
                Rect::new(bar.x, bar.y, filled.max(12), bar.h),
                6,
                ACCENT,
                255,
            );
        }
        self.window.present();
    }
}

fn path(parts: &[&str]) -> Text<96> {
    let mut text = Text::default();
    for part in parts {
        text.push_str(part);
    }
    text
}

fn button() -> Rect {
    Rect::new(WIDTH - MARGIN - 170, HEIGHT - MARGIN - 36, 170, 36)
}

/// The box and the text for test versions.
fn tests_area() -> Rect {
    Rect::new(MARGIN, HEIGHT - MARGIN - 36, 270, 36)
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    match run() {
        Ok(()) => 0,
        Err(code) => {
            println!("Update ended: error {code}");
            1
        }
    }
}

fn run() -> Result<()> {
    let mut window = Window::open(
        tr("Update", "Aktualizacja"),
        WIDTH as usize,
        HEIGHT as usize,
    )?;
    let mut update = Update {
        state: State::NoStick,
        current: Version::default(),
        is_incomplete: false,
        offered: Version::default(),
        source: Text::default(),
        arch: "x86",
        tests: source::wants_tests(),
        is_test: false,
        is_vm: false,
    };
    update.look();
    // `Install` in the notification of `tray-update`: from the network, without more questions.
    let mut at_once = Window::argument().is_ok_and(|argument| &*argument == "install")
        && update.state != State::Live
        && net::status().is_ok_and(|n| n.link != 0);
    if at_once {
        update.state = State::Online;
    }
    loop {
        draw(&mut window, &update);
        at_once &= matches!(update.state, State::Online | State::Ready);
        let can_choose = update.state == State::Online && address().is_none();
        let wait = if at_once { 0 } else { 2000 };
        let pressed = match window.event(wait) {
            _ if at_once => true,
            Some(Event::Click { x, y, .. }) if can_choose && tests_area().contains(x, y) => {
                update.tests = !update.tests;
                let _ = fs::make_dir("/user/config");
                let _ = fs::write(TESTS_FILE, if update.tests { b"1" } else { b"0" });
                false
            }
            Some(Event::Key(KeyCode::Esc, _)) => return Ok(()),
            Some(Event::Key(KeyCode::Enter, _)) => true,
            Some(Event::Click { x, y, .. }) => button().contains(x, y),
            None if matches!(update.state, State::NoStick) => {
                // Waits for a stick.
                update.look();
                false
            }
            _ => false,
        };
        if !pressed {
            continue;
        }
        match update.state {
            State::Online => {
                draw_busy(&mut window);
                update.state = match update.download(&mut window) {
                    Ok(true) => State::Ready,
                    Ok(false) => State::Current,
                    Err(why) => State::Failed(why),
                };
            }
            State::Ready => {
                draw_busy(&mut window);
                update.state = match update.run(&mut window) {
                    Ok(()) => State::Done,
                    Err(why) => State::Failed(why),
                };
                sound::play(match update.state {
                    State::Done => Sound::Notice,
                    _ => Sound::Exclamation,
                });
            }
            State::Done => {
                // Logs out first. Without the desktop it restarts at once.
                if client::power(POWER_CMD_REBOOT).is_err() {
                    let _ = reboot();
                }
            }
            State::Failed(_) => update.look(),
            _ => return Ok(()),
        }
    }
}

fn draw_busy(window: &mut Window) {
    let canvas = &mut window.canvas();
    let area = button();
    canvas.rounded(area, 8, PANEL_ALT, 255);
    let text = tr("Updating...", "Aktualizowanie...");
    canvas.text_centered(&font::BOLD, area, text, MUTED);
    window.present();
}

fn draw(window: &mut Window, update: &Update) {
    let canvas = &mut window.canvas();
    canvas.fill(canvas.clip(), BG);
    let title = tr("System update", "Aktualizacja systemu");
    canvas.text(&font::BOLD, MARGIN, 18, title, ACCENT_AMBER);
    let mut line: Text<96> = Text::default();
    let _ = write!(
        line,
        "{}: {}",
        tr("This system", "Ten system"),
        &*version_text(update.current)
    );
    canvas.text(&font::TEXT, MARGIN, 52, &line, TEXT);
    let (message, color, action) = match update.state {
        State::Live => (
            tr(
                "Updates are for installed systems. To update this stick, write the new image to it.",
                "Aktualizacje są dla zainstalowanych systemów. Aby zaktualizować pendrive, nagraj nowy obraz.",
            ),
            MUTED,
            tr("Close", "Zamknij"),
        ),
        State::NoStick => (
            tr(
                "Plug in a USB stick with a newer Hollow Star OS.",
                "Włóż pendrive z nowszym Hollow Star OS.",
            ),
            MUTED,
            tr("Close", "Zamknij"),
        ),
        State::Online if update.is_incomplete => (
            tr(
                "Some files of the system are missing. An update from the network adds them.",
                "Brakuje części plików systemu. Aktualizacja z sieci je doda.",
            ),
            WARN_RED,
            tr("Check online", "Sprawdź w sieci"),
        ),
        State::Ready if update.is_incomplete && update.offered == update.current => (
            tr(
                "This version will be installed again, with the files that are missing.",
                "Ta wersja zostanie zainstalowana ponownie, razem z brakującymi plikami.",
            ),
            OK_GREEN,
            tr("Install", "Zainstaluj"),
        ),
        State::Online => (
            tr(
                "Look for a newer Hollow Star OS on GitHub, or plug in a USB stick with one.",
                "Poszukaj nowszego Hollow Star OS na GitHubie albo włóż pendrive z nowszym.",
            ),
            MUTED,
            tr("Check online", "Sprawdź w sieci"),
        ),
        State::Current => (
            tr(
                "This system is up to date: the network offers no newer one.",
                "System jest aktualny: w sieci nie ma nowszego.",
            ),
            OK_GREEN,
            tr("Close", "Zamknij"),
        ),
        State::Ready if update.offered > update.current && update.source.starts_with(DOWNLOADS) => {
            (
                tr(
                    "A newer system was downloaded. Your files stay as they are.",
                    "Pobrano nowszy system. Twoje pliki zostaną.",
                ),
                OK_GREEN,
                tr("Update", "Aktualizuj"),
            )
        }
        State::Ready if update.offered > update.current => (
            tr(
                "A newer system is on the stick. Your files stay as they are.",
                "Na pendrivie jest nowszy system. Twoje pliki zostaną.",
            ),
            OK_GREEN,
            tr("Update", "Aktualizuj"),
        ),
        State::Ready => (
            tr(
                "The stick has the same or an older system.",
                "Na pendrivie jest ten sam lub starszy system.",
            ),
            MUTED,
            tr("Install anyway", "Zainstaluj mimo to"),
        ),
        State::Done if update.is_vm => (
            tr(
                "Done. The old system stays in the menu Machine of Hollow Star VM.",
                "Gotowe. Stary system zostaje w menu Maszyna aplikacji Hollow Star VM.",
            ),
            OK_GREEN,
            tr("Restart", "Uruchom ponownie"),
        ),
        State::Done => (
            tr(
                "Done. The old system stays in the boot menu as \"Previous version\".",
                "Gotowe. Stary system zostaje w menu startowym jako \"Poprzednia wersja\".",
            ),
            OK_GREEN,
            tr("Restart", "Uruchom ponownie"),
        ),
        State::Failed(why) => (why, WARN_RED, tr("Try again", "Spróbuj ponownie")),
    };
    if matches!(update.state, State::Ready | State::Done) {
        line = Text::default();
        let _ = write!(
            line,
            "{} ({}): {}{}",
            if update.source.starts_with(DOWNLOADS) {
                tr("Downloaded", "Pobrano")
            } else {
                tr("On the stick", "Na pendrivie")
            },
            &*update.source,
            &*version_text(update.offered),
            if update.is_test {
                tr(" (test version)", " (wersja testowa)")
            } else {
                ""
            }
        );
        canvas.text_wrapped(
            &font::TEXT,
            Rect::new(MARGIN, 74, WIDTH - 2 * MARGIN, 34),
            &line,
            TEXT,
            Align::Left,
        );
    }
    canvas.text_wrapped(
        &font::TEXT,
        Rect::new(MARGIN, 112, WIDTH - 2 * MARGIN, HEIGHT - 172),
        message,
        color,
        Align::Left,
    );
    if update.state == State::Online && address().is_none() {
        let area = tests_area();
        let mark = Rect::new(area.x, area.y + 9, 18, 18);
        canvas.rounded(mark, 5, if update.tests { ACCENT } else { PANEL_ALT }, 255);
        if update.tests {
            for (x, y) in [
                (4, 8),
                (5, 9),
                (6, 10),
                (7, 11),
                (8, 10),
                (9, 9),
                (10, 8),
                (11, 7),
                (12, 6),
                (13, 5),
            ] {
                canvas.fill(Rect::new(mark.x + x, mark.y + y, 2, 3), BG);
            }
        }
        let text = tr("Also test versions", "Także wersje testowe");
        canvas.text(&font::TEXT, mark.x + 28, area.y + 9, text, TEXT);
    }
    let area = button();
    canvas.rounded(area, 8, ACCENT, 255);
    canvas.text_centered(&font::BOLD, area, action, BG);
    window.present();
}
