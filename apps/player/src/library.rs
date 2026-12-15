//! All songs, what their files say about them, and the playlists.

use core::fmt::Write;

use libdelta::delta_abi::errno;
use libdelta::{Result, Shm, fs, vm_allocate};
use libdelta_ui::Text;
use libmedia::mp4::{Part, Song as Media, Sound, Source};
use libmedia::{aac, jpeg, mp3, wav};

use crate::file::File;

pub type Path = Text<64>;
pub type Name = Text<24>;

pub const FOLDER: &str = "/user/music";
const DESKTOP: &str = "/user/desktop";
/// The same folder on disks that can be unplugged.
const PLUGGED: [&str; 8] = [
    "/usb1/music",
    "/usb2/music",
    "/usb3/music",
    "/usb4/music",
    "/sd1/music",
    "/sd2/music",
    "/cd/music",
    "/cd2/music",
];
/// Tracks of audio CDs are directly on the disc.
const DISCS: [&str; 2] = ["/cd", "/cd2"];
pub const MAX_SONGS: usize = 256;
pub const MAX_LISTS: usize = 12;
/// Folders inside each other.
const DEPTH: usize = 4;
/// Size of the pictures in lists.
pub const SMALL: usize = 38;
pub const LARGE: usize = 64;
const PAGE_SIZE: usize = 4096;
const LARGEST_COVER: usize = 4 * 1024 * 1024;

pub struct Song {
    pub path: Path,
    pub title: Text<60>,
    pub artist: Text<48>,
    pub seconds: u32,
    /// The texts have been read.
    known: bool,
    pub protected: bool,
    cover: Part,
    /// The picture has been read. It may still be missing.
    seen: bool,
    pub has_picture: bool,
    pub picture: [u32; SMALL * SMALL],
    /// On a CD or DVD, which has a place of its own in the sidebar.
    pub disc: bool,
}

pub struct Library {
    pub songs: [Song; MAX_SONGS],
    pub count: usize,
    /// Numbers of all songs in the order of their paths, without those of discs.
    pub all: Songs,
    /// Songs on discs.
    pub discs: Songs,
    pub lists: [Name; MAX_LISTS],
    pub list_count: usize,
    /// Room for a cover.
    cover: [u32; jpeg::MAX_SIDE * jpeg::MAX_SIDE],
}

/// Numbers of songs.
#[derive(Clone, Copy)]
pub struct Songs {
    numbers: [u16; MAX_SONGS],
    len: usize,
}

impl Songs {
    pub const NONE: Self = Self {
        numbers: [0; MAX_SONGS],
        len: 0,
    };

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn get(&self, index: usize) -> Option<usize> {
        let numbers = &self.numbers[..self.len];
        numbers.get(index).map(|number| usize::from(*number))
    }

    pub fn iter(&self) -> impl Iterator<Item = usize> {
        (0..self.len).filter_map(|i| self.get(i))
    }

    pub fn push(&mut self, song: usize) {
        if let Some(place) = self.numbers.get_mut(self.len) {
            *place = song as u16;
            self.len += 1;
        }
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.len {
            self.numbers.copy_within(index + 1..self.len, index);
            self.len -= 1;
        }
    }
}

fn entries(folder: &str, mut visit: impl FnMut(&str, bool)) {
    let list = fs::list(folder);
    let text = list.as_deref().map_or(Ok(""), core::str::from_utf8);
    for line in text.unwrap_or("").lines() {
        let Some((kind, name)) = line.split_once(']') else {
            continue;
        };
        let name = name.trim_start();
        if kind == "[DIR" {
            visit(name.trim_end_matches('/'), true);
        } else {
            visit(name.rsplit_once(" (").map_or(name, |part| part.0), false);
        }
    }
}

fn ending(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |part| part.1)
}

pub fn is_song(name: &str) -> bool {
    let ending = ending(name);
    ["wav", "m4a", "mp3"]
        .iter()
        .any(|e| ending.eq_ignore_ascii_case(e))
}

/// The path, unless it is too long for the file server.
fn join(folder: &str, name: &str) -> Option<Path> {
    let mut path = Path::default();
    let _ = write!(path, "{folder}/{name}");
    (path.len() == folder.len() + 1 + name.len()).then_some(path)
}

impl Library {
    /// Finds all songs and playlists.
    pub fn new() -> Result<&'static mut Self> {
        let memory = vm_allocate(size_of::<Self>().div_ceil(PAGE_SIZE))?;
        // SAFETY: nobody else uses the new pages, and all fields may be zero.
        let library = unsafe { &mut *memory.cast::<Self>() };
        library.rescan();
        Ok(library)
    }

    /// Looks for songs and playlists again, for example after a disc was put in.
    pub fn rescan(&mut self) {
        for song in &mut self.songs[..self.count] {
            song.title = Text::default();
            song.artist = Text::default();
            song.seconds = 0;
            (song.known, song.protected, song.seen, song.has_picture) =
                (false, false, false, false);
            song.cover = Part { start: 0, end: 0 };
        }
        self.count = 0;
        self.read_folder(FOLDER, DEPTH);
        self.read_folder(DESKTOP, 1);
        for folder in PLUGGED {
            self.read_folder(folder, DEPTH);
        }
        for folder in DISCS {
            self.read_folder(folder, 1);
        }
        self.sort();
        self.read_lists();
    }

    fn read_folder(&mut self, folder: &str, depth: usize) {
        entries(folder, |name, is_folder| {
            let Some(path) = join(folder, name) else {
                return;
            };
            if is_folder && depth > 1 {
                self.read_folder(&path, depth - 1);
            } else if !is_folder && is_song(name) {
                self.add(&path);
            }
        });
    }

    fn add(&mut self, path: &str) -> Option<usize> {
        let song = self.songs.get_mut(self.count)?;
        song.path = Path::from(path);
        let name = path.rsplit_once('/').map_or(path, |part| part.1);
        song.title = Text::from(name.rsplit_once('.').map_or(name, |part| part.0));
        song.disc = DISCS.iter().any(|disc| {
            path.strip_prefix(disc)
                .is_some_and(|rest| rest.starts_with('/'))
        });
        self.count += 1;
        Some(self.count - 1)
    }

    fn sort(&mut self) {
        (self.all, self.discs) = (Songs::NONE, Songs::NONE);
        for song in 0..self.count {
            match self.songs[song].disc {
                true => self.discs.push(song),
                false => self.all.push(song),
            }
        }
        let songs = &self.songs;
        let path = |song: &u16| &*songs[usize::from(*song)].path;
        for list in [&mut self.all, &mut self.discs] {
            let numbers = &mut list.numbers[..list.len];
            numbers.sort_unstable_by(|a, b| path(a).cmp(path(b)));
        }
    }

    /// Number of the song with this path, which may be new.
    pub fn find(&mut self, path: &str) -> Option<usize> {
        let mut songs = self.songs[..self.count].iter();
        if let Some(known) = songs.position(|song| &*song.path == path) {
            return Some(known);
        }
        let new = is_song(path).then(|| self.add(path))?;
        self.sort();
        new
    }

    /// Reads the texts of one more song, if there is one.
    pub fn learn(&mut self) -> Option<()> {
        let number = self.songs[..self.count].iter().position(|s| !s.known)?;
        self.learn_song(number);
        Some(())
    }

    /// Reads the texts of a song. Returns whether that was necessary.
    pub fn learn_song(&mut self, number: usize) -> bool {
        if self.songs[number].known {
            return false;
        }
        let song = &mut self.songs[number];
        song.known = true;
        let Ok(mut file) = File::open(&song.path) else {
            return true;
        };
        if let Some(media) = Media::open(&mut file) {
            song.title = text(&mut file, media.tags.title).unwrap_or(song.title);
            song.artist = text(&mut file, media.tags.artist).unwrap_or_default();
            song.cover = media.tags.cover;
            song.protected = media.sound == Sound::Protected;
            if let Sound::Aac(config) = media.sound {
                song.seconds = media.frames * (aac::FRAME as u32) / config.rate;
            }
        } else if let Some((tags, seconds)) = wav::read(&mut file) {
            song.title = text(&mut file, tags.title).unwrap_or(song.title);
            song.artist = text(&mut file, tags.artist).unwrap_or_default();
            song.seconds = seconds;
        } else if let Some((info, tags)) = mp3::probe(&mut file) {
            if !tags.title.is_empty() {
                song.title = Text::from(tags.title.as_str());
            }
            if !tags.artist.is_empty() {
                song.artist = Text::from(tags.artist.as_str());
            }
            song.seconds = info.seconds();
        }
        true
    }

    /// Reads the small picture of a song. Returns whether there was something to do.
    pub fn see(&mut self, number: usize) -> bool {
        let song = &self.songs[number];
        if song.seen || !song.known {
            return false;
        }
        let size = self.read_cover(number);
        let song = &mut self.songs[number];
        song.seen = true;
        if let Some(size) = size {
            jpeg::shrink(&self.cover, size, &mut song.picture, SMALL);
            song.has_picture = true;
        }
        true
    }

    /// Makes the large picture of a song. Returns whether it has one.
    pub fn look(&mut self, number: usize, out: &mut [u32; LARGE * LARGE]) -> bool {
        let size = self.read_cover(number);
        if let Some(size) = size {
            jpeg::shrink(&self.cover, size, out, LARGE);
        }
        size.is_some()
    }

    fn read_cover(&mut self, number: usize) -> Option<(usize, usize)> {
        let Song { path, cover, .. } = &self.songs[number];
        if cover.is_empty() || cover.len() > LARGEST_COVER {
            return None;
        }
        let data = fs::read_part(path, cover.start, cover.len()).ok()?;
        let mut scratch = Shm::new(data.len()).ok()?;
        jpeg::decode(&data, &mut scratch, &mut self.cover)
    }

    fn read_lists(&mut self) {
        self.list_count = 0;
        entries(FOLDER, |name, is_folder| {
            let place = self.lists.get_mut(self.list_count);
            let name = name.strip_suffix(".m3u").filter(|_| !is_folder);
            if let (Some(place), Some(name)) = (place, name) {
                *place = Name::from(name);
                self.list_count += usize::from(place.len() == name.len());
            }
        });
        #[expect(clippy::unnecessary_sort_by, reason = "the key would be borrowed")]
        self.lists[..self.list_count].sort_unstable_by(|a, b| (**a).cmp(&**b));
    }

    /// Songs of a playlist.
    pub fn list(&self, list: usize) -> Songs {
        let mut songs = Songs::NONE;
        let data = fs::read(&list_path(&self.lists[list]));
        let text = data.as_deref().map_or(Ok(""), core::str::from_utf8);
        for line in text.unwrap_or("").lines() {
            let mut all = self.songs[..self.count].iter();
            if let Some(song) = all.position(|song| &*song.path == line.trim()) {
                songs.push(song);
            }
        }
        songs
    }

    pub fn save(&self, list: &str, songs: &Songs) -> Result<()> {
        let mut data = Shm::new((songs.len() * 65).max(1))?;
        let mut len = 0;
        for song in songs.iter() {
            let path = self.songs[song].path.as_bytes();
            data[len..len + path.len()].copy_from_slice(path);
            data[len + path.len()] = b'\n';
            len += path.len() + 1;
        }
        let _ = fs::make_dir(FOLDER);
        fs::write(&list_path(list), &data[..len])
    }

    /// Creates an empty playlist and returns its number.
    pub fn create(&mut self, name: &str) -> Result<usize> {
        let name = name.trim();
        let bad = name.is_empty() || name.starts_with('.') || name.contains('/');
        if bad || self.list_count == MAX_LISTS {
            return Err(errno::EINVAL);
        }
        if !self.lists[..self.list_count]
            .iter()
            .any(|list| &**list == name)
        {
            self.save(name, &Songs::NONE)?;
            self.read_lists();
        }
        let mut lists = self.lists[..self.list_count].iter();
        lists.position(|list| &**list == name).ok_or(errno::EINVAL)
    }

    pub fn delete(&mut self, list: usize) -> Result<()> {
        fs::remove(&list_path(&self.lists[list]))?;
        self.read_lists();
        Ok(())
    }
}

fn list_path(name: &str) -> Path {
    let mut path = Path::default();
    let _ = write!(path, "{FOLDER}/{name}.m3u");
    path
}

/// Text of a file, shortened if it is long.
fn text<const N: usize>(file: &mut File, part: Part) -> Option<Text<N>> {
    let mut data = [0; 96];
    let len = part.len().min(data.len());
    file.read(part.start, &mut data[..len]);
    // Texts in WAV files end with a 0.
    let data = data[..len].split(|byte| *byte == 0).next()?;
    let valid = match core::str::from_utf8(data) {
        Ok(text) => text,
        Err(error) => core::str::from_utf8(&data[..error.valid_up_to()]).ok()?,
    };
    (!valid.is_empty()).then(|| Text::from(valid))
}
