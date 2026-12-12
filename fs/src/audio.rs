//! Audio CDs. Their tracks look like WAV files, so that every program can play and copy them.
//!
//! The disk driver shows such a disc as a list of the tracks ([`LIST`] bytes) and all samples of
//! the disc after it: 16 bits, two channels, 44,100 Hz.

use core::fmt::Write;

use crate::disk::{Disk, Error, Result, SECTOR, u32_at};
use crate::{Entry, FileSystem, Path, Visit};

/// Bytes of the smallest part of a disc, 1/75 of a second.
pub const FRAME: usize = 2352;
/// Size of the list of tracks: whole sectors.
pub const LIST: usize = 1024;
const MAGIC: &[u8; 8] = b"HSAUDIO1";
const MAX_TRACKS: usize = 99;
const HEADER: usize = 44;
const RATE: u32 = 44_100;

/// First frame and number of frames of each track. Tracks with files have 0 frames.
#[derive(Clone, Copy)]
pub struct Tracks {
    all: [(u32, u32); MAX_TRACKS],
    count: usize,
}

impl Default for Tracks {
    fn default() -> Self {
        Self {
            all: [(0, 0); MAX_TRACKS],
            count: 0,
        }
    }
}

impl Tracks {
    /// Understands the answer of a drive to READ TOC. Nothing if the disc begins with files.
    pub fn from_drive(data: &[u8]) -> Self {
        const FILES: u8 = 1 << 2;
        const END: u8 = 0xAA;
        /// Between the sound and files that were added in a second session.
        const GAP: u32 = 11_400;
        let mut tracks = Self::default();
        let len = data
            .get(..2)
            .map_or(0, |len| usize::from(len[0]) << 8 | usize::from(len[1]));
        let entries = data.get(4..(2 + len).min(data.len())).unwrap_or(&[]);
        let mut before: Option<(u32, bool)> = None;
        for entry in entries.as_chunks::<8>().0 {
            let start = u32::from_be_bytes([entry[4], entry[5], entry[6], entry[7]]);
            let files = entry[1] & FILES != 0;
            if let Some((first, sound)) = before
                && tracks.count < MAX_TRACKS
            {
                let mut length = start.saturating_sub(first);
                if files && entry[2] != END && sound {
                    length = length.saturating_sub(GAP);
                }
                tracks.all[tracks.count] = (first, if sound { length } else { 0 });
                tracks.count += 1;
            }
            if entry[2] == END {
                break;
            }
            before = Some((start, !files));
        }
        if tracks.all[0].1 == 0 {
            return Self::default();
        }
        tracks
    }

    /// Bytes of all samples from the start of the disc, or 0 without sound.
    pub fn bytes(&self) -> u64 {
        let ends = self.all[..self.count].iter().filter(|track| track.1 > 0);
        let end = ends.map(|track| track.0 + track.1).max();
        u64::from(end.unwrap_or(0)) * FRAME as u64
    }

    pub fn write(&self, list: &mut [u8; LIST]) {
        list.fill(0);
        list[..8].copy_from_slice(MAGIC);
        list[8] = self.count as u8;
        for (place, track) in list[16..].as_chunks_mut::<8>().0.iter_mut().zip(self.all) {
            place[..4].copy_from_slice(&track.0.to_le_bytes());
            place[4..].copy_from_slice(&track.1.to_le_bytes());
        }
    }

    fn read(list: &[u8; LIST]) -> Option<Self> {
        let count = usize::from(list[8]);
        if &list[..8] != MAGIC || count > MAX_TRACKS {
            return None;
        }
        let mut tracks = Self {
            count,
            ..Self::default()
        };
        for (track, place) in tracks.all.iter_mut().zip(list[16..].as_chunks::<8>().0) {
            *track = (u32_at(place, 0), u32_at(place, 4));
        }
        Some(tracks)
    }
}

pub struct AudioCd {
    tracks: Tracks,
}

impl AudioCd {
    pub fn mount(disk: &mut dyn Disk) -> Result<Self> {
        let mut list = [0; LIST];
        disk.read(0, &mut list)?;
        let tracks = Tracks::read(&list).ok_or(Error::Damaged)?;
        Ok(Self { tracks })
    }

    /// Names and places of the tracks with sound.
    fn files(&self) -> impl Iterator<Item = (Path, (u32, u32))> {
        let tracks = self.tracks.all[..self.tracks.count].iter().enumerate();
        tracks.filter(|(_, track)| track.1 > 0).map(|(i, track)| {
            let mut name = Path::default();
            let _ = write!(name, "Track {:02}.wav", i + 1);
            (name, *track)
        })
    }

    fn find(&self, path: &str) -> Result<(u32, u32)> {
        let found = self.files().find(|file| file.0.as_str() == path);
        found.map(|file| file.1).ok_or(Error::NotFound)
    }
}

fn size(frames: u32) -> u64 {
    (HEADER + frames as usize * FRAME) as u64
}

/// Start of a WAV file.
fn header(frames: u32) -> [u8; HEADER] {
    const CHANNELS: u16 = 2;
    const BYTES: u16 = 2;
    let length = frames * FRAME as u32;
    let mut out = [0; HEADER];
    let mut at = 0;
    let mut put = |part: &[u8]| {
        out[at..at + part.len()].copy_from_slice(part);
        at += part.len();
    };
    put(b"RIFF");
    put(&(length + HEADER as u32 - 8).to_le_bytes());
    put(b"WAVEfmt ");
    put(&16u32.to_le_bytes());
    put(&1u16.to_le_bytes());
    put(&CHANNELS.to_le_bytes());
    put(&RATE.to_le_bytes());
    put(&(RATE * u32::from(CHANNELS * BYTES)).to_le_bytes());
    put(&(CHANNELS * BYTES).to_le_bytes());
    put(&(BYTES * 8).to_le_bytes());
    put(b"data");
    put(&length.to_le_bytes());
    out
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
        "Audio CD"
    }

    fn writable(&self) -> bool {
        false
    }

    fn free_bytes(&mut self, _: &mut dyn Disk) -> Result<u64> {
        Ok(0)
    }

    fn stat(&mut self, _: &mut dyn Disk, path: &str) -> Result<Entry> {
        if path.is_empty() {
            return Ok(Entry::DIR);
        }
        let size = size(self.find(path)?.1);
        Ok(Entry {
            size,
            is_dir: false,
        })
    }

    fn list(&mut self, _: &mut dyn Disk, path: &str, visit: Visit) -> Result<()> {
        if !path.is_empty() {
            self.find(path)?;
            return Err(Error::NotDir);
        }
        for (name, (_, frames)) in self.files() {
            let size = size(frames);
            visit(
                name.as_str(),
                Entry {
                    size,
                    is_dir: false,
                },
            );
        }
        Ok(())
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
        let (first, frames) = self.find(path)?;
        let left = size(frames).saturating_sub(offset);
        let len = out.len().min(usize::try_from(left).unwrap_or(usize::MAX));
        let out = &mut out[..len];
        let start = (offset as usize).min(HEADER);
        let begin = (HEADER - start).min(len);
        if offset < HEADER as u64 {
            out[..begin].copy_from_slice(&header(frames)[start..start + begin]);
        }
        let begin = if offset < HEADER as u64 { begin } else { 0 };
        let sound = offset.max(HEADER as u64) - HEADER as u64;
        let place = LIST as u64 + u64::from(first) * FRAME as u64 + sound;
        read_bytes(disk, place, &mut out[begin..])?;
        Ok(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A disc whose samples are the lower bits of their place.
    struct Disc([u8; LIST], u64);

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

    /// Answer of a drive: kind, number and start of each track.
    fn answer(tracks: &[(u8, u8, u32)]) -> Vec<u8> {
        let mut data = vec![0, 0, 1, tracks.len() as u8 - 1];
        for (kind, number, start) in tracks {
            data.extend([0, 0x10 | kind, *number, 0]);
            data.extend(start.to_be_bytes());
        }
        let len = data.len() as u16 - 2;
        data[..2].copy_from_slice(&len.to_be_bytes());
        data
    }

    #[test]
    fn tracks_are_wav_files() {
        let tracks = Tracks::from_drive(&answer(&[(0, 1, 0), (0, 2, 100), (0, 0xAA, 250)]));
        assert_eq!(tracks.bytes(), 250 * FRAME as u64);
        let mut disc = Disc([0; LIST], tracks.bytes());
        tracks.write(&mut disc.0);
        let mut cd = AudioCd::mount(&mut disc).unwrap();
        let mut names = Vec::new();
        cd.list(&mut disc, "", &mut |name, entry| {
            names.push((name.to_string(), entry.size));
        })
        .unwrap();
        let expected = [("Track 01.wav", 100), ("Track 02.wav", 150)];
        let expected = expected.map(|(name, frames)| (name.to_string(), size(frames)));
        assert_eq!(names, expected);

        let mut whole = vec![0; size(150) as usize + 10];
        let len = cd.read(&mut disc, "Track 02.wav", 0, &mut whole).unwrap();
        assert_eq!(len as u64, size(150));
        assert_eq!(whole[..HEADER], header(150));
        let start = 100 * FRAME as u64;
        for (i, byte) in whole[HEADER..len].iter().enumerate() {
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
        assert_eq!(cd.stat(&mut disc, "Track 03.wav"), Err(Error::NotFound));
    }

    #[test]
    fn files_on_the_disc_are_no_sound() {
        let files = Tracks::from_drive(&answer(&[(4, 1, 0), (0, 2, 100), (0, 0xAA, 250)]));
        assert_eq!(files.bytes(), 0);
        // Files in a second session come after a gap.
        let extra = answer(&[(0, 1, 0), (4, 2, 20_000), (4, 0xAA, 30_000)]);
        let extra = Tracks::from_drive(&extra);
        assert_eq!(extra.bytes(), (20_000 - 11_400) * FRAME as u64);
        assert_eq!(Tracks::from_drive(&[]).bytes(), 0);
        assert_eq!(Tracks::from_drive(&[0xFF; 20]).bytes(), 0);
    }
}
