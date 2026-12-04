//! Music files with the endings `m4a` and `mp4`.

use crate::aac::Config;

/// Something that can be read in any order. Missing bytes stay zero.
pub trait Source {
    fn read(&mut self, offset: u64, out: &mut [u8]);

    fn size(&self) -> u64;
}

fn number<const N: usize>(file: &mut dyn Source, offset: u64) -> u64 {
    let mut bytes = [0; 8];
    file.read(offset, &mut bytes[8 - N..]);
    u64::from_be_bytes(bytes)
}

fn long(file: &mut dyn Source, offset: u64) -> u32 {
    number::<4>(file, offset) as u32
}

/// Part of a file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Part {
    pub start: u64,
    pub end: u64,
}

impl Part {
    pub fn is_empty(&self) -> bool {
        self.start >= self.end
    }

    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.start) as usize
    }

    /// Calls `visit` with the kind and the contents of each box in this part.
    fn boxes(self, file: &mut dyn Source, mut visit: impl FnMut(&mut dyn Source, [u8; 4], Self)) {
        let mut at = self.start;
        while at + 8 <= self.end {
            let mut kind = [0; 4];
            file.read(at + 4, &mut kind);
            let (header, size) = match long(file, at) {
                0 => (8, self.end - at),
                1 => (16, number::<8>(file, at + 8)),
                size => (8, size.into()),
            };
            let end = at.saturating_add(size);
            if size < header || end > self.end {
                return;
            }
            let start = at + header;
            visit(file, kind, Self { start, end });
            at = end;
        }
    }

    /// Follows boxes inside each other. The result is empty if one is missing.
    fn find(self, file: &mut dyn Source, path: &[&[u8; 4]]) -> Self {
        path.iter().fold(self, |part, wanted| {
            let mut found = Self::default();
            part.boxes(file, |_, kind, inside| {
                if kind == **wanted && found.is_empty() {
                    found = inside;
                }
            });
            found
        })
    }

    /// Without its first bytes.
    fn skip(self, bytes: u64) -> Self {
        Self {
            start: self.start + bytes,
            ..self
        }
    }
}

/// Where a file has its texts and its picture.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Tags {
    pub title: Part,
    pub artist: Part,
    pub album: Part,
    pub cover: Part,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    Aac(Config),
    /// Only programs of the shop may play it.
    Protected,
    Unknown,
}

#[derive(Debug, Clone, Copy)]
pub struct Song {
    pub tags: Tags,
    pub sound: Sound,
    sizes: Part,
    chunks: Part,
    long_chunks: bool,
    groups: Part,
    /// Number of frames.
    pub frames: u32,
}

impl Song {
    /// `None` if this is another kind of file.
    pub fn open(file: &mut dyn Source) -> Option<Self> {
        let whole = Part {
            start: 0,
            end: file.size(),
        };
        let movie = whole.find(file, &[b"moov"]);
        if movie.is_empty() {
            return None;
        }
        let mut song = Self {
            tags: Tags::default(),
            sound: Sound::Unknown,
            sizes: Part::default(),
            chunks: Part::default(),
            long_chunks: false,
            groups: Part::default(),
            frames: 0,
        };
        movie.boxes(file, |file, kind, track| {
            if kind == *b"trak" && song.sound == Sound::Unknown {
                song.read_track(file, track);
            }
        });
        let meta = movie.find(file, &[b"udta", b"meta"]).skip(4);
        let list = meta.find(file, &[b"ilst"]);
        list.boxes(file, |file, kind, entry| {
            let tags = &mut song.tags;
            let place = match &kind {
                b"\xA9nam" => &mut tags.title,
                b"\xA9ART" => &mut tags.artist,
                b"\xA9alb" => &mut tags.album,
                b"covr" => &mut tags.cover,
                _ => return,
            };
            *place = entry.find(file, &[b"data"]).skip(8);
        });
        Some(song)
    }

    fn read_track(&mut self, file: &mut dyn Source, track: Part) {
        let table = track.find(file, &[b"mdia", b"minf", b"stbl"]);
        // Skips the version and the number of entries.
        let entries = table.find(file, &[b"stsd"]).skip(8);
        entries.boxes(file, |file, kind, entry| match &kind {
            b"mp4a" => {
                let start = entry.skip(28).find(file, &[b"esds"]).skip(4);
                if let Some(config) = read_config(file, start) {
                    self.sound = Sound::Aac(config);
                }
            }
            b"enca" | b"drms" => self.sound = Sound::Protected,
            _ => {}
        });
        self.sizes = table.find(file, &[b"stsz"]);
        self.groups = table.find(file, &[b"stsc"]);
        self.chunks = table.find(file, &[b"stco"]);
        self.long_chunks = self.chunks.is_empty();
        if self.long_chunks {
            self.chunks = table.find(file, &[b"co64"]);
        }
        let room = self.sizes.len().saturating_sub(12) as u32 / 4;
        self.frames = long(file, self.sizes.start + 8);
        if long(file, self.sizes.start + 4) == 0 {
            self.frames = self.frames.min(room);
        }
        if self.sizes.is_empty() {
            self.frames = 0;
        }
    }

    fn frame_size(&self, file: &mut dyn Source, frame: u32) -> u32 {
        match long(file, self.sizes.start + 4) {
            0 => long(file, self.sizes.start + 12 + u64::from(frame) * 4),
            size => size,
        }
    }

    /// Where a chunk of frames starts.
    fn chunk(&self, file: &mut dyn Source, chunk: u32) -> u64 {
        let start = self.chunks.start + 8;
        if self.long_chunks {
            number::<8>(file, start + u64::from(chunk) * 8)
        } else {
            long(file, start + u64::from(chunk) * 4).into()
        }
    }
}

/// Finds the AAC settings in descriptors that lie inside each other.
fn read_config(file: &mut dyn Source, part: Part) -> Option<Config> {
    const STREAM: u8 = 3;
    const DECODER: u8 = 4;
    const SETTINGS: u8 = 5;
    let mut data = [0; 64];
    file.read(part.start, &mut data);
    let mut at = 0;
    loop {
        let kind = *data.get(at)?;
        at += 1;
        // The length takes up to four bytes.
        while *data.get(at)? & 0x80 != 0 {
            at += 1;
        }
        at += 1;
        match kind {
            STREAM => at += 3,
            DECODER => at += 13,
            SETTINGS => return Config::parse(data.get(at..)?).ok(),
            _ => return None,
        }
    }
}

/// Finds one frame after the other.
#[derive(Debug, Clone, Copy, Default)]
pub struct Cursor {
    /// The next frame.
    pub frame: u32,
    offset: u64,
    chunk: u32,
    /// Frames of this chunk that are left.
    left: u32,
    /// Entry of the table of groups, and the first chunk of the next entry.
    group: u32,
    next_group: u32,
    in_chunk: u32,
}

impl Cursor {
    pub fn at(file: &mut dyn Source, song: &Song, frame: u32) -> Self {
        let mut cursor = Self::default();
        while cursor.frame < frame.min(song.frames) {
            if cursor.left == 0 && !cursor.next_chunk(file, song) {
                break;
            }
            // Whole chunks need no look at their frames.
            let skipped = cursor.left.min(frame - cursor.frame);
            if skipped < cursor.left {
                for i in 0..skipped {
                    cursor.offset += u64::from(song.frame_size(file, cursor.frame + i));
                }
            }
            cursor.frame += skipped;
            cursor.left -= skipped;
        }
        cursor
    }

    fn next_chunk(&mut self, file: &mut dyn Source, song: &Song) -> bool {
        let entry = |group: u32| song.groups.start + 8 + u64::from(group) * 12;
        if self.in_chunk == 0 || self.chunk + 1 == self.next_group {
            if self.in_chunk > 0 {
                self.group += 1;
            }
            let groups = long(file, song.groups.start + 4);
            self.in_chunk = long(file, entry(self.group) + 4);
            self.next_group = match self.group + 1 < groups {
                true => long(file, entry(self.group + 1)),
                false => u32::MAX,
            };
            if self.group >= groups || self.in_chunk == 0 {
                self.in_chunk = 0;
                return false;
            }
        }
        if self.chunk >= long(file, song.chunks.start + 4) {
            return false;
        }
        self.offset = song.chunk(file, self.chunk);
        self.chunk += 1;
        self.left = self.in_chunk;
        true
    }

    /// The next frame, if there is one.
    pub fn next(&mut self, file: &mut dyn Source, song: &Song) -> Option<Part> {
        if self.frame >= song.frames || self.left == 0 && !self.next_chunk(file, song) {
            return None;
        }
        let start = self.offset;
        self.offset += u64::from(song.frame_size(file, self.frame));
        self.frame += 1;
        self.left -= 1;
        Some(Part {
            start,
            end: self.offset,
        })
    }
}
