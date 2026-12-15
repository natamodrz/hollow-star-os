#![no_std]
#![no_main]

//! Update: puts a newer system from a USB stick or over the network on the installed disk.
//!
//! A stick made by `./delta.sh usb` (or `./delta.sh update-folder` on a web server) has
//! `version`, `sums` (SHA-256 digests), `grub.cfg`, `kernel-<arch>.elf`, and `system-<arch>.hspkg`
//! (updated `/system/tray/*`, `/system/bin/*` and `/system/etc/*`).
//!
//! Every large read, write and hash runs in 256 KiB chunks with `yield_now()` and event pumping so
//! `vfsd` and the desktop stay responsive during an update. The new kernel is written to
//! `kernel-<arch>.new.elf`, read back and verified against `sums` before swapping atomically; the
//! previous kernel remains as `kernel-<arch>.old.elf` ("Previous version" in the boot menu).

use core::fmt::Write;

#[path = "../../nettools/src/https.rs"]
#[allow(dead_code, reason = "shared with wget, which uses all of it")]
mod https;

use libdelta::delta_abi::{KeyCode, POWER_CMD_REBOOT, errno};
use libdelta::{Result, Shm, fs, net, println, reboot, uptime_ms, yield_now};
use libdelta_ui::client::{self, Event, Window};
use libdelta_ui::i18n::tr;
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::theme::{OK_GREEN, WARN_RED};
use libdelta_ui::{ACCENT, ACCENT_AMBER, Align, BG, MUTED, PANEL_ALT, Rect, TEXT, Text, font};
use vfs_core::package::Package;
use vfs_core::sha256::{self, Sha256};

const WIDTH: i32 = 520;
const HEIGHT: i32 = 300;
const MARGIN: i32 = 20;
const BOOT: &str = "/boot/hollow-star";
/// Downloads go here before they are checked.
const DOWNLOADS: &str = "/user/update";
/// One line such as `http://<computer>:8000` or `https://...`, a folder with the same files as
/// `/hollow-star` on a stick (`./delta.sh update-folder` makes them).
const ADDRESS_FILES: [&str; 2] = ["/user/config/update-url", "/boot/hollow-star/update-url"];
/// Without such a file: the files of the newest release on GitHub.
const RELEASES: &str = "https://github.com/natamodrz/hollow-star-os/releases/latest/download";
/// Largest file of an update whose length the server does not tell.
const LARGEST: usize = 24 << 20;
/// Chunk size for disk I/O and hashing: a multiple of both DeltaFS blocks (4 KiB) and every FAT32
/// cluster size (up to 64 KiB), small enough to keep `vfsd` and the desktop responsive.
const CHUNK: usize = 256 * 1024;
/// How often the progress is drawn.
const DRAW_MS: u64 = 120;

#[derive(Clone, Copy, PartialEq, PartialOrd, Default)]
struct Version(u32, u32, u32);

impl Version {
    /// Finds `0.7.13` in text such as `Hollow Star OS v0.7.13 (Delta Kernel)`.
    fn find(text: &str) -> Option<Self> {
        let word = text
            .split_whitespace()
            .find(|w| w.trim_start_matches('v').contains('.'))?;
        let mut parts = word.trim_start_matches('v').split('.');
        let mut next = || parts.next()?.parse().ok();
        Some(Self(next()?, next()?, next()?))
    }

    fn text(self) -> Text<16> {
        let mut text = Text::default();
        let _ = write!(text, "{}.{}.{}", self.0, self.1, self.2);
        text
    }
}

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
    offered: Version,
    /// Where the new system is, such as `/usb1/hollow-star`.
    source: Text<32>,
    /// `x86` or `x86_64`: the kernel that is installed.
    arch: &'static str,
}

fn read_text(path: &str, out: &mut [u8]) -> Option<usize> {
    let data = fs::read(path).ok()?;
    let count = data.len().min(out.len());
    out[..count].copy_from_slice(&data[..count]);
    Some(count)
}

impl Update {
    fn look(&mut self) {
        let mut buffer = [0; 128];
        let len = read_text("/proc/version", &mut buffer).unwrap_or(0);
        let text = core::str::from_utf8(&buffer[..len]).unwrap_or("");
        self.current = Version::find(text).unwrap_or_default();
        let installed = fs::stat(&path(&[BOOT, "/installed"])).is_ok();
        self.arch = if fs::stat(&path(&[BOOT, "/kernel-x86_64.elf"])).is_ok() {
            "x86_64"
        } else {
            "x86"
        };
        if !installed {
            self.state = State::Live;
            return;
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
        let url = address();
        let _ = fs::make_dir(DOWNLOADS);
        let mut kernel: Text<32> = Text::default();
        let _ = write!(kernel, "kernel-{}.elf", self.arch);
        let mut sys_pkg: Text<32> = Text::default();
        let _ = write!(sys_pkg, "system-{}.hspkg", self.arch);

        let ver_data = fetch_one(
            window,
            &url,
            "version",
            tr("Checking the version", "Sprawdzanie wersji"),
            0,
            5,
            failed,
        )?;
        let ver_text = core::str::from_utf8(&ver_data).unwrap_or("");
        self.offered = Version::find(ver_text).ok_or(failed)?;
        if self.offered <= self.current {
            return Ok(false);
        }
        drop(ver_data);

        let sums_data = fetch_one(
            window,
            &url,
            "sums",
            tr("Downloading the checksums", "Pobieranie sum kontrolnych"),
            1,
            5,
            failed,
        )?;
        let has_sys_pkg = core::str::from_utf8(&sums_data)
            .ok()
            .and_then(|s| sha256::expected(s, &sys_pkg))
            .is_some();
        drop(sums_data);
        let steps = if has_sys_pkg { 5 } else { 4 };

        let _ = fetch_one(
            window,
            &url,
            "grub.cfg",
            tr("Downloading the boot menu", "Pobieranie menu startowego"),
            2,
            steps,
            failed,
        )?;
        let _ = fetch_one(
            window,
            &url,
            &kernel,
            tr("Downloading the system", "Pobieranie systemu"),
            3,
            steps,
            failed,
        )?;
        if has_sys_pkg {
            let _ = fetch_one(
                window,
                &url,
                &sys_pkg,
                tr("Downloading system tools", "Pobieranie narzędzi systemu"),
                4,
                steps,
                failed,
            )?;
        } else {
            let _ = fs::remove(&path(&[DOWNLOADS, "/", &sys_pkg]));
        }
        self.source = Text::from(DOWNLOADS);
        Ok(true)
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
        let unwritable = tr(
            "The disk cannot be written. Nothing was changed.",
            "Nie można zapisać dysku. Nic nie zmieniono.",
        );

        let mut progress =
            Progress::new(window, tr("Checking the files", "Sprawdzanie plików"), 0, 5);
        let sums = fs::read(&path(&[&self.source, "/sums"])).map_err(|_| unreadable)?;
        let sums = core::str::from_utf8(&sums).map_err(|_| damaged)?;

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

        let mut sys_pkg_name: Text<32> = Text::default();
        let _ = write!(sys_pkg_name, "system-{}.hspkg", self.arch);
        let sys_pkg_path = path(&[&self.source, "/", &sys_pkg_name]);
        let has_sys_pkg = fs::stat(&sys_pkg_path).is_ok();
        let sys_pkg_expected = sha256::expected(sums, &sys_pkg_name);
        if has_sys_pkg && let Some(expected) = sys_pkg_expected {
            let actual = hash_file_chunked(&sys_pkg_path, &mut progress).map_err(|_| unreadable)?;
            if actual != expected {
                println!("[update] {}: wrong SHA-256", &*sys_pkg_name);
                return Err(damaged);
            }
        }
        progress.show(1, 1);

        // Stream the kernel in 256 KiB chunks straight to `kernel-<arch>.new.elf` while checking
        // the ELF header and computing its SHA-256, so we never hold 15 MiB in RAM or block vfsd.
        let installed = path(&[BOOT, "/", &kernel_name]);
        let mut old: Text<64> = Text::default();
        let _ = write!(old, "{BOOT}/kernel-{}.old.elf", self.arch);
        let mut new: Text<64> = Text::default();
        let _ = write!(new, "{BOOT}/kernel-{}.new.elf", self.arch);
        let src_kernel = path(&[&self.source, "/", &kernel_name]);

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
            println!("[update] {}: wrong SHA-256", &*kernel_name);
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
        if fs::write(&grub_new, &grub).is_ok() {
            let _ = fs::remove(&grub_dst);
            if fs::rename(&grub_new, &grub_dst).is_err() {
                let _ = fs::write(&grub_dst, &grub);
                let _ = fs::remove(&grub_new);
            }
        }
        let _ = fs::write(&path(&[BOOT, "/version"]), self.offered.text().as_bytes());
        progress.show(1, 1);

        // Update `/system/tray/*`, `/system/bin/*` and `/system/etc/*` from `system-<arch>.hspkg`.
        let mut progress = Progress::new(
            window,
            tr("Updating system tools", "Aktualizacja narzędzi systemu"),
            4,
            5,
        );
        if has_sys_pkg {
            install_system_package(&sys_pkg_path, self.arch, &mut progress);
        }
        if self.source.starts_with(DOWNLOADS) {
            for name in ["version", "sums", "grub.cfg", &*kernel_name, &*sys_pkg_name] {
                let _ = fs::remove(&path(&[DOWNLOADS, "/", name]));
            }
        }
        progress.show(1, 1);
        println!(
            "[update] {} -> {}",
            &*self.current.text(),
            &*self.offered.text()
        );
        Ok(())
    }
}

/// The address of the update folder that the user has set, or the releases on GitHub.
fn address() -> Text<128> {
    let set = ADDRESS_FILES.iter().find_map(|file| {
        let mut buffer = [0; 128];
        let len = read_text(file, &mut buffer)?;
        let line = core::str::from_utf8(&buffer[..len])
            .ok()?
            .lines()
            .next()?
            .trim();
        let known = line.starts_with("http://") || line.starts_with("https://");
        known.then(|| Text::from(line))
    });
    set.unwrap_or(Text::from(RELEASES))
}

/// Downloads one update file into `/user/update/<name>` in chunks.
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
    let _ = write!(from, "{}/{name}", url.trim_end_matches('/'));
    let mut progress = Progress::new(window, what, step, steps);
    let data = fetch(&from, &mut progress).map_err(|failure| {
        println!("[update] {}: {failure:?}", &*from);
        match failure {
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

/// Extracts updated `/system/tray/*`, `/system/bin/*` and `/system/etc/*` files from
/// `system-<arch>.hspkg` atomically. Logs errors without aborting a completed kernel swap.
fn install_system_package(pkg_path: &str, arch: &str, progress: &mut Progress) {
    let Ok(raw) = fs::read(pkg_path) else {
        println!("[update] cannot read {pkg_path}");
        return;
    };
    let Ok(package) = Package::parse(&raw) else {
        println!("[update] {pkg_path}: invalid package");
        return;
    };
    if let Err(err) = package.check(arch) {
        println!("[update] {pkg_path}: check failed ({err:?})");
        return;
    }
    let total = package.total_size().max(1);
    let mut done = 0;
    for (idx, entry) in package.files().enumerate() {
        let Ok(entry) = entry else { continue };
        if !entry.path.starts_with("/system/") {
            continue;
        }
        let Some(data) = package.content(idx) else {
            continue;
        };
        make_parents(entry.path);
        let tmp = path(&[entry.path, ".new"]);
        if write_chunked(&tmp, data, progress).is_ok() {
            let _ = fs::remove(entry.path);
            if fs::rename(&tmp, entry.path).is_err() {
                let _ = fs::remove(&tmp);
                println!("[update] failed to replace {}", entry.path);
            }
        }
        done += entry.size;
        progress.show(done, total);
        yield_now();
    }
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
        offered: Version::default(),
        source: Text::default(),
        arch: "x86",
    };
    update.look();
    loop {
        draw(&mut window, &update);
        let pressed = match window.event(2000) {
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
        &*update.current.text()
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
        State::Online => (
            tr(
                "Plug in a USB stick with a newer Hollow Star OS, or look for one on the network.",
                "Włóż pendrive z nowszym Hollow Star OS albo poszukaj go w sieci.",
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
            "{} ({}): {}",
            if update.source.starts_with(DOWNLOADS) {
                tr("Downloaded", "Pobrano")
            } else {
                tr("On the stick", "Na pendrivie")
            },
            &*update.source,
            &*update.offered.text()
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
    let area = button();
    canvas.rounded(area, 8, ACCENT, 255);
    canvas.text_centered(&font::BOLD, area, action, BG);
    window.present();
}
