//! Audio CDs. Their tracks look like WAV files, so that every program can play and copy them.
//!
//! The disk driver shows such a disc as a list of the tracks ([`LIST`] bytes, made by
//! [`make_list`]) and all samples of the disc after it: 16 bits, two channels, 44,100 Hz. Names
//! come from CD-Text, which only some discs have.

use core::fmt::Write;

use crate::disk::{Disk, Error, Result, SECTOR, u32_at};
use crate::{Entry, FileSystem, Path, Visit};

/// Bytes of the smallest part of a disc, 1/75 of a second.
pub const FRAME: usize = 2352;
/// Size of the list of tracks. The cache of the file server reads this much without samples.
pub const LIST: usize = 16 * 1024;
/// Most bytes of CD-Text that a drive returns for the first language.
pub const TEXT: usize = 4 + 255 * PACK;
const MAGIC: &[u8; 8] = b"HSAUDIO2";
const MAX_TRACKS: usize = 99;
const RATE: u32 = 44_100;

/// Places in the list: names of the whole disc, then one record per track.
const DISC: usize = 16;
const RECORDS: usize = 256;
/// First frame, number of frames (0 for a track with files), title and artist.
const RECORD: usize = 8 + NAMES;
const TITLE: usize = 64;
const ARTIST: usize = 64;
const NAMES: usize = TITLE + ARTIST;

/// Fills `list` from the answers of a drive to READ TOC: the tracks, and CD-Text if there is any.
/// Returns the bytes of all samples from the start of the disc, or 0 if it begins with files.
pub fn make_list(contents: &[u8], text: &[u8], list: &mut [u8]) -> u64 {
    const FILES: u8 = 1 << 2;
    const END: u8 = 0xAA;
    /// Between the sound and files that were added in a second session.
    const GAP: u32 = 11_400;
    list.fill(0);
    let mut count = 0;
    let mut end = 0;
    let mut before: Option<(u32, bool)> = None;
    for entry in answer(contents).as_chunks::<8>().0 {
        let start = u32::from_be_bytes([entry[4], entry[5], entry[6], entry[7]]);
        let files = entry[1] & FILES != 0;
        if let Some((first, sound)) = before
            && count < MAX_TRACKS
        {
            let mut length = start.saturating_sub(first);
            if files && entry[2] != END && sound {
                length = length.saturating_sub(GAP);
            }
            let length = if sound { length } else { 0 };
            if count == 0 && length == 0 {
                return 0;
            }
            let record = &mut list[RECORDS + count * RECORD..][..8];
            record[..4].copy_from_slice(&first.to_le_bytes());
            record[4..].copy_from_slice(&length.to_le_bytes());
            if length > 0 {
                end = first + length;
            }
            count += 1;
        }
        if entry[2] == END {
            break;
        }
        before = Some((start, !files));
    }
    list[..8].copy_from_slice(MAGIC);
    list[8] = count as u8;
    read_text(answer(text), count, list);
    u64::from(end) * FRAME as u64
}

/// The answer of a drive without its first 4 bytes, which tell its length.
fn answer(data: &[u8]) -> &[u8] {
    let Some(&[high, low]) = data.first_chunk() else {
        return &[];
    };
    let end = 2 + usize::from(u16::from_be_bytes([high, low]));
    data.get(4..end.min(data.len())).unwrap_or(&[])
}

/// Bytes of a part of CD-Text: 4 about it, 12 of text and a checksum.
const PACK: usize = 18;

/// Puts the titles and artists of CD-Text into the list. Only the first language is used.
fn read_text(packs: &[u8], count: usize, list: &mut [u8]) {
    const TITLES: u8 = 0x80;
    const ARTISTS: u8 = 0x81;
    const ABOUT: u8 = 0x8F;
    const JAPANESE: u8 = 0x80;
    /// The text repeats the one before.
    const SAME: &[u8] = b"\t";
    let packs = packs.as_chunks::<PACK>().0;
    let first_language = |pack: &&[u8; PACK]| pack[3] & 0xF0 == 0;
    let mut about = packs.iter().filter(|pack| pack[0] == ABOUT && pack[1] == 0);
    if about.next().is_some_and(|pack| pack[4] == JAPANESE) {
        return;
    }
    for (kind, skip, room) in [(TITLES, 0, TITLE), (ARTISTS, TITLE, ARTIST)] {
        let mut text = [0; 160];
        let (mut len, mut track) = (0, 0);
        let mut last = [0; 64];
        for pack in packs.iter().filter(first_language) {
            if pack[0] != kind || pack[1] & 0x80 != 0 {
                continue;
            }
            // A text begins here, so a damaged part before it does no harm.
            if pack[3] & 0xF == 0 {
                (len, track) = (0, usize::from(pack[1]));
            }
            for &byte in &pack[4..16] {
                if byte != 0 {
                    if let Some(place) = text.get_mut(len) {
                        *place = byte;
                        len += 1;
                    }
                    continue;
                }
                let place = match track {
                    0 => DISC + skip,
                    _ => RECORDS + (track - 1) * RECORD + 8 + skip,
                };
                if &text[..len] != SAME {
                    last = [0; 64];
                    decode(&text[..len], &mut last);
                }
                if track <= count {
                    list[place..place + room].copy_from_slice(&last[..room]);
                }
                (len, track) = (0, track + 1);
            }
        }
    }
}

/// CD-Text has no Unicode, but some programs write UTF-8 anyway.
fn decode(text: &[u8], out: &mut [u8]) {
    let mut at = 0;
    let mut put = |character: char| {
        let mut bytes = [0; 4];
        let bytes = character.encode_utf8(&mut bytes).as_bytes();
        // The text ends with a 0.
        if !character.is_control() && at + bytes.len() < out.len() {
            out[at..at + bytes.len()].copy_from_slice(bytes);
            at += bytes.len();
        }
    };
    match str::from_utf8(text) {
        Ok(text) => text.trim().chars().for_each(&mut put),
        // A long text was cut inside its last character.
        Err(error) if error.error_len().is_none() && error.valid_up_to() > 100 => {
            let text = str::from_utf8(&text[..error.valid_up_to()]).unwrap_or("");
            text.trim().chars().for_each(&mut put);
        }
        Err(_) => text.iter().map(|b| char::from(*b)).for_each(&mut put),
    }
}

/// The text before the first 0.
fn until_zero(bytes: &[u8]) -> &str {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    str::from_utf8(&bytes[..end]).unwrap_or("")
}

struct Track {
    first: u32,
    frames: u32,
    names: [u8; NAMES],
}

impl Track {
    fn read(disk: &mut dyn Disk, index: usize) -> Result<Self> {
        let mut record = [0; RECORD];
        read_bytes(disk, (RECORDS + index * RECORD) as u64, &mut record)?;
        let mut names = [0; NAMES];
        names.copy_from_slice(&record[8..]);
        Ok(Self {
            first: u32_at(&record, 0),
            frames: u32_at(&record, 4),
            names,
        })
    }

    fn title(&self) -> &str {
        until_zero(&self.names[..TITLE])
    }

    fn artist(&self) -> &str {
        until_zero(&self.names[TITLE..])
    }

    /// Name of its file. It must fit into the paths of programs (64 bytes), also after copying,
    /// and work on FAT32 sticks.
    fn file_name(&self, index: usize) -> Path {
        const LONGEST: usize = 40;
        let mut name = Path::default();
        let title = self.title();
        let end = (0..=LONGEST.min(title.len())).rev();
        let end = end.into_iter().find(|end| title.is_char_boundary(*end));
        let title = title[..end.unwrap_or(0)].trim();
        if title.is_empty() {
            let _ = write!(name, "Track {:02}.wav", index + 1);
            return name;
        }
        let mut clean = Path::default();
        for character in title.chars() {
            let _ = clean.write_char(match character {
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
                other => other,
            });
        }
        let clean = clean.as_str().trim_matches([' ', '.']);
        if clean.is_empty() {
            let _ = write!(name, "Track {:02}.wav", index + 1);
            return name;
        }
        let _ = write!(name, "{:02} {clean}.wav", index + 1);
        name
    }

    fn header(&self) -> Header {
        Header::new(self.frames, self.title(), self.artist())
    }

    fn size(&self) -> u64 {
        self.header().len as u64 + u64::from(self.frames) * FRAME as u64
    }
}

/// Start of a WAV file. Title and artist are in it for players.
struct Header {
    bytes: [u8; 44 + 12 + 2 * 8 + NAMES + 4],
    len: usize,
}

impl Header {
    fn new(frames: u32, title: &str, artist: &str) -> Self {
        const CHANNELS: u16 = 2;
        const BYTES: u16 = 2;
        let names = [(b"INAM", title), (b"IART", artist)];
        let names = names.into_iter().filter(|name| !name.1.is_empty());
        // Each ends with a 0 and has an even size.
        let room = |text: &str| (text.len() + 2) / 2 * 2;
        let texts: usize = names.clone().map(|name| 8 + room(name.1)).sum();
        let texts = if texts > 0 { 4 + texts } else { 0 };
        let length = frames * FRAME as u32;
        let before = 36 + if texts > 0 { 8 + texts } else { 0 };

        let mut header = Self {
            bytes: [0; _],
            len: 0,
        };
        header.put(b"RIFF");
        header.put(&(before as u32 + length).to_le_bytes());
        header.put(b"WAVEfmt ");
        header.put(&16u32.to_le_bytes());
        header.put(&1u16.to_le_bytes());
        header.put(&CHANNELS.to_le_bytes());
        header.put(&RATE.to_le_bytes());
        header.put(&(RATE * u32::from(CHANNELS * BYTES)).to_le_bytes());
        header.put(&(CHANNELS * BYTES).to_le_bytes());
        header.put(&(BYTES * 8).to_le_bytes());
        if texts > 0 {
            header.put(b"LIST");
            header.put(&(texts as u32).to_le_bytes());
            header.put(b"INFO");
            for (kind, text) in names {
                header.put(kind);
                header.put(&(room(text) as u32).to_le_bytes());
                header.put(text.as_bytes());
                header.put(&[0; 2][..room(text) - text.len()]);
            }
        }
        header.put(b"data");
        header.put(&length.to_le_bytes());
        header
    }

    fn put(&mut self, part: &[u8]) {
        self.bytes[self.len..][..part.len()].copy_from_slice(part);
        self.len += part.len();
    }
}

pub struct AudioCd {
    count: usize,
    title: [u8; TITLE],
}

impl AudioCd {
    pub fn mount(disk: &mut dyn Disk) -> Result<Self> {
        let mut start = [0; SECTOR];
        disk.read(0, &mut start)?;
        let count = usize::from(start[8]);
        if &start[..8] != MAGIC || count > MAX_TRACKS {
            return Err(Error::Damaged);
        }
        let mut title = [0; TITLE];
        title.copy_from_slice(&start[DISC..][..TITLE]);
        Ok(Self { count, title })
    }

    /// Calls `visit` with the number of each track with sound until it returns `true`.
    fn tracks(
        &self,
        disk: &mut dyn Disk,
        mut visit: impl FnMut(usize, &Track) -> bool,
    ) -> Result<()> {
        for index in 0..self.count {
            let track = Track::read(disk, index)?;
            if track.frames > 0 && visit(index, &track) {
                break;
            }
        }
        Ok(())
    }

    fn find(&self, disk: &mut dyn Disk, path: &str) -> Result<Track> {
        // All names begin with "Track 01" or "01".
        let digits = path.strip_prefix("Track ").unwrap_or(path).get(..2);
        let number = digits.and_then(|digits| digits.parse::<usize>().ok());
        let index = number.and_then(|number| number.checked_sub(1));
        let index = index.filter(|i| *i < self.count).ok_or(Error::NotFound)?;
        let track = Track::read(disk, index)?;
        let same = track.frames > 0 && track.file_name(index).as_str() == path;
        same.then_some(track).ok_or(Error::NotFound)
    }
}

/// Reads bytes that need not start or end with a sector.
fn read_bytes(disk: &mut dyn Disk, mut at: u64, mut out: &mut [u8]) -> Result<()> {
    while !out.is_empty() {
        let (lba, skip) = (at / SECTOR as u64, (at % SECTOR as u64) as usize);
        let whole = out.len() / SECTOR * SECTOR;
        let part = if skip == 0 && whole > 0 {
            disk.read(lba, &mut out[..whole])?;
            whole
        } else {
            let mut sector = [0; SECTOR];
            disk.read(lba, &mut sector)?;
            let part = (SECTOR - skip).min(out.len());
            out[..part].copy_from_slice(&sector[skip..][..part]);
            part
        };
        out = &mut out[part..];
        at += part as u64;
    }
    Ok(())
}

impl FileSystem for AudioCd {
    fn name(&self) -> &'static str {
        "CD-Audio"
    }

    fn label(&self) -> &str {
        match until_zero(&self.title) {
            "" => "Audio CD",
            title => title,
        }
    }

    fn writable(&self) -> bool {
        false
    }

    fn free_bytes(&mut self, _: &mut dyn Disk) -> Result<u64> {
        Ok(0)
    }

    fn stat(&mut self, disk: &mut dyn Disk, path: &str) -> Result<Entry> {
        if path.is_empty() {
            return Ok(Entry::DIR);
        }
        Ok(Entry {
            size: self.find(disk, path)?.size(),
            is_dir: false,
        })
    }

    fn list(&mut self, disk: &mut dyn Disk, path: &str, visit: Visit) -> Result<()> {
        if !path.is_empty() {
            self.find(disk, path)?;
            return Err(Error::NotDir);
        }
        self.tracks(disk, |index, track| {
            let entry = Entry {
                size: track.size(),
                is_dir: false,
            };
            visit(track.file_name(index).as_str(), entry);
            false
        })
    }

    fn read(
        &mut self,
        disk: &mut dyn Disk,
        path: &str,
        offset: u64,
        out: &mut [u8],
    ) -> Result<usize> {
        if path.is_empty() {
            return Err(Error::IsDir);
        }
        let track = self.find(disk, path)?;
        let header = track.header();
        let left = track.size().saturating_sub(offset);
        let len = out.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let start = usize::try_from(offset).map_or(header.len, |at| at.min(header.len));
        let begin = (header.len - start).min(len);
        out[..begin].copy_from_slice(&header.bytes[start..][..begin]);
        let sound = offset.saturating_sub(header.len as u64);
        let place = LIST as u64 + u64::from(track.first) * FRAME as u64 + sound;
        read_bytes(disk, place, &mut out[begin..len])?;
        Ok(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A disc whose samples are the lower bits of their place.
    struct Disc(Vec<u8>, u64);

    impl Disk for Disc {
        fn sectors(&self) -> u64 {
            (LIST as u64 + self.1).div_ceil(SECTOR as u64)
        }
        fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
            assert_eq!(data.len() % SECTOR, 0);
            for (i, byte) in data.iter_mut().enumerate() {
                let at = lba * SECTOR as u64 + i as u64;
                *byte = match self.0.get(at as usize) {
                    Some(byte) => *byte,
                    None => sample(at - LIST as u64),
                };
            }
            Ok(())
        }
        fn write(&mut self, _: u64, _: &[u8]) -> Result<()> {
            Err(Error::ReadOnly)
        }
        fn flush(&mut self) -> Result<()> {
            Ok(())
        }
    }

    fn sample(place: u64) -> u8 {
        (place ^ place >> 8 ^ place >> 16) as u8
    }

    fn with_length(mut data: Vec<u8>) -> Vec<u8> {
        let len = data.len() as u16 - 2;
        data[..2].copy_from_slice(&len.to_be_bytes());
        data
    }

    /// Answer of a drive: kind, number and start of each track.
    fn contents(tracks: &[(u8, u8, u32)]) -> Vec<u8> {
        let mut data = vec![0, 0, 1, tracks.len() as u8 - 1];
        for (kind, number, start) in tracks {
            data.extend([0, 0x10 | kind, *number, 0]);
            data.extend(start.to_be_bytes());
        }
        with_length(data)
    }

    /// CD-Text as a disc has it: the texts of all tracks in a row, cut into packs.
    fn packs(kind: u8, texts: &[&[u8]]) -> Vec<u8> {
        let mut all = Vec::new();
        for (track, text) in texts.iter().enumerate() {
            all.extend(
                text.iter()
                    .chain(&[0])
                    .enumerate()
                    .map(|(i, b)| (track, i, *b)),
            );
        }
        let mut data = Vec::new();
        for (number, part) in all.chunks(12).enumerate() {
            data.extend([kind, part[0].0 as u8, number as u8, part[0].1.min(15) as u8]);
            data.extend(part.iter().map(|b| b.2));
            data.resize((number + 1) * PACK, 0);
        }
        data
    }

    fn disc(tracks: &[u8], text: &[u8]) -> (Disc, AudioCd) {
        let mut list = vec![0; LIST];
        let bytes = make_list(tracks, text, &mut list);
        let mut disc = Disc(list, bytes);
        let cd = AudioCd::mount(&mut disc).unwrap();
        (disc, cd)
    }

    fn names(disc: &mut Disc, cd: &mut AudioCd) -> Vec<(String, u64)> {
        let mut names = Vec::new();
        cd.list(disc, "", &mut |name, entry| {
            names.push((name.to_string(), entry.size));
        })
        .unwrap();
        names
    }

    #[test]
    fn tracks_are_wav_files() {
        let tracks = contents(&[(0, 1, 0), (0, 2, 100), (0, 0xAA, 250)]);
        let (mut disc, mut cd) = disc(&tracks, &[]);
        assert_eq!(disc.1, 250 * FRAME as u64);
        assert_eq!(cd.label(), "Audio CD");
        let size = |frames: usize| (44 + frames * FRAME) as u64;
        let expected = [("Track 01.wav", 100), ("Track 02.wav", 150)];
        let expected = expected.map(|(name, frames)| (name.to_string(), size(frames)));
        assert_eq!(names(&mut disc, &mut cd), expected);

        let mut whole = vec![0; size(150) as usize + 10];
        let len = cd.read(&mut disc, "Track 02.wav", 0, &mut whole).unwrap();
        assert_eq!(len as u64, size(150));
        assert_eq!(&whole[36..40], b"data");
        let start = 100 * FRAME as u64;
        for (i, byte) in whole[44..len].iter().enumerate() {
            assert_eq!(*byte, sample(start + i as u64), "{i}");
        }
        // Parts anywhere are the same.
        for (offset, count) in [(0, 10), (40, 10), (44, 600), (1000, 5000), (43, 1)] {
            let mut part = vec![0; count];
            cd.read(&mut disc, "Track 02.wav", offset as u64, &mut part)
                .unwrap();
            assert_eq!(part, whole[offset..offset + count]);
        }
        let end = cd.read(&mut disc, "Track 02.wav", size(150), &mut [0; 8]);
        assert_eq!(end, Ok(0));
        for missing in ["Track 03.wav", "Track 00.wav", "02 .wav", "x", "ż"] {
            assert_eq!(cd.stat(&mut disc, missing), Err(Error::NotFound));
        }
    }

    #[test]
    fn files_on_the_disc_are_no_sound() {
        let bytes = |tracks: &[u8]| make_list(tracks, &[], &mut [0; LIST]);
        let files = contents(&[(4, 1, 0), (0, 2, 100), (0, 0xAA, 250)]);
        assert_eq!(bytes(&files), 0);
        // Files in a second session come after a gap.
        let extra = contents(&[(0, 1, 0), (4, 2, 20_000), (4, 0xAA, 30_000)]);
        assert_eq!(bytes(&extra), (20_000 - 11_400) * FRAME as u64);
        assert_eq!(bytes(&[]), 0);
        assert_eq!(bytes(&[0xFF; 20]), 0);
    }

    #[test]
    fn cd_text_names_the_tracks() {
        let tracks: Vec<_> = (1..=4).map(|i| (0, i, u32::from(i) * 10)).collect();
        let tracks = contents(&[&tracks[..], &[(0, 0xAA, 60)]].concat());
        let long = "A very long title that has to be cut somewhere, żółw".repeat(3);
        let titles: [&[u8]; 5] = [
            b"Best of",
            "Zażółć".as_bytes(),
            b"AC/DC: live?",
            b"Caf\xE9",
            long.as_bytes(),
        ];
        let artists: [&[u8]; 5] = [b"Various", b"Ola", b"\t", b"", b"Jan"];
        let text = [vec![0; 4], packs(0x80, &titles), packs(0x81, &artists)].concat();
        let (mut disc, mut cd) = disc(&tracks, &with_length(text.clone()));
        assert_eq!(cd.label(), "Best of");
        let files = names(&mut disc, &mut cd);
        let found: Vec<&str> = files.iter().map(|file| &*file.0).collect();
        let cut = "04 A very long title that has to be cut som.wav";
        let expected = ["01 Zażółć.wav", "02 AC-DC- live-.wav", "03 Café.wav", cut];
        assert_eq!(found, expected);

        let artists = [0, 1, 2, 3].map(|i| Track::read(&mut disc, i).unwrap().artist().to_string());
        assert_eq!(artists, ["Ola", "Ola", "", "Jan"]);
        // The names make the header longer, and the samples still follow it.
        for (name, size) in &files {
            let mut file = vec![0; *size as usize];
            assert_eq!(cd.read(&mut disc, name, 0, &mut file), Ok(file.len()));
            let sound = file.len() - 10 * FRAME * if name.starts_with("04") { 2 } else { 1 };
            assert_eq!(&file[sound - 8..sound - 4], b"data");
            let riff = u32::from_le_bytes(file[4..8].try_into().unwrap());
            assert_eq!(riff as usize, file.len() - 8);
            let first = u64::from(name.as_bytes()[1] - b'0') * 10 * FRAME as u64;
            assert_eq!(file[sound], sample(first));
        }

        // Other languages, Japanese and broken answers are left out.
        let mut other = with_length(text.clone());
        other[4..].chunks_mut(PACK).for_each(|pack| pack[3] |= 0x10);
        assert_eq!(super::tests::disc(&tracks, &other).1.label(), "Audio CD");
        let mut about = vec![0x8F, 0, 0, 0, 0x80];
        about.resize(PACK, 0);
        let japanese = with_length([text.clone(), about].concat());
        assert_eq!(super::tests::disc(&tracks, &japanese).1.label(), "Audio CD");
        for end in 0..text.len() {
            super::tests::disc(&tracks, &with_length(text.clone())[..end]);
        }
        make_list(&tracks, &[0xFF; TEXT], &mut [0; LIST]);
        make_list(&tracks, &[0x80; TEXT], &mut [0; LIST]);
    }
}
