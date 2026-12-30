//! Shared driver catalog, hardware autodetect, download and install engine for `Drivers.hsapp`
//! and the `drivers` CLI command.

use core::fmt::Write;

use guardian_core::signed::{self, Author, Kind, OWN_KEYS, Own};
use libdelta::delta_abi::{PciDeviceInfo, errno};
use libdelta::fs::{self, Batch, NewFile};
use libdelta::{Shm, UsbDevice, net, pci_devices, usb_devices};
use libdelta_ui::Text;
use libdelta_ui::i18n::tr;
use vfs_core::drivers::{self, CatalogEntry, Category};
use vfs_core::package::{self, EXTENSIONS, Package, RECORDS};
use vfs_core::sha256::{self, Sha256};

use crate::https;
use crate::install;

/// Default signed driver catalog URL on GitHub.
pub const DEFAULT_CATALOG_URL: &str =
    "https://raw.githubusercontent.com/natamodrz/hollow-star-drivers/main/catalog.txt";

/// Optional override files containing a single `http://` or `https://` catalog URL.
pub const URL_FILES: [&str; 2] = ["/user/config/drivers-url", "/system/etc/drivers-url"];

/// Temporary path used while downloading and verifying a `.hspkg` before installing.
const CACHE_DIR: &str = "/user/cache";
const CACHE_FILE: &str = "/user/cache/driver-download.hspkg";

/// Maximum catalog text size (64 KiB).
const MAX_CATALOG_BYTES: usize = 64 * 1024;
/// Maximum catalog entries held in memory.
pub const MAX_ENTRIES: usize = 64;
/// Maximum detected PCI or USB devices stored for matching.
pub const MAX_DEVICES: usize = 32;
/// Maximum installed `.dkex` extensions listed.
pub const MAX_INSTALLED: usize = 32;

/// Trust status of the loaded `catalog.txt`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogTrust {
    /// Signed by an official Hollow Star OS key.
    System,
    /// Signed by a user-trusted developer key (`/system/guardian/keys`).
    Developer,
    /// Unsigned catalog allowed only from a custom URL while developer mode is on.
    UnsignedDev,
}

impl CatalogTrust {
    pub fn label(self) -> &'static str {
        match self {
            Self::System => tr("Signed by Hollow Star OS", "Podpisany przez Hollow Star OS"),
            Self::Developer => tr("Signed by developer key", "Podpisany kluczem deweloperskim"),
            Self::UnsignedDev => tr(
                "Unsigned custom catalog (Developer mode)",
                "Niepodpisany własny katalog (Tryb deweloperski)",
            ),
        }
    }
}

/// Hardware snapshot collected from PCI (`libdelta::pci_devices`) and USB (`svc.usb`).
pub struct Hardware {
    pub pci: [PciDeviceInfo; MAX_DEVICES],
    pub pci_count: usize,
    pub usb: [UsbDevice; MAX_DEVICES],
    pub usb_count: usize,
}

impl Hardware {
    pub fn scan() -> Self {
        let mut pci = [PciDeviceInfo::default(); MAX_DEVICES];
        let pci_count = pci_devices(&mut pci).unwrap_or(0).min(MAX_DEVICES);
        let mut usb = [UsbDevice::default(); MAX_DEVICES];
        let usb_count = usb_devices(&mut usb).min(MAX_DEVICES);
        Self {
            pci,
            pci_count,
            usb,
            usb_count,
        }
    }

    pub fn pci_slice(&self) -> &[PciDeviceInfo] {
        &self.pci[..self.pci_count]
    }

    pub fn usb_slice(&self) -> &[UsbDevice] {
        &self.usb[..self.usb_count]
    }

    /// Returns a short label (e.g. `"PCI 1234:11e8"` or `"USB 0bda:8812"`) if `entry` matches any
    /// device present on this computer.
    pub fn match_entry(&self, entry: &CatalogEntry) -> Option<Text<24>> {
        for dev in self.pci_slice() {
            let class = (dev.class >> 16) as u8;
            let subclass = (dev.class >> 8) as u8;
            if entry.matches_pci(dev.vendor, dev.product, class, subclass) {
                let mut label = Text::default();
                let _ = write!(label, "PCI {:04x}:{:04x}", dev.vendor, dev.product);
                return Some(label);
            }
        }
        for dev in self.usb_slice() {
            if entry.matches_usb(dev.vendor, dev.product, dev.class) {
                let mut label = Text::default();
                let _ = write!(label, "USB {:04x}:{:04x}", dev.vendor, dev.product);
                return Some(label);
            }
        }
        None
    }
}

/// Owned copy of one catalog entry enriched with hardware match and installation state.
#[derive(Clone)]
#[allow(dead_code, reason = "metadata fields kept for UI details and CLI")]
pub struct DriverItem {
    pub id: Text<48>,
    pub name: Text<64>,
    pub category: Category,
    pub vendor: Text<32>,
    pub version: Text<24>,
    pub description: Text<96>,
    pub package: Text<48>,
    pub dkex: Text<48>,
    pub url: Text<220>,
    pub sha256: Text<64>,
    pub size: u64,
    pub licence: Text<48>,
    pub matched_device: Option<Text<24>>,
    pub installed_version: Option<Text<32>>,
}

impl DriverItem {
    pub fn is_installed(&self) -> bool {
        self.installed_version.is_some()
    }

    pub fn has_update(&self) -> bool {
        self.installed_version
            .as_ref()
            .is_some_and(|cur| !self.version.is_empty() && **cur != *self.version)
    }
}

/// One installed `.dkex` bundle discovered in `/system/Library/Extensions/`.
#[derive(Clone)]
pub struct InstalledDriver {
    pub dkex_name: Text<48>,
    pub description: Text<96>,
    pub match_spec: Text<48>,
    pub package_name: Option<Text<48>>,
    pub version: Option<Text<32>>,
    pub active: bool,
}

/// Callback receiving human-readable progress messages and percentage `0..=100`.
pub trait ProgressSink {
    fn update(&mut self, status: &str, percent: usize);
}

/// Resolves the catalog URL: explicit override, then `/user/config/drivers-url` /
/// `/system/etc/drivers-url`, otherwise [`DEFAULT_CATALOG_URL`].
/// Returns `(url, is_custom)`.
pub fn catalog_url(explicit: Option<&str>) -> (Text<220>, bool) {
    if let Some(url) = explicit
        && (url.starts_with("http://") || url.starts_with("https://"))
    {
        return (Text::from(url), true);
    }
    for path in URL_FILES {
        if let Ok(data) = fs::read(path)
            && let Ok(text) = core::str::from_utf8(&data)
            && let Some(line) = text.lines().next().map(str::trim)
            && (line.starts_with("http://") || line.starts_with("https://"))
        {
            return (Text::from(line), true);
        }
    }
    (Text::from(DEFAULT_CATALOG_URL), false)
}

struct MemorySink {
    shm: Shm,
    len: usize,
}

impl https::Sink for MemorySink {
    fn begin(&mut self, length: Option<usize>) -> Result<(), isize> {
        if length.is_some_and(|n| n > self.shm.len()) {
            return Err(errno::EINVAL);
        }
        self.len = 0;
        Ok(())
    }

    fn save(&mut self, data: &[u8]) -> Result<(), isize> {
        if self.len + data.len() > self.shm.len() {
            return Err(errno::EINVAL);
        }
        self.shm[self.len..self.len + data.len()].copy_from_slice(data);
        self.len += data.len();
        Ok(())
    }
}

/// Downloads a small text resource (up to [`MAX_CATALOG_BYTES`]) over HTTP or HTTPS.
fn download_text(url: &str) -> Result<(Shm, usize), &'static str> {
    let shm = Shm::new(MAX_CATALOG_BYTES).map_err(|_| tr("Out of memory.", "Brak pamięci."))?;
    let mut sink = MemorySink { shm, len: 0 };
    if url.starts_with("https://") {
        let options = https::Options {
            check: https::clock_known(),
            roots: https::ROOTS,
        };
        let mut moved = |_: &str, _: bool| {};
        match https::fetch(url, options, &mut sink, &mut moved) {
            Ok(_) => Ok((sink.shm, sink.len)),
            Err(https::Failure::Status(404)) => Err(tr(
                "Driver catalog not found on server (404).",
                "Nie znaleziono katalogu sterowników na serwerze (404).",
            )),
            Err(https::Failure::NoRoots) => Err(tr(
                "Missing root certificates (/system/config/roots.der).",
                "Brak certyfikatów głównych (/system/config/roots.der).",
            )),
            Err(_) => Err(tr(
                "Could not download driver catalog. Check your network.",
                "Nie udało się pobrać katalogu sterowników. Sprawdź sieć.",
            )),
        }
    } else if url.starts_with("http://") {
        let res = net::http_get(url, |_, part| https::Sink::save(&mut sink, part));
        match res {
            Ok(_) => Ok((sink.shm, sink.len)),
            Err(_) => Err(tr(
                "Could not download driver catalog over HTTP.",
                "Nie udało się pobrać katalogu sterowników przez HTTP.",
            )),
        }
    } else {
        Err(tr(
            "Unsupported catalog URL (use https:// or http://).",
            "Nieobsługiwany adres katalogu (użyj https:// lub http://).",
        ))
    }
}

/// Loads, verifies and parses the driver catalog, matching entries against `hardware`.
pub fn load_catalog(
    explicit_url: Option<&str>,
    hardware: &Hardware,
    out: &mut [Option<DriverItem>; MAX_ENTRIES],
) -> Result<(usize, CatalogTrust), &'static str> {
    for slot in out.iter_mut() {
        *slot = None;
    }
    let (url, is_custom) = catalog_url(explicit_url);
    let (buf, len) = download_text(&url)?;
    let text = core::str::from_utf8(&buf[..len]).map_err(|_| {
        tr(
            "Catalog is not valid UTF-8 text.",
            "Katalog nie jest poprawnym tekstem UTF-8.",
        )
    })?;

    let own_keys = fs::read(OWN_KEYS).ok();
    let own_str = own_keys
        .as_deref()
        .and_then(|b| core::str::from_utf8(b).ok())
        .unwrap_or("");
    let own = Own(own_str);

    let trust = match signed::author(Kind::Catalog, text, own) {
        Author::System => CatalogTrust::System,
        Author::Own(_) => CatalogTrust::Developer,
        Author::Forged => {
            return Err(tr(
                "Driver catalog signature is invalid (file modified).",
                "Podpis katalogu sterowników jest nieprawidłowy (plik zmodyfikowany).",
            ));
        }
        Author::Nobody | Author::Unknown(_) => {
            if is_custom && own.developer() {
                CatalogTrust::UnsignedDev
            } else {
                return Err(tr(
                    "Driver catalog is not signed by a trusted key.",
                    "Katalog sterowników nie jest podpisany zaufanym kluczem.",
                ));
            }
        }
    };

    let mut count = 0;
    for entry in drivers::parse_catalog(text) {
        if count >= MAX_ENTRIES {
            break;
        }
        if !entry.supports_arch(install::ARCH) || entry.url.is_empty() {
            continue;
        }
        let pkg_name = if entry.package.is_empty() {
            entry.id
        } else {
            entry.package
        };
        let installed_version = install::installed_version(pkg_name).or_else(|| {
            if !entry.dkex.is_empty() && dkex_exists(entry.dkex) {
                Some(Text::from("?"))
            } else {
                None
            }
        });
        out[count] = Some(DriverItem {
            id: Text::from(entry.id),
            name: Text::from(entry.name),
            category: entry.category,
            vendor: Text::from(entry.vendor),
            version: Text::from(entry.version),
            description: Text::from(entry.description),
            package: Text::from(pkg_name),
            dkex: Text::from(entry.dkex),
            url: Text::from(entry.url),
            sha256: Text::from(entry.sha256),
            size: entry.size,
            licence: Text::from(entry.licence),
            matched_device: hardware.match_entry(&entry),
            installed_version,
        });
        count += 1;
    }
    Ok((count, trust))
}

fn dkex_exists(dkex: &str) -> bool {
    let mut path = Text::<128>::default();
    let _ = write!(path, "{EXTENSIONS}{dkex}.dkex/Info");
    fs::stat(&path).is_ok()
}

/// Scans `/system/Library/Extensions/` and `/user/packages/` for installed `.dkex` drivers.
pub fn scan_installed(
    hardware: &Hardware,
    out: &mut [Option<InstalledDriver>; MAX_INSTALLED],
) -> usize {
    for slot in out.iter_mut() {
        *slot = None;
    }
    let Ok(entries) = fs::list("/system/Library/Extensions") else {
        return 0;
    };
    let Ok(listing) = core::str::from_utf8(&entries) else {
        return 0;
    };
    let mut count = 0;
    for line in listing.lines() {
        if count >= MAX_INSTALLED {
            break;
        }
        let name = line.trim().trim_end_matches('/');
        let Some(stem) = name.strip_suffix(".dkex") else {
            continue;
        };
        let mut info_path = Text::<128>::default();
        let _ = write!(info_path, "{EXTENSIONS}{name}/Info");
        let info_data = fs::read(&info_path).ok();
        let info_str = info_data
            .as_deref()
            .and_then(|b| core::str::from_utf8(b).ok())
            .unwrap_or("");
        let mut description = Text::<96>::default();
        let mut match_spec = Text::<48>::default();
        for line in info_str.lines() {
            if let Some((k, v)) = line.split_once('=') {
                match k.trim() {
                    "description" => description = Text::from(v.trim()),
                    "match" => match_spec = Text::from(v.trim()),
                    _ => {}
                }
            }
        }
        let active = !match_spec.is_empty()
            && hardware.pci_slice().iter().any(|dev| {
                let class = (dev.class >> 16) as u8;
                let subclass = (dev.class >> 8) as u8;
                dev.owner != 0
                    && match_pci_info_line(&match_spec, dev.vendor, dev.product, class, subclass)
            });
        let (package_name, version) = find_package_for_dkex(name);
        out[count] = Some(InstalledDriver {
            dkex_name: Text::from(stem),
            description,
            match_spec,
            package_name,
            version,
            active,
        });
        count += 1;
    }
    count
}

fn match_pci_info_line(spec: &str, vendor: u16, device: u16, class: u8, subclass: u8) -> bool {
    // `.dkex/Info` uses `match=1234:11e8` or `match=class:0280` without `pci:` prefix.
    if let Some(cls) = spec.strip_prefix("class:") {
        let mut prefixed = Text::<32>::default();
        let _ = write!(prefixed, "pci:class:{cls}");
        return drivers::matches_pci(&prefixed, vendor, device, class, subclass);
    }
    let mut prefixed = Text::<32>::default();
    let _ = write!(prefixed, "pci:{spec}");
    drivers::matches_pci(&prefixed, vendor, device, class, subclass)
}

fn find_package_for_dkex(dkex_dir: &str) -> (Option<Text<48>>, Option<Text<32>>) {
    let Ok(records) = fs::list(RECORDS) else {
        return (None, None);
    };
    let Ok(listing) = core::str::from_utf8(&records) else {
        return (None, None);
    };
    let mut needle = Text::<96>::default();
    let _ = write!(needle, "{EXTENSIONS}{dkex_dir}/");
    for rec in listing.lines() {
        let Some(pkg) = rec.trim().strip_suffix(".list") else {
            continue;
        };
        let path = install::record_path(pkg);
        let Ok(data) = fs::read(&path) else {
            continue;
        };
        let Ok(text) = core::str::from_utf8(&data) else {
            continue;
        };
        if text.contains(&*needle) {
            let ver = install::manifest_value(&data, "version");
            let ver = if ver.is_empty() { "?" } else { ver };
            return (Some(Text::from(pkg)), Some(Text::from(ver)));
        }
    }
    (None, None)
}

struct FileSink<'a> {
    file: Option<NewFile>,
    hasher: Sha256,
    total: u64,
    done: u64,
    sink: &'a mut dyn ProgressSink,
}

impl https::Sink for FileSink<'_> {
    fn begin(&mut self, length: Option<usize>) -> Result<(), isize> {
        if let Some(n) = length {
            self.total = n as u64;
        }
        let size = (self.total > 0).then_some(self.total);
        self.file = Some(NewFile::new(CACHE_FILE, size)?);
        self.done = 0;
        self.sink.update(
            tr(
                "Downloading driver package…",
                "Pobieranie paczki sterownika…",
            ),
            5,
        );
        Ok(())
    }

    fn save(&mut self, data: &[u8]) -> Result<(), isize> {
        if self.file.is_none() {
            self.file = Some(NewFile::new(CACHE_FILE, None)?);
        }
        if let Some(file) = self.file.as_mut() {
            file.write(data)?;
        }
        self.hasher.update(data);
        self.done += data.len() as u64;
        let pct = (self.done.min(self.total) * 65)
            .checked_div(self.total)
            .map_or(35, |n| 5 + n as usize);
        self.sink.update(
            tr(
                "Downloading driver package…",
                "Pobieranie paczki sterownika…",
            ),
            pct,
        );
        Ok(())
    }
}

/// Downloads, verifies (SHA-256 + Guardian Ed25519 signature) and installs `item`.
pub fn install_driver(item: &DriverItem, sink: &mut dyn ProgressSink) -> Result<(), &'static str> {
    if !install::is_admin() {
        return Err(tr(
            "Only an administrator can install system drivers.",
            "Tylko administrator może instalować sterowniki systemowe.",
        ));
    }
    let _ = fs::make_dir(CACHE_DIR);
    let _ = fs::remove(CACHE_FILE);

    sink.update(tr("Connecting…", "Łączenie…"), 2);
    let mut dl = FileSink {
        file: None,
        hasher: Sha256::new(),
        total: item.size,
        done: 0,
        sink,
    };

    let url = &*item.url;
    let dl_ok = if url.starts_with("https://") {
        let options = https::Options {
            check: https::clock_known(),
            roots: https::ROOTS,
        };
        let mut moved = |_: &str, _: bool| {};
        https::fetch(url, options, &mut dl, &mut moved).is_ok()
    } else if url.starts_with("http://") {
        let mut started = false;
        net::http_get(url, |length, part| {
            if !core::mem::replace(&mut started, true) {
                https::Sink::begin(&mut dl, length)?;
            }
            https::Sink::save(&mut dl, part)
        })
        .is_ok()
    } else {
        false
    };

    if !dl_ok {
        drop(dl.file.take());
        let _ = fs::remove(CACHE_FILE);
        return Err(tr(
            "Download failed. Check your network connection.",
            "Pobieranie nie powiodło się. Sprawdź połączenie sieciowe.",
        ));
    }
    if let Some(file) = dl.file.take()
        && file.finish().is_err()
    {
        let _ = fs::remove(CACHE_FILE);
        return Err(tr(
            "Could not save downloaded package (disk full?).",
            "Nie udało się zapisać pobranej paczki (brak miejsca?).",
        ));
    }
    let digest = dl.hasher.finish();
    let sink = dl.sink;

    sink.update(
        tr(
            "Verifying checksum and signature…",
            "Weryfikacja sumy i podpisu…",
        ),
        72,
    );
    if !item.sha256.is_empty() {
        let Some(expected) = sha256::parse_hex::<32>(&item.sha256) else {
            let _ = fs::remove(CACHE_FILE);
            return Err(tr(
                "Invalid SHA-256 checksum in catalog.",
                "Nieprawidłowa suma SHA-256 w katalogu.",
            ));
        };
        if digest != expected {
            let _ = fs::remove(CACHE_FILE);
            return Err(tr(
                "Downloaded file checksum does not match catalog.",
                "Suma kontrolna pobranego pliku nie zgadza się z katalogiem.",
            ));
        }
    }

    let head = match install::read_head(CACHE_FILE) {
        Ok(Ok(head)) => head,
        _ => {
            let _ = fs::remove(CACHE_FILE);
            return Err(tr(
                "Downloaded file is not a valid .hspkg package.",
                "Pobrany plik nie jest poprawną paczką .hspkg.",
            ));
        }
    };
    let package = match Package::open(&head.0, head.1) {
        Ok(p) => p,
        Err(_) => {
            let _ = fs::remove(CACHE_FILE);
            return Err(tr(
                "Package header is damaged.",
                "Nagłówek paczki jest uszkodzony.",
            ));
        }
    };
    if let Err(err) = package.check_layout(install::ARCH) {
        let _ = fs::remove(CACHE_FILE);
        return Err(install::refusal(&package, err));
    }

    let own_keys = fs::read(OWN_KEYS).ok();
    let own_str = own_keys
        .as_deref()
        .and_then(|b| core::str::from_utf8(b).ok())
        .unwrap_or("");
    let author = install::author(&package, own_str);
    if !author.is_trusted() {
        let _ = fs::remove(CACHE_FILE);
        return Err(tr(
            "Driver package is not signed by a trusted key.",
            "Paczka sterownika nie jest podpisana zaufanym kluczem.",
        ));
    }

    let mut verified_bytes = 0usize;
    let total_cost = install::cost(&package).max(1);
    let mut sum_cb = |n: usize| {
        verified_bytes += n;
        let pct = 72 + (verified_bytes.min(total_cost) * 13) / total_cost;
        sink.update(
            tr("Verifying package files…", "Sprawdzanie plików paczki…"),
            pct,
        );
    };
    match install::check_sums(CACHE_FILE, &package, &mut sum_cb) {
        Ok(Ok(())) => {}
        _ => {
            let _ = fs::remove(CACHE_FILE);
            return Err(tr(
                "A file inside the package failed checksum verification.",
                "Plik wewnątrz paczki nie przeszedł weryfikacji sumy kontrolnej.",
            ));
        }
    }

    let mut installed_bytes = 0usize;
    let mut inst_cb = |n: usize| {
        installed_bytes += n;
        let pct = 85 + (installed_bytes.min(total_cost) * 15) / total_cost;
        sink.update(tr("Installing driver…", "Instalowanie sterownika…"), pct);
    };
    let result = install::install(CACHE_FILE, &package, &mut inst_cb);
    let _ = fs::remove(CACHE_FILE);
    match result {
        Ok(()) => {
            sink.update(
                tr(
                    "Driver installed. Restart to load it.",
                    "Sterownik zainstalowany. Uruchom ponownie.",
                ),
                100,
            );
            Ok(())
        }
        Err(_) => Err(tr(
            "Could not install driver files.",
            "Nie udało się zainstalować plików sterownika.",
        )),
    }
}

/// Removes an installed driver package by its `.list` record name in `/user/packages/`.
pub fn remove_driver(package_name: &str) -> Result<(), &'static str> {
    if !install::is_admin() {
        return Err(tr(
            "Only an administrator can remove system drivers.",
            "Tylko administrator może usuwać sterowniki systemowe.",
        ));
    }
    let record = install::record_path(package_name);
    let data = fs::read(&record).map_err(|_| {
        tr(
            "Driver package record not found.",
            "Nie znaleziono wpisu paczki sterownika.",
        )
    })?;
    let manifest = core::str::from_utf8(&data)
        .map_err(|_| tr("Package record is damaged.", "Wpis paczki jest uszkodzony."))?;

    let folder = |path: &str| path.rfind('/').unwrap_or(0);
    let mut batch = Batch::new().map_err(|_| tr("Out of memory.", "Brak pamięci."))?;
    let mut last = "";
    for entry in package::files(manifest).flatten() {
        let path = entry.path;
        if last[..folder(last)] != path[..folder(path)] {
            let _ = install::remove_parents(&mut batch, last);
        }
        if package::allowed(path) {
            let _ = batch.remove(path);
            last = path;
        }
    }
    let _ = install::remove_parents(&mut batch, last);
    for dir in package::values(manifest, "folder") {
        let _ = install::remove_file(&mut batch, dir);
    }
    batch.finish().map_err(|_| {
        tr(
            "Some driver files could not be removed.",
            "Nie udało się usunąć części plików sterownika.",
        )
    })?;
    let _ = fs::remove(&record);
    Ok(())
}
