#![no_std]
#![no_main]

//! `hspkg`: packages from the command line. The Packages program lets Guardian run it for packages
//! that change the system and are not signed by Hollow Star OS.
//!
//! It ends with 0, or with the number of the error, by which Packages knows what to say.

#[path = "../../packages/src/install.rs"]
#[allow(dead_code, reason = "shared with Packages, which also removes them")]
mod install;

use guardian_core::Buffer;
use guardian_core::command::{self, Command};
use guardian_core::signed::{Author, OWN_KEYS};
use libdelta::delta_abi::errno;
use libdelta::{fs, println, process_user, start_info};
use libdelta_ui::i18n::tr;
use vfs_core::package::{self, Package, RECORDS};
use vfs_core::sha256;

const FAILED: usize = 1;

const HELP: &str = "\
hspkg list                   installed packages
hspkg check <file>           what is in a package and who signed it
hspkg install <file>         installs it
      --unsigned             also if nobody known has signed it (never drivers)
      --sum <SHA-256>        only if this is the digest of its description";
const HELP_PL: &str = "\
hspkg list                   zainstalowane paczki
hspkg check <plik>           co jest w paczce i kto ją podpisał
hspkg install <plik>         instaluje paczkę
      --unsigned             także bez podpisu kogoś znanego (nigdy sterowniki)
      --sum <SHA-256>        tylko jeśli taka jest suma jej opisu";

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    libdelta_ui::settings::load();
    let Some(own) = Command::read(start_info()) else {
        return usage();
    };
    let mut words = own.rest();
    let (what, file) = (words.next(), words.next());
    let mut place = Buffer::<256>::default();
    if let Some(file) = file
        && command::join(own.folder(), file, &mut place).is_err()
    {
        return usage();
    }
    match (what, file.map(|_| place.as_str())) {
        (Some("list"), None) => list(),
        (Some("check"), Some(file)) if words.next().is_none() => with(file, |package| {
            show(package, author(package, &keys()));
            0
        }),
        (Some("install"), Some(file)) => {
            let (mut unsigned, mut sum) = (false, None);
            while let Some(word) = words.next() {
                match word {
                    "--unsigned" => unsigned = true,
                    "--sum" => match words.next().and_then(sha256::parse_hex) {
                        Some(digest) => sum = Some(digest),
                        None => return usage(),
                    },
                    _ => return usage(),
                }
            }
            with(file, |package| add(file, package, unsigned, sum))
        }
        _ => usage(),
    }
}

fn usage() -> usize {
    println!("{}", tr(HELP, HELP_PL));
    FAILED
}

/// The text of [`OWN_KEYS`].
struct Keys(Option<libdelta::Shm>);

impl core::ops::Deref for Keys {
    type Target = str;

    fn deref(&self) -> &str {
        let text = self.0.as_deref().unwrap_or(&[]);
        core::str::from_utf8(text).unwrap_or("")
    }
}

fn keys() -> Keys {
    Keys(fs::read(OWN_KEYS).ok())
}

fn author<'a>(package: &Package<'a>, keys: &'a Keys) -> Author<'a> {
    install::author(package, keys)
}

/// Reads and checks the beginning of the package.
fn with(file: &str, then: impl FnOnce(&Package) -> usize) -> usize {
    let head = match install::read_head(file) {
        Ok(Ok(head)) => head,
        Ok(Err(error)) => return complain(error),
        Err(errno::ENOENT) => {
            println!(
                "hspkg: {file}: {}",
                tr("no such file", "nie ma takiego pliku")
            );
            return FAILED;
        }
        Err(code) => {
            println!("hspkg: {file}: {} {code}", tr("error", "błąd"));
            return FAILED;
        }
    };
    let package = Package::open(&head.0, head.1);
    match package {
        Ok(package) => match package.check_layout(install::ARCH) {
            Ok(()) => then(&package),
            Err(error) => say(install::refusal(&package, error)),
        },
        Err(error) => complain(error),
    }
}

fn complain(error: package::Error) -> usize {
    let (english, polish) = error.describe();
    say(tr(english, polish))
}

fn say(text: &str) -> usize {
    println!("hspkg: {text}");
    FAILED
}

fn show(package: &Package, author: Author) {
    println!(
        "{} {}",
        package.name(),
        package.get("version").unwrap_or("")
    );
    if let Some(text) = package.get("description") {
        println!("{text}");
    }
    let (files, bytes) = (package.files().count(), package.total_size());
    println!(
        "{}: {files}, {} KiB",
        tr("Files", "Pliki"),
        bytes.div_ceil(1024)
    );
    let signed = tr("Signed by", "Podpis:");
    match author {
        Author::System => println!("{signed} Hollow Star OS"),
        Author::Own(name) => println!("{signed} {name} ({})", tr("your key", "Twój klucz")),
        Author::Unknown(key) => println!("{} {key}", tr("Unknown key", "Nieznany klucz")),
        Author::Nobody => println!("{}", tr("Not signed", "Bez podpisu")),
        Author::Forged => println!("{}", tr("Wrong signature", "Zły podpis")),
    }
}

fn add(file: &str, package: &Package, unsigned: bool, sum: Option<[u8; 32]>) -> usize {
    if sum.is_some_and(|sum| sum != sha256::digest(package.manifest.as_bytes())) {
        return say(tr("the package has changed", "paczka się zmieniła"));
    }
    let keys = keys();
    let author = author(package, &keys);
    show(package, author);
    if author == Author::Forged {
        return say(tr(
            "it was changed after it was signed",
            "została zmieniona po podpisaniu",
        ));
    }
    if !author.is_trusted() {
        if package.has_driver() {
            return say(tr(
                "only drivers with a known signature start (see guard -h)",
                "uruchamiają się tylko sterowniki ze znanym podpisem (zobacz guard -h)",
            ));
        }
        if !unsigned {
            return say(tr(
                "nobody known has signed it. If you trust it, add --unsigned",
                "nie podpisał jej nikt znany. Jeśli jej ufasz, dodaj --unsigned",
            ));
        }
        if install::needs_admin(package) && process_user(0) != Ok(0) {
            return say(tr(
                "it changes the system, so run it with sudo",
                "zmienia system, więc użyj sudo",
            ));
        }
    }
    if let Some(need) = install::missing_need(package) {
        println!(
            "hspkg: {} {}",
            tr("first install", "najpierw zainstaluj"),
            &*need
        );
        return FAILED;
    }
    let checked = install::check_sums(file, package, &mut |_| {});
    let installed = checked.and_then(|right| match right {
        Ok(()) => install::install(file, package, &mut |_| {}).map(Ok),
        Err(error) => Ok(Err(error)),
    });
    match installed {
        Ok(Ok(())) => {
            println!("{}", tr("Installed.", "Zainstalowano."));
            0
        }
        Ok(Err(error)) => complain(error),
        Err(code) => {
            let why = match code {
                install::NO_SPACE => tr("the disk is full", "dysk jest pełny"),
                install::EXISTS => tr(
                    "a file of it is already there and belongs to something else",
                    "jej plik już istnieje i należy do czegoś innego",
                ),
                _ => tr(
                    "the files could not be written",
                    "nie udało się zapisać plików",
                ),
            };
            println!("hspkg: {why} ({code})");
            code.unsigned_abs()
        }
    }
}

fn list() -> usize {
    let Ok(list) = fs::list(RECORDS) else {
        return 0;
    };
    let text = core::str::from_utf8(&list).unwrap_or("");
    for line in text.lines() {
        // `[FILE] name.list (size)`
        let name = line
            .split_once(']')
            .map_or("", |parts| parts.1.trim_start());
        let name = name.rsplit_once(" (").map_or(name, |parts| parts.0);
        if let Some(name) = name.strip_suffix(".list") {
            let version = install::installed_version(name).unwrap_or_default();
            println!("{name} {}", &*version);
        }
    }
    0
}
