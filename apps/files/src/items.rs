//! Contents of directories, and what can be done with them.

use core::fmt::Write;

use libdelta::delta_abi::errno;
use libdelta::{Result, fs};
use libdelta_ui::i18n::tr;
use libdelta_ui::icons::{self, Icon};
use libdelta_ui::sound::{self, Sound};
use libdelta_ui::{Text, client, settings};

use crate::places;

pub type Path = Text<64>;

pub const DESKTOP: &str = "/user/desktop";
pub const TRASH: &str = "/user/trash";
const WELCOME: &str = "Welcome to Hollow Star OS!\n\n\
    Files on the desktop are in /user/desktop.\n\
    Double-click a file to open it, or click it with the right button to see what else you can do.\n\
    Drag files to the Trash to throw them away.\n\n\
    This text is yours. Changes are saved while you type.\n";
const WELCOME_POLISH: &str = "Witaj w Hollow Star OS!\n\n\
    Pliki z pulpitu są w /user/desktop.\n\
    Kliknij plik dwa razy, żeby go otworzyć, albo raz prawym przyciskiem, żeby zobaczyć, co jeszcze możesz zrobić.\n\
    Przeciągnij pliki do Kosza, żeby je wyrzucić.\n\n\
    Ten tekst jest twój. Zmiany zapisują się podczas pisania.\n";

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Computer,
    /// Only those that can be unplugged.
    Disk,
    /// Memory card.
    Card,
    Disc,
    AudioCd,
    /// Network drive, in the folder with all of them.
    Network,
    Folder,
    App,
    Text,
    Sound,
    SoundTheme,
    Picture,
    Font,
    Package,
    File,
    Trash,
}

impl Kind {
    /// Of a disk whose files are in `path`.
    pub fn of_disk(path: &str) -> Self {
        let mut kind = match path {
            _ if fs::is_disc(path) => Self::Disc,
            _ if fs::is_card(path) => Self::Card,
            _ if fs::is_network(path) => Self::Network,
            _ => Self::Disk,
        };
        if kind == Self::Disc {
            let _ = fs::partitions(|part| {
                if part.path == path && part.kind == "CD-Audio" {
                    kind = Self::AudioCd;
                }
            });
        }
        kind
    }

    /// Whether it is a disk that can be ejected.
    pub fn is_disk(self) -> bool {
        matches!(self, Self::Disk | Self::Card | Self::Disc | Self::AudioCd)
    }

    pub fn of(name: &str, is_dir: bool) -> Self {
        match name.rsplit_once('.').map_or("", |n| n.1) {
            "hsapp" | "elf" => Self::App,
            _ if is_dir => Self::Folder,
            "wav" | "WAV" | "m4a" | "M4A" | "mp3" | "MP3" => Self::Sound,
            "stheme" => Self::SoundTheme,
            "png" | "PNG" | "jpg" | "JPG" | "jpeg" | "JPEG" => Self::Picture,
            "ttf" | "TTF" => Self::Font,
            "hspkg" => Self::Package,
            "txt" | "md" | "cfg" | "log" | "toml" | "plist" | "" => Self::Text,
            _ => Self::File,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Item {
    pub kind: Kind,
    pub name: Text<60>,
}

impl Item {
    pub fn icon(&self, trash_full: bool) -> &'static Icon {
        match self.kind {
            Kind::Computer => &icons::COMPUTER,
            Kind::Disk => &icons::STICK,
            Kind::Card => &icons::SDCARD,
            Kind::Disc => &icons::DISC,
            Kind::AudioCd => &icons::AUDIOCD,
            Kind::Network => &icons::NETWORK,
            Kind::Folder => &icons::FOLDER,
            Kind::App if self.name.starts_with("Install.") => &icons::INSTALL,
            Kind::App => {
                let name = self.name.rsplit_once('.').map_or(&*self.name, |n| n.0);
                icons::program(name).unwrap_or(&icons::APP)
            }
            Kind::Text => &icons::TEXT,
            Kind::Sound | Kind::SoundTheme => &icons::SOUND,
            Kind::Picture => &icons::PICTURE,
            Kind::Font => &icons::FONTS,
            Kind::Package => &icons::PACKAGES,
            Kind::File => &icons::FILE,
            Kind::Trash if trash_full => &icons::TRASH_FULL,
            Kind::Trash => &icons::TRASH,
        }
    }

    /// Understands a line of a directory, such as `[DIR]  notes/` or `[FILE] a.md (12 B)`.
    pub fn parse(line: &str) -> Option<Self> {
        let (tag, name) = line.split_once(']')?;
        let name = name.trim_start();
        let name = match tag {
            "[FILE" => name.rsplit_once(" (").map_or(name, |n| n.0),
            _ => name.trim_end_matches('/'),
        };
        Some(Self {
            kind: Kind::of(name, tag == "[DIR"),
            name: Text::from(name),
        })
    }
}

/// Installs a sound theme and chooses it.
pub fn use_sounds(path: &str) -> Result<()> {
    let theme = fs::read(path)?;
    if !Sound::ALL
        .iter()
        .any(|s| sound::in_theme(&theme, s.1).is_some())
    {
        return Err(errno::EINVAL);
    }
    let file = path.rsplit_once('/').map_or(path, |p| p.1);
    let name = file.trim_end_matches(".stheme");
    // The settings have no room for more.
    if name.len() > 32 {
        return Err(errno::EINVAL);
    }
    if !settings::THEMES.iter().any(|dir| path.starts_with(dir)) {
        let _ = fs::make_dir(settings::THEMES[0]);
        fs::write(&join(settings::THEMES[0], file)?, &theme)?;
    }
    settings::save(&settings::set(&settings::load(), "sounds", name))?;
    client::settings_changed()?;
    sound::play(Sound::Asterisk);
    Ok(())
}

/// Creates the directories that the desktop needs.
pub fn prepare() {
    if fs::stat(DESKTOP).is_err() && fs::make_dir(DESKTOP).is_ok() {
        let polish = ("/user/desktop/Witaj.txt", WELCOME_POLISH);
        let (path, text) = tr(("/user/desktop/Welcome.txt", WELCOME), polish);
        let _ = fs::write(path, text.as_bytes());
    }
    let _ = fs::make_dir(TRASH);
    for folder in places::FOLDERS {
        let _ = fs::make_dir(folder);
    }
}

pub fn join(dir: &str, name: &str) -> Result<Path> {
    let mut path = Path::default();
    let dir = dir.trim_end_matches('/');
    if dir.len() + 1 + name.len() > 64 {
        return Err(errno::EINVAL);
    }
    let _ = write!(path, "{dir}/{name}");
    Ok(path)
}

/// The path that `text` means in the folder `dir`: `..` leads to the folder above, and without a
/// slash at the start it is inside `dir`.
pub fn resolve(dir: &str, text: &str) -> Result<Path> {
    let mut path = Path::from(if text.starts_with('/') { "/" } else { dir });
    for name in text.split('/').filter(|name| !matches!(*name, "" | ".")) {
        path = match name {
            ".." => match path.rsplit_once('/') {
                Some((above, _)) if !above.is_empty() => Path::from(above),
                _ => Path::from("/"),
            },
            name => join(&path, name)?,
        };
    }
    Ok(path)
}

/// `path` with the folder of the account in it: `/user/desktop` is in `/user/ola`. Too long ones
/// stay as they are.
pub fn whole(path: &str) -> Path {
    let home = fs::home();
    let own = [DESKTOP, TRASH].into_iter().chain(places::FOLDERS);
    let mut own = own.filter_map(|folder| path.strip_prefix(folder));
    let is_own = own.any(|rest| rest.is_empty() || rest.starts_with('/'));
    match path.strip_prefix("/user") {
        Some(rest) if is_own && home.len() + rest.len() <= 64 => {
            let mut whole = Path::from(&*home);
            whole.push_str(rest);
            whole
        }
        _ => Path::from(path),
    }
}

/// The other way round, so that these folders have one name for the rest of the program.
pub fn short(path: &str) -> Path {
    if let Some(rest) = path.strip_prefix(&*fs::home()).filter(|r| r.len() > 1) {
        let mut short = Path::from("/user");
        short.push_str(rest);
        if *whole(&short) == *path {
            return short;
        }
    }
    Path::from(path)
}

/// Where new things go in the folder `dir`: `/user` itself only has the folders of the accounts.
pub fn for_new(dir: &str) -> Path {
    match dir {
        "/user" => Path::from(&*fs::home()),
        dir => Path::from(dir),
    }
}

/// First free name like `Letter.txt`, `Letter 2.txt`, and so on.
pub fn free_path(dir: &str, name: &str) -> Result<Path> {
    let (stem, ending) = match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    };
    // Keep the full path within `VFS_MAX_PATH` (64 bytes), shortening at a UTF-8 boundary when
    // copying long or multi-byte special-character titles (such as Audio CD tracks) into a folder.
    let prefix = if dir == "/" { 1 } else { dir.len() + 1 };
    fn fit(s: &str, prefix: usize, ending_len: usize, extra: usize) -> &str {
        let budget = 64usize.saturating_sub(prefix + ending_len + extra);
        let mut end = budget.min(s.len());
        while end > 0 && !s.is_char_boundary(end) {
            end -= 1;
        }
        s[..end].trim_end_matches([' ', '.'])
    }
    let short = fit(stem, prefix, ending.len(), 0);
    let mut initial = Text::<64>::default();
    let _ = write!(initial, "{short}{ending}");
    let mut path = join(dir, &initial)?;
    for number in 2..1000 {
        if fs::stat(&path).is_err() {
            return Ok(path);
        }
        let short = fit(stem, prefix, ending.len(), 5);
        let mut name = Text::<80>::default();
        let _ = write!(name, "{short} {number}{ending}");
        path = join(dir, &name)?;
    }
    Err(errno::EINVAL)
}

/// Moves something into a directory, with another name if necessary.
pub fn move_to(path: &str, dir: &str) -> Result<()> {
    let name = path.rsplit_once('/').map_or(path, |p| p.1);
    fs::rename(path, &free_path(dir, name)?)
}

/// Whether moving `path` into `dir` must be a copy, because `dir` is on another partition.
pub fn copies(path: &str, dir: &str) -> bool {
    let partition = |path: &str| path.split('/').nth(1).map(Text::<64>::from);
    let other =
        partition(path) != partition(dir) || fs::network_drive(path) != fs::network_drive(dir);
    other && !dir.starts_with(TRASH)
}

/// Removes a file, or a directory with everything in it.
pub fn delete(path: &str) -> Result<()> {
    if fs::stat(path)?.is_dir {
        empty(path)?;
    }
    fs::remove(path)
}

pub fn empty(dir: &str) -> Result<()> {
    let list = fs::list(dir)?;
    let lines = core::str::from_utf8(&list).unwrap_or("").lines();
    for item in lines.filter_map(Item::parse) {
        delete(&join(dir, &item.name)?)?;
    }
    Ok(())
}

pub fn is_empty(dir: &str) -> bool {
    fs::list(dir).is_ok_and(|list| list.is_empty())
}
