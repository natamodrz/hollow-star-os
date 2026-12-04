//! Reads files piece by piece.

use libdelta::{Result, Shm, fs};
use libmedia::mp4::Source;

use crate::library::Path;

const PIECE: usize = 8192;

pub struct File {
    path: Path,
    size: u64,
    /// The pieces that were read last, and where they start.
    pieces: [Option<(u64, Shm)>; 3],
    oldest: usize,
}

impl File {
    pub fn open(path: &str) -> Result<Self> {
        Ok(Self {
            path: Path::from(path),
            size: fs::stat(path)?.size as u64,
            pieces: [const { None }; 3],
            oldest: 0,
        })
    }

    fn piece(&mut self, start: u64) -> Option<&Shm> {
        let known = |piece: &Option<(u64, Shm)>| piece.as_ref().is_some_and(|p| p.0 == start);
        let place = match self.pieces.iter().position(known) {
            Some(place) => place,
            None => {
                let data = fs::read_part(&self.path, start, PIECE).ok()?;
                let place = self.oldest;
                self.oldest = (place + 1) % self.pieces.len();
                self.pieces[place] = Some((start, data));
                place
            }
        };
        self.pieces[place].as_ref().map(|piece| &piece.1)
    }
}

impl Source for File {
    fn read(&mut self, mut offset: u64, mut out: &mut [u8]) {
        while !out.is_empty() && offset < self.size {
            let skipped = (offset % PIECE as u64) as usize;
            let part = out.len().min(PIECE - skipped);
            let (now, later) = out.split_at_mut(part);
            let piece = self.piece(offset - skipped as u64);
            if let Some(data) = piece.and_then(|piece| piece.get(skipped..skipped + part)) {
                now.copy_from_slice(data);
            } else if let Some(data) = piece.and_then(|piece| piece.get(skipped..)) {
                now[..data.len()].copy_from_slice(data);
            }
            offset += part as u64;
            out = later;
        }
    }

    fn size(&self) -> u64 {
        self.size
    }
}
