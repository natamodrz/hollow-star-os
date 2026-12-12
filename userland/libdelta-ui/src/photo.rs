//! Opens PNG and JPEG pictures.

use libdelta::delta_abi::errno;
use libdelta::{Result, Shm};
use libmedia::photo::Photo;
pub use libmedia::photo::fill;
use libmedia::png;

use crate::client::pixels;

pub struct Picture {
    memory: Shm,
    pub width: usize,
    pub height: usize,
}

impl Picture {
    /// Points as `0x00RRGGBB`.
    pub fn pixels(&mut self) -> &mut [u32] {
        &mut pixels(&mut self.memory)[..self.width * self.height]
    }
}

/// Opens a picture. Large photos become smaller, but not below the size `least`, because they take
/// much memory. `EINVAL` if it cannot be read, `ENOMEM` if it is too large.
pub fn open(data: &[u8], least: (usize, usize)) -> Result<Picture> {
    let memory = |bytes: usize| Shm::new(bytes).map_err(|_| errno::ENOMEM);
    if let Some(photo) = Photo::read(data) {
        let divisor = photo.divisor(least.0, least.1);
        let (width, height) = photo.size(divisor);
        let mut picture = Picture {
            memory: memory(width * height * 4)?,
            width,
            height,
        };
        let mut numbers = memory(photo.numbers() * 2)?;
        // SAFETY: every bit pattern is a valid `i16`.
        let numbers = unsafe { numbers.align_to_mut::<i16>().1 };
        let mut scratch = memory(data.len())?;
        let done = photo.decode(data, divisor, numbers, &mut scratch, picture.pixels());
        return done.map(|()| picture).ok_or(errno::EINVAL);
    }
    let info = png::Info::read(data).ok_or(errno::EINVAL)?;
    let mut picture = Picture {
        memory: memory(info.width * info.height * 4)?,
        width: info.width,
        height: info.height,
    };
    let mut scratch = memory(info.scratch())?;
    let done = png::decode(data, &info, &mut scratch, picture.pixels());
    done.map(|()| picture).ok_or(errno::EINVAL)
}
