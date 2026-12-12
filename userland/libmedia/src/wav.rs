//! Texts in music files with the ending `wav`.

use crate::mp4::{Part, Source, Tags};

/// Parts of a file that are looked at. More are not in a usual one.
const MOST: usize = 32;

fn part(file: &mut dyn Source, at: u64) -> ([u8; 4], Part) {
    let (mut kind, mut size) = ([0; 4], [0; 4]);
    file.read(at, &mut kind);
    file.read(at + 4, &mut size);
    let start = at + 8;
    let end = start + u64::from(u32::from_le_bytes(size));
    (kind, Part { start, end })
}

/// Where the file has its texts, and its length in seconds. `None` if it is no WAV file.
pub fn read(file: &mut dyn Source) -> Option<(Tags, u32)> {
    let mut start = [0; 12];
    file.read(0, &mut start);
    if &start[..4] != b"RIFF" || &start[8..] != b"WAVE" {
        return None;
    }
    let mut tags = Tags::default();
    let (mut at, mut rate, mut seconds) = (12, 0, 0);
    for _ in 0..MOST {
        if at + 8 > file.size() {
            break;
        }
        let (kind, inside) = part(file, at);
        match &kind {
            b"fmt " => {
                let mut bytes = [0; 4];
                file.read(inside.start + 8, &mut bytes);
                rate = u32::from_le_bytes(bytes);
            }
            b"data" => seconds = (inside.len() as u32).checked_div(rate).unwrap_or(0),
            b"LIST" => texts(file, inside, &mut tags),
            _ => {}
        }
        // Parts start at even places.
        at = inside.end + inside.end % 2;
    }
    Some((tags, seconds))
}

fn texts(file: &mut dyn Source, list: Part, tags: &mut Tags) {
    let mut kind = [0; 4];
    file.read(list.start, &mut kind);
    let mut at = list.start + 4;
    for _ in 0..MOST {
        if &kind != b"INFO" || at + 8 > list.end.min(file.size()) {
            return;
        }
        let (name, text) = part(file, at);
        match &name {
            b"INAM" => tags.title = text,
            b"IART" => tags.artist = text,
            b"IPRD" => tags.album = text,
            _ => {}
        }
        at = text.end + text.end % 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct File(Vec<u8>);

    impl Source for File {
        fn read(&mut self, offset: u64, out: &mut [u8]) {
            for (i, byte) in out.iter_mut().enumerate() {
                *byte = self.0.get(offset as usize + i).copied().unwrap_or(0);
            }
        }
        fn size(&self) -> u64 {
            self.0.len() as u64
        }
    }

    fn part(kind: &[u8], data: &[u8]) -> Vec<u8> {
        let mut out = kind.to_vec();
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        out.resize(out.len().next_multiple_of(2), 0);
        out
    }

    #[test]
    fn finds_texts_and_length() {
        let mut format = vec![1, 0, 2, 0];
        format.extend(44_100u32.to_le_bytes());
        format.extend(176_400u32.to_le_bytes());
        format.extend([4, 0, 16, 0]);
        let info = [
            b"INFO".to_vec(),
            part(b"INAM", b"Song\0"),
            part(b"IART", b"Ola\0"),
        ]
        .concat();
        let data = vec![0; 176_400 * 3];
        let inside = [
            b"WAVE".to_vec(),
            part(b"fmt ", &format),
            part(b"LIST", &info),
        ]
        .concat();
        let mut file = File(part(b"RIFF", &[inside, part(b"data", &data)].concat()));
        let (tags, seconds) = read(&mut file).unwrap();
        assert_eq!(seconds, 3);
        let text = |part: Part| file.0[part.start as usize..part.end as usize].to_vec();
        assert_eq!(text(tags.title), b"Song\0");
        assert_eq!(text(tags.artist), b"Ola\0");
        assert!(tags.album.is_empty());

        // Damaged files end the search.
        for end in 0..100 {
            read(&mut File(file.0[..end].to_vec()));
        }
        assert_eq!(read(&mut File(vec![0xFF; 100])), None);
        let mut broken = file.0[..60].to_vec();
        broken[16..20].fill(0xFF);
        read(&mut File(broken));
    }
}
