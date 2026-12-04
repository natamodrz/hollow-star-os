//! Tests with files that are not part of the project.
//!
//! `MEDIA=song.m4a cargo test -p libmedia -- --ignored --nocapture` writes `song.pcm` and
//! `song.ppm` to the temporary directory.

use std::fs::File;
use std::os::unix::fs::FileExt;

use libmedia::aac::{Decoder, FRAME};
use libmedia::mp4::{Cursor, Part, Song, Sound, Source};
use libmedia::{jpeg, mp4};

struct Disk(File);

impl Source for Disk {
    fn read(&mut self, offset: u64, out: &mut [u8]) {
        let _ = self.0.read_at(out, offset);
    }

    fn size(&self) -> u64 {
        self.0.metadata().unwrap().len()
    }
}

fn text(file: &mut Disk, part: Part) -> String {
    String::from_utf8(bytes(file, part)).unwrap()
}

fn bytes(file: &mut Disk, part: mp4::Part) -> Vec<u8> {
    let mut data = vec![0; part.len()];
    file.read(part.start, &mut data);
    data
}

#[test]
#[ignore = "needs a file"]
fn reads_a_song() {
    let mut file = Disk(File::open(std::env::var("MEDIA").unwrap()).unwrap());
    let song = Song::open(&mut file).unwrap();
    let title = text(&mut file, song.tags.title);
    let artist = text(&mut file, song.tags.artist);
    println!("{title} / {artist} / {:?} / {}", song.sound, song.frames);

    let cover = bytes(&mut file, song.tags.cover);
    let mut picture = vec![0; jpeg::MAX_SIDE * jpeg::MAX_SIDE];
    let size = jpeg::decode(&cover, &mut vec![0; cover.len()], &mut picture);
    println!("cover {size:?} of {} bytes", cover.len());
    if let Some(size) = size {
        let mut small = [0; 96 * 96];
        jpeg::shrink(&picture, size, &mut small, 96);
        for (name, pixels, (w, h)) in [
            ("song", &picture[..], size),
            ("small", &small[..], (96, 96)),
        ] {
            let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
            ppm.extend(
                pixels[..w * h]
                    .iter()
                    .flat_map(|p| [p >> 16, p >> 8, *p].map(|c| c as u8)),
            );
            std::fs::write(std::env::temp_dir().join(name.to_owned() + ".ppm"), ppm).unwrap();
        }
    }

    let Sound::Aac(config) = song.sound else {
        return;
    };
    let mut decoder = Decoder::new(config);
    let mut cursor = Cursor::at(&mut file, &song, 0);
    let mut pcm = Vec::new();
    let mut samples = vec![0; FRAME * usize::from(config.channels)];
    let start = std::time::Instant::now();
    let mut errors = 0;
    while let Some(part) = cursor.next(&mut file, &song) {
        let frame = bytes(&mut file, part);
        errors += u32::from(decoder.decode(&frame, &mut samples).is_err());
        pcm.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
        if cursor.frame % 500 == 0 {
            let other = Cursor::at(&mut file, &song, cursor.frame).next(&mut file, &song);
            assert_eq!(other, cursor.clone().next(&mut file, &song));
        }
    }
    println!(
        "{} frames, {errors} errors, {:?}",
        cursor.frame,
        start.elapsed()
    );
    std::fs::write(std::env::temp_dir().join("song.pcm"), pcm).unwrap();
}
