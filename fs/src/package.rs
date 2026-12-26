//! Packages (`.hspkg`): programs, sound themes and fonts that the user adds and removes as one.
//!
//! A package is the 8 bytes of [`MAGIC`], the length of the manifest (`u32`, little endian), the
//! manifest and then the files, one after another. The manifest is UTF-8 with one `key=value`
//! per line:
//!
//! ```text
//! name=hello-c            letters, digits, '-', '_' and '.', at most 40
//! version=1.0.0
//! author=Someone
//! arch=any                any, x86 or x86_64
//! description=Says hello
//! needs=other-package     any number of these lines
//! permissions=network     any number of these lines; shown before installing
//! folder=<path>           any number of these lines, for folders that would be empty
//! state=<path>            see [`Kept`]
//! kept=<path>             any number of these lines, a file, or a folder with `/` at the end
//! file=<size> <sha256> <path>   one line per file, in the order of the contents
//! ```
//!
//! Files may only go below [`PLACES`], so a package changes the system only by adding drivers and
//! programs for the command line (`/system/bin`, with their settings in `/system/etc`). `tools/hspkg.py`
//! makes packages; the Packages program installs them and keeps the manifest in [`RECORDS`].

use crate::sha256;

pub const MAGIC: &[u8; 8] = b"HSPKG\0\x01\0";
/// Folders that packages may fill. Drivers ([`EXTENSIONS`]) get the hardware, so the Packages
/// program asks twice before it installs one.
pub const PLACES: [&str; 9] = [
    "/user/apps/",
    "/user/sounds/",
    "/user/Fonts/",
    "/user/tray/",
    LINUX,
    "/system/Library/Extensions/",
    "/system/bin/",
    "/system/etc/",
    "/system/tray/",
];
/// The files that programs made for Linux see (`lin-compat`). Only administrators change them.
pub const LINUX: &str = "/user/linux/";
/// Drivers from disk: `<Name>.dkex/Info` and `<Name>.dkex/exec`, started by `init`.
pub const EXTENSIONS: &str = "/system/Library/Extensions/";
/// `<name>.list` there is the manifest of each installed package.
pub const RECORDS: &str = "/user/packages";
/// 64 before 0.7.157, 512 before 0.7.159. A small Linux system has 3000.
const MOST_FILES: usize = 16384;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not a package, or a newer kind of package.
    NotPackage,
    /// The package ends too soon or its manifest is not text.
    Damaged,
    /// A line of the manifest that must be there is missing or wrong; its key.
    Manifest(&'static str),
    /// The package is for another processor.
    WrongArch,
    /// A file would go outside [`PLACES`]; its number.
    Place(usize),
    /// The contents of a file differ from its SHA-256 digest; its number.
    Sum(usize),
}

impl Error {
    /// English and Polish.
    pub fn describe(self) -> (&'static str, &'static str) {
        match self {
            Self::NotPackage => ("This is not a package.", "To nie jest paczka."),
            Self::Damaged => ("The package is damaged.", "Paczka jest uszkodzona."),
            Self::Manifest(_) => (
                "The description of the package is wrong.",
                "Opis paczki jest błędny.",
            ),
            Self::WrongArch => (
                "The package is for another processor.",
                "Paczka jest dla innego procesora.",
            ),
            Self::Place(_) => (
                "The package wants to change the system. It cannot be installed.",
                "Paczka chce zmienić system. Nie można jej zainstalować.",
            ),
            Self::Sum(_) => (
                "A file in the package is damaged (wrong SHA-256).",
                "Plik w paczce jest uszkodzony (zły SHA-256).",
            ),
        }
    }
}

/// One file of a package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry<'a> {
    pub size: usize,
    pub sum: [u8; 32],
    pub path: &'a str,
}

pub struct Package<'a> {
    pub manifest: &'a str,
    /// As much of the contents as was given: all of them after [`Package::parse`].
    contents: &'a [u8],
    /// Where the contents start in the package, and how many bytes they have.
    start: usize,
    len: usize,
}

/// Bytes in front of the manifest.
pub const HEAD: usize = 12;
/// Larger manifests are refused.
pub const MOST_MANIFEST: usize = 2 * 1024 * 1024;

impl<'a> Package<'a> {
    /// Reads the header and the manifest. [`Package::check`] tells whether it can be installed.
    pub fn parse(data: &'a [u8]) -> Result<Self, Error> {
        Self::open(data, data.len())
    }

    /// How many bytes [`Package::open`] needs, from the first [`HEAD`] bytes of a package.
    pub fn head_len(head: &[u8]) -> Result<usize, Error> {
        if head.len() < HEAD || &head[..8] != MAGIC {
            return Err(Error::NotPackage);
        }
        let len = u32::from_le_bytes([head[8], head[9], head[10], head[11]]) as usize;
        if len > MOST_MANIFEST {
            return Err(Error::Damaged);
        }
        Ok(HEAD + len)
    }

    /// Like [`Package::parse`] for a package of `size` bytes of which only the beginning, up to
    /// [`Package::head_len`], is in memory. [`Package::check_layout`] checks all but the digests,
    /// [`Package::place`] tells where the files are.
    pub fn open(data: &'a [u8], size: usize) -> Result<Self, Error> {
        let start = Self::head_len(data)?;
        let manifest = data.get(HEAD..start).ok_or(Error::Damaged)?;
        let manifest = core::str::from_utf8(manifest).map_err(|_| Error::Damaged)?;
        Ok(Self {
            manifest,
            contents: &data[start..],
            start,
            len: size.checked_sub(start).ok_or(Error::Damaged)?,
        })
    }

    pub fn get(&self, key: &str) -> Option<&'a str> {
        self.manifest.lines().find_map(|line| {
            let (k, value) = line.split_once('=')?;
            (k.trim() == key).then(|| value.trim())
        })
    }

    pub fn values(&self, key: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        values(self.manifest, key)
    }

    pub fn name(&self) -> &'a str {
        self.get("name").unwrap_or("")
    }

    /// The files in order, with where their contents start.
    pub fn files(&self) -> impl Iterator<Item = Result<Entry<'a>, Error>> + 'a {
        files(self.manifest)
    }

    /// The files that can be read, each with where its contents start in the package.
    pub fn placed(&self) -> impl Iterator<Item = (usize, Entry<'a>)> + 'a {
        self.files().flatten().scan(self.start, |place, entry| {
            let start = *place;
            *place = start.checked_add(entry.size)?;
            Some((start, entry))
        })
    }

    pub fn total_size(&self) -> usize {
        self.files().flatten().map(|entry| entry.size).sum()
    }

    /// Checks everything before anything is written: the manifest, the processor (`x86` or
    /// `x86_64`), the places of the files and their digests.
    pub fn check(&self, arch: &str) -> Result<(), Error> {
        self.check_layout(arch)?;
        self.check_sums()
    }

    /// The same for the package of a system update, which may replace everything below `/system/`.
    /// Only the Update program takes it, after it has checked the digest of the whole package.
    pub fn check_system(&self, arch: &str) -> Result<(), Error> {
        self.check_all(arch, |path| safe(path, "/system/"))?;
        self.check_sums()
    }

    fn check_sums(&self) -> Result<(), Error> {
        for (number, (place, entry)) in self.placed().enumerate() {
            let data = self.contents.get(place - self.start..);
            let data = data.and_then(|data| data.get(..entry.size));
            if sha256::digest(data.ok_or(Error::Damaged)?) != entry.sum {
                return Err(Error::Sum(number));
            }
        }
        Ok(())
    }

    /// [`Package::check`] without the digests of the files.
    pub fn check_layout(&self, arch: &str) -> Result<(), Error> {
        self.check_all(arch, allowed)
    }

    fn check_all(&self, arch: &str, allowed: fn(&str) -> bool) -> Result<(), Error> {
        if !valid_name(self.name()) {
            return Err(Error::Manifest("name"));
        }
        if self.get("version").is_none_or(str::is_empty) {
            return Err(Error::Manifest("version"));
        }
        match self.get("arch").unwrap_or("any") {
            "any" => {}
            wanted if wanted == arch => {}
            "x86" if arch == "x86_64" => {}
            "x86" | "x86_64" => return Err(Error::WrongArch),
            _ => return Err(Error::Manifest("arch")),
        }
        if self.values("needs").any(|need| !valid_name(need)) {
            return Err(Error::Manifest("needs"));
        }
        if self.values("folder").any(|folder| !allowed(folder)) {
            return Err(Error::Manifest("folder"));
        }
        if self.values("kept").count() > MOST_KEPT {
            return Err(Error::Manifest("kept"));
        }
        let mut offset = 0;
        let mut count = 0;
        // Many files are sorted by their paths, so that this does not take long.
        let mut last = "";
        let mut sorted = true;
        for (number, entry) in self.files().enumerate() {
            let entry = entry?;
            if !allowed(entry.path) {
                return Err(Error::Place(number));
            }
            // Two files with one path would leave a half-written package behind.
            sorted &= entry.path > last;
            last = entry.path;
            let mut before = self.files().take(number).flatten();
            if !sorted && (number > 512 || before.any(|e| e.path == entry.path)) {
                return Err(Error::Manifest("file"));
            }
            offset = entry
                .size
                .checked_add(offset)
                .filter(|end| *end <= self.len)
                .ok_or(Error::Damaged)?;
            count += 1;
        }
        if count == 0 || count > MOST_FILES {
            return Err(Error::Manifest("file"));
        }
        if offset != self.len {
            return Err(Error::Damaged);
        }
        Ok(())
    }

    /// Where file number `number` starts in the package, after [`Package::check_layout`].
    pub fn place(&self, number: usize) -> usize {
        self.placed()
            .nth(number)
            .map_or(self.start, |(place, _)| place)
    }

    /// The contents of file number `number`, after [`Package::check`].
    pub fn content(&self, number: usize) -> Option<&'a [u8]> {
        let entry = self.files().nth(number)?.ok()?;
        let offset = self.place(number) - self.start;
        self.contents.get(offset..offset.checked_add(entry.size)?)
    }
}

const MOST_KEPT: usize = 192;

/// What a newer version of a package leaves as it is. A package may bring a whole system that
/// installs its own programs, as Debian does with `apt`. Its file `state=` lists them, so once that
/// has changed, the `kept=` files of the package belong to that system.
pub struct Kept<'a> {
    list: [&'a str; MOST_KEPT],
    len: usize,
}

impl<'a> Kept<'a> {
    /// `state` is the digest of the file `state=` as it is now.
    pub fn new(package: &Package<'a>, installed: &str, state: Option<[u8; 32]>) -> Self {
        let mut kept = Self {
            list: [""; _],
            len: 0,
        };
        let path = package.get("state");
        let before = files(installed)
            .flatten()
            .find(|entry| Some(entry.path) == path);
        if before.is_some_and(|before| state.is_some_and(|now| now != before.sum)) {
            for (place, path) in kept.list.iter_mut().zip(package.values("kept")) {
                *place = path;
                kept.len += 1;
            }
        }
        kept
    }

    pub fn contains(&self, path: &str) -> bool {
        self.list[..self.len].iter().any(|kept| {
            let rest = path.strip_prefix(kept);
            rest.is_some_and(|rest| rest.is_empty() || kept.ends_with('/'))
        })
    }
}

/// The values of all lines with `key`.
pub fn values<'a>(manifest: &'a str, key: &'a str) -> impl Iterator<Item = &'a str> + 'a {
    manifest.lines().filter_map(move |line| {
        let (k, value) = line.split_once('=')?;
        (k.trim() == key).then(|| value.trim())
    })
}

/// The `file=` lines of a manifest, also of an installed one in [`RECORDS`].
pub fn files<'a>(manifest: &'a str) -> impl Iterator<Item = Result<Entry<'a>, Error>> + 'a {
    values(manifest, "file").map(|line| {
        let mut parts = line.splitn(3, ' ');
        let size = parts.next().and_then(|s| s.parse().ok());
        let sum = parts.next().and_then(sha256::parse_hex);
        let path = parts.next().map(str::trim);
        match (size, sum, path) {
            (Some(size), Some(sum), Some(path)) => Ok(Entry { size, sum, path }),
            _ => Err(Error::Manifest("file")),
        }
    })
}

pub fn valid_name(name: &str) -> bool {
    (1..=40).contains(&name.len())
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

impl Package<'_> {
    /// Whether it puts a driver into [`EXTENSIONS`].
    pub fn has_driver(&self) -> bool {
        self.files()
            .flatten()
            .any(|file| file.path.starts_with(EXTENSIONS))
    }
}

/// Whether a package may write `path`: below [`PLACES`], without `..` or empty parts.
pub fn allowed(path: &str) -> bool {
    PLACES.iter().any(|place| safe(path, place))
}

/// Whether `path` is below `place`, without `..` or empty parts.
fn safe(path: &str, place: &str) -> bool {
    let Some(rest) = path.strip_prefix(place) else {
        return false;
    };
    path.len() <= 200
        && !rest.is_empty()
        && rest.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part.chars().all(|c| !c.is_control() && c != '\\')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_updates_replace_programs_of_the_system() {
        let head = "name=hollow-star-apps\nversion=1.0\narch=x86\n";
        let raw = pack(head, &[("/system/apps/Files.hsapp/exec", b"new")]);
        let package = Package::parse(&raw).unwrap();
        assert_eq!(package.check("x86"), Err(Error::Place(0)));
        assert_eq!(package.check_system("x86"), Ok(()));
        for path in ["/user/x", "/system/../user/x", "/system/", "/system//x"] {
            let raw = pack(head, &[(path, b"new")]);
            let package = Package::parse(&raw).unwrap();
            assert_eq!(package.check_system("x86"), Err(Error::Place(0)), "{path}");
        }
        let mut damaged = pack(head, &[("/system/apps/a", b"new")]);
        *damaged.last_mut().unwrap() ^= 1;
        let package = Package::parse(&damaged).unwrap();
        assert_eq!(package.check_system("x86"), Err(Error::Sum(0)));
    }

    fn hex(bytes: [u8; 32]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    /// Like `tools/hspkg.py pack`.
    fn pack(head: &str, files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut manifest = head.to_string();
        for (path, data) in files {
            let sum = hex(sha256::digest(data));
            manifest += &format!("file={} {sum} {path}\n", data.len());
        }
        let mut out = MAGIC.to_vec();
        out.extend((manifest.len() as u32).to_le_bytes());
        out.extend(manifest.as_bytes());
        for (_, data) in files {
            out.extend(*data);
        }
        out
    }

    #[test]
    fn keeps_what_another_system_takes_care_of() {
        const STATE: &str = "/user/linux/var/status";
        let head = format!(
            "name=l\nversion=2\nstate={STATE}\nkept=/user/linux/var/\nkept=/user/linux/etc/passwd\n"
        );
        let new = pack(&head, &[(STATE, b"new")]);
        let new = Package::parse(&new).unwrap();
        assert_eq!(new.check("x86_64"), Ok(()));
        let old = pack("name=l\nversion=1\n", &[(STATE, b"old")]);
        let old = Package::parse(&old).unwrap().manifest;
        let contains = |installed, state: &[u8], path| {
            Kept::new(&new, installed, Some(sha256::digest(state))).contains(path)
        };
        for path in [STATE, "/user/linux/etc/passwd"] {
            assert!(contains(old, b"with more programs", path));
            // Nothing was installed there, or the package itself was not.
            assert!(!contains(old, b"old", path));
            assert!(!contains("", b"with more programs", path));
            assert!(!Kept::new(&new, old, None).contains(path));
        }
        for path in [
            "/user/linux/usr/a",
            "/user/linux/etc/passwd-",
            "/user/linux/var",
        ] {
            assert!(!contains(old, b"with more programs", path));
        }
        let many = "name=l\nversion=2\n".to_string() + &"kept=/user/linux/a\n".repeat(200);
        let many = pack(&many, &[(STATE, b"new")]);
        let refused = Package::parse(&many).unwrap().check("x86_64");
        assert_eq!(refused, Err(Error::Manifest("kept")));
    }

    const HEAD: &str = "name=hello\nversion=1.0\narch=any\nneeds=base\npermissions=network\n";

    #[test]
    fn reads_and_checks_a_package() {
        let data = pack(
            HEAD,
            &[
                ("/user/apps/Hello.hsapp", b"program"),
                ("/user/Fonts/a.ttf", b""),
                ("/user/sounds/x.stheme", b"sounds"),
            ],
        );
        let package = Package::parse(&data).unwrap();
        assert_eq!(package.check("x86_64"), Ok(()));
        assert_eq!(package.name(), "hello");
        assert_eq!(package.values("needs").collect::<Vec<_>>(), ["base"]);
        assert_eq!(package.total_size(), 13);
        assert_eq!(package.content(0), Some(&b"program"[..]));
        assert_eq!(package.content(1), Some(&b""[..]));
        assert_eq!(package.content(2), Some(&b"sounds"[..]));
        assert_eq!(package.content(3), None);
    }

    #[test]
    fn takes_a_linux_system() {
        let paths: Vec<String> = (0..3000).map(|i| format!("/user/linux/f{i:04}")).collect();
        let mut files: Vec<(&str, &[u8])> = paths.iter().map(|p| (p.as_str(), &b"x"[..])).collect();
        let head = format!("{HEAD}folder=/user/linux/home\n");
        let data = pack(&head, &files);
        let package = Package::parse(&data).unwrap();
        assert_eq!(package.check("x86_64"), Ok(()));
        let places: Vec<usize> = package.placed().map(|(place, _)| place).collect();
        assert_eq!((places[0], places[2999]), (package.start, data.len() - 1));
        files[2999].0 = &paths[0];
        let data = pack(&head, &files);
        let package = Package::parse(&data).unwrap();
        assert_eq!(package.check("x86_64"), Err(Error::Manifest("file")));
        let data = pack(&format!("{HEAD}folder=/system/x\n"), &files[..1]);
        let package = Package::parse(&data).unwrap();
        assert_eq!(package.check("x86_64"), Err(Error::Manifest("folder")));
    }

    #[test]
    fn opens_a_package_from_its_beginning() {
        let data = pack(
            HEAD,
            &[("/user/apps/A", b"abc"), ("/user/apps/B", b"defgh")],
        );
        let head = Package::head_len(&data[..super::HEAD]).unwrap();
        let package = Package::open(&data[..head], data.len()).unwrap();
        assert_eq!(package.check_layout("x86"), Ok(()));
        assert_eq!(&data[package.place(1)..][..5], b"defgh");
        // The contents are not in memory.
        assert_eq!(package.check("x86"), Err(Error::Damaged));

        let short = Package::open(&data[..head], data.len() - 1).unwrap();
        assert_eq!(short.check_layout("x86"), Err(Error::Damaged));
        let long = Package::open(&data[..head], data.len() + 1).unwrap();
        assert_eq!(long.check_layout("x86"), Err(Error::Damaged));
        let mut huge = data[..super::HEAD].to_vec();
        huge[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(Package::head_len(&huge), Err(Error::Damaged));
    }

    #[test]
    fn refuses_bad_packages() {
        let good = pack(HEAD, &[("/user/apps/A.hsapp", b"abc")]);
        assert!(matches!(Package::parse(b"HSPKG"), Err(Error::NotPackage)));
        assert!(matches!(Package::parse(&good[..20]), Err(Error::Damaged)));

        let mut broken = good.clone();
        *broken.last_mut().unwrap() = b'x';
        let package = Package::parse(&broken).unwrap();
        assert_eq!(package.check("x86"), Err(Error::Sum(0)));

        let longer = [good.as_slice(), b"!"].concat();
        assert_eq!(
            Package::parse(&longer).unwrap().check("x86"),
            Err(Error::Damaged)
        );

        let system = pack(HEAD, &[("/system/apps/A.hsapp", b"abc")]);
        assert_eq!(
            Package::parse(&system).unwrap().check("x86"),
            Err(Error::Place(0))
        );

        let twice = pack(HEAD, &[("/user/apps/A", b"a"), ("/user/apps/A", b"b")]);
        let twice = Package::parse(&twice).unwrap();
        assert_eq!(twice.check("x86"), Err(Error::Manifest("file")));

        let other = pack(
            "name=a\nversion=1\narch=x86_64\n",
            &[("/user/apps/A", b"a")],
        );
        let other = Package::parse(&other).unwrap();
        assert_eq!(other.check("x86"), Err(Error::WrongArch));
        assert_eq!(other.check("x86_64"), Ok(()));

        let unnamed = pack("name=../a\nversion=1\n", &[("/user/apps/A", b"a")]);
        let unnamed = Package::parse(&unnamed).unwrap();
        assert_eq!(unnamed.check("x86"), Err(Error::Manifest("name")));

        let empty = pack(HEAD, &[]);
        let empty = Package::parse(&empty).unwrap();
        assert_eq!(empty.check("x86"), Err(Error::Manifest("file")));
    }

    #[test]
    fn allows_only_user_places() {
        assert!(allowed("/user/apps/Hello.hsapp"));
        assert!(allowed("/user/apps/hello/data.txt"));
        assert!(allowed("/user/Fonts/My Font.ttf"));
        assert!(allowed("/system/Library/Extensions/Edu.dkex/exec"));
        assert!(allowed("/system/bin/bash"));
        assert!(allowed("/system/etc/bash.bashrc"));
        assert!(!allowed("/system/bin/../apps/Evil"));
        assert!(!allowed("/system/binary/x"));
        assert!(!allowed("/system/Library/Extensions/../apps/Evil"));
        assert!(!allowed("/system/apps/Evil.hsapp/exec"));
        assert!(!allowed("/user/apps/"));
        assert!(!allowed("/user/apps/../config/os.cfg"));
        assert!(!allowed("/user/apps//a"));
        assert!(!allowed("/user/apps/./a"));
        assert!(!allowed("/user/appsx/a"));
        assert!(!allowed("/system/apps/a"));
        assert!(!allowed("/boot/hollow-star/kernel-x86.elf"));
        assert!(valid_name("hello-c_1.2"));
        assert!(!valid_name(""));
        assert!(!valid_name(".hidden"));
        assert!(!valid_name("a/b"));
    }
}
