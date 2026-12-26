#![no_std]
#![forbid(unsafe_code)]

//! Everything about programs made for Linux but running them: the switch in the kernel, the settings
//! for `linux`, and the systems whose files the programs see. Used by the command `lin-compat` and
//! by the window of the program Linux.

pub mod files;
#[allow(dead_code)]
#[path = "../../../apps/utilities/nettools/src/https.rs"]
mod https;
pub mod install;
pub mod options;
pub mod systems;

use core::fmt::Write;

use libdelta::delta_abi::errno;
use libdelta_ui::Text;
use libdelta_ui::i18n::tr;

/// How far something is that takes long.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// In bytes.
    Download {
        part: u64,
        all: u64,
    },
    Unpack {
        part: u64,
        all: u64,
    },
    /// In files.
    Copy {
        part: u64,
        all: u64,
    },
    Remove {
        part: u64,
        all: u64,
    },
}

impl Step {
    /// What is done, and thousandths of it.
    pub fn describe(self) -> (&'static str, u64) {
        let (text, part, all) = match self {
            Self::Download { part, all } => (tr("Downloading", "Pobieranie"), part, all),
            Self::Unpack { part, all } => (tr("Unpacking", "Rozpakowywanie"), part, all),
            Self::Copy { part, all } => (tr("Copying", "Kopiowanie"), part, all),
            Self::Remove { part, all } => (tr("Removing", "Usuwanie"), part, all),
        };
        (text, (part * 1000 / all.max(1)).min(1000))
    }
}

/// Hears about every step, often. `false` stops the work.
pub type Watch<'a> = &'a mut dyn FnMut(Step) -> bool;

#[derive(Clone, Copy, Debug)]
pub enum Failure {
    /// An error number of the system.
    Code(isize),
    /// The answer of the server.
    Status(u16),
    /// Nobody can tell whether the server is the right one.
    Trust,
    /// The server does not say how long the file is.
    NoSize,
    /// The folder is no whole path, or it has something else in it.
    Path,
    Taken,
    /// MiB that are needed, and those that are free.
    Space(u64, u64),
    Archive(libunpack::Error),
    /// The archive has no Linux system.
    NotLinux,
    /// Neither has the folder.
    NoSystem,
    /// `options` has no such name or value.
    Option,
}

impl From<isize> for Failure {
    fn from(code: isize) -> Self {
        Self::Code(code)
    }
}

impl From<libunpack::Error> for Failure {
    fn from(error: libunpack::Error) -> Self {
        match error {
            libunpack::Error::Source(code) => Self::Code(code),
            error => Self::Archive(error),
        }
    }
}

impl Failure {
    pub fn describe(self) -> Text<160> {
        use libunpack::Error;
        let mut text = Text::default();
        let _ = match self {
            Self::Space(needed, free) => write!(
                text,
                "{} {needed} MiB, {} {free} MiB.",
                tr(
                    "There is not enough space: it needs",
                    "Za mało miejsca: potrzeba"
                ),
                tr("and there are", "a jest"),
            ),
            Self::Status(status) => write!(
                text,
                "{} {status}.",
                tr(
                    "The server does not have the file: answer",
                    "Serwer nie ma tego pliku: odpowiedź"
                ),
            ),
            Self::Code(errno::EINTR) => write!(text, "{}", tr("Stopped.", "Przerwano.")),
            Self::Code(errno::EACCES | errno::EPERM) => write!(
                text,
                "{}",
                tr(
                    "Only an administrator can do this.",
                    "Tylko administrator może to zrobić."
                )
            ),
            Self::Code(errno::EBUSY) => write!(
                text,
                "{}",
                tr(
                    "Some of these programs still run. Close them first.",
                    "Niektóre z tych programów jeszcze działają. Najpierw je zamknij."
                )
            ),
            Self::Code(errno::ENOENT) => {
                write!(text, "{}", tr("It was not found.", "Nie znaleziono."))
            }
            Self::Code(code) => {
                write!(
                    text,
                    "{} {code}.",
                    tr("It failed: error", "Nie udało się: błąd")
                )
            }
            other => write!(
                text,
                "{}",
                match other {
                    Self::Trust => tr(
                        "The server cannot be trusted, so nothing was downloaded.",
                        "Serwerowi nie można zaufać, więc niczego nie pobrano.",
                    ),
                    Self::NoSize => tr(
                        "The server does not say how large the file is. Download it first.",
                        "Serwer nie podaje rozmiaru pliku. Najpierw go pobierz.",
                    ),
                    Self::Path => tr(
                        "Type a whole path of a folder, such as /user/linux.",
                        "Wpisz całą ścieżkę folderu, na przykład /user/linux.",
                    ),
                    Self::Taken => tr(
                        "There is something in the folder already.",
                        "W tym folderze już coś jest.",
                    ),
                    Self::Archive(Error::Unknown) => tr(
                        "Only tar, tar.gz and tar.xz can be unpacked.",
                        "Można rozpakować tylko tar, tar.gz i tar.xz.",
                    ),
                    Self::Archive(Error::Memory) => {
                        tr("There is not enough memory.", "Za mało pamięci.")
                    }
                    Self::NotLinux => tr(
                        "The archive has no Linux system.",
                        "W archiwum nie ma systemu Linux.",
                    ),
                    Self::NoSystem => tr(
                        "There is no Linux system in this folder.",
                        "W tym folderze nie ma systemu Linux.",
                    ),
                    Self::Option => tr(
                        "There is no such option or value.",
                        "Nie ma takiej opcji lub wartości.",
                    ),
                    _ => tr("The archive is damaged.", "Archiwum jest uszkodzone."),
                }
            ),
        };
        text
    }
}
