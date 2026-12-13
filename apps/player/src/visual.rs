//! Pictures that move with the music. The samples are looked at when they are sent to the
//! driver, which is up to two seconds early, and kept for each fiftieth of a second.

use libdelta_ui::{ACCENT, ACCENT_AMBER, ACCENT_DIM, CYAN, Canvas, PANEL_ALT, Rect};

/// Parts of a second that get one entry.
const PER_SECOND: u64 = 50;
/// Entries kept: a little more than what the driver has ahead.
const SLOTS: usize = 256;
const LOW: usize = 0;
const MIDDLE: usize = 1;
const HIGH: usize = 2;
const PEAK: usize = 3;

/// Kinds of pictures, in the order in which they are chosen.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Off,
    Bars,
    Wave,
    Rings,
}

impl Kind {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Bars,
            Self::Bars => Self::Wave,
            Self::Wave => Self::Rings,
            Self::Rings => Self::Off,
        }
    }
}

/// Loudness of the low, middle and high sounds, and the loudest sample, from 0 to 255.
pub struct Levels {
    slots: [[u8; 4]; SLOTS],
    /// Which fiftieth each slot holds.
    numbers: [u64; SLOTS],
    /// Two simple filters: below about 450 Hz and below about 3.5 kHz.
    low: i32,
    middle: i32,
    sums: [u32; 4],
    count: u32,
}

impl Levels {
    pub const NEW: Self = Self {
        slots: [[0; 4]; SLOTS],
        numbers: [u64::MAX; SLOTS],
        low: 0,
        middle: 0,
        sums: [0; 4],
        count: 0,
    };

    /// Forgets everything, for another song or another place in it.
    pub fn clear(&mut self) {
        *self = Self::NEW;
    }

    /// Looks at samples that start at `moment` of a song with `rate` moments per second.
    pub fn look(&mut self, samples: &[i16], channels: usize, moment: u64, rate: u64) {
        let channels = channels.max(1);
        let per_slot = (rate / PER_SECOND).max(1);
        for (i, frame) in samples.chunks_exact(channels).enumerate() {
            let sample = frame.iter().map(|s| i32::from(*s)).sum::<i32>() / channels as i32;
            self.low += (sample - self.low) / 16;
            self.middle += (sample - self.middle) / 2;
            let bands = [self.low, self.middle - self.low, sample - self.middle];
            for (sum, band) in self.sums.iter_mut().zip(bands) {
                *sum += band.unsigned_abs();
            }
            self.sums[PEAK] = self.sums[PEAK].max(sample.unsigned_abs());
            self.count += 1;
            let at = moment + i as u64;
            if (at + 1).is_multiple_of(per_slot) {
                self.finish(at / per_slot);
            }
        }
    }

    fn finish(&mut self, number: u64) {
        let count = self.count.max(1);
        let mut entry = [0; 4];
        for (band, value) in entry.iter_mut().enumerate() {
            let average = match band {
                PEAK => self.sums[PEAK],
                // The high sounds are quieter, so they count more.
                HIGH => self.sums[band] * 4 / count,
                _ => self.sums[band] * 2 / count,
            };
            *value = loudness(average);
        }
        let place = number as usize % SLOTS;
        (self.slots[place], self.numbers[place]) = (entry, number);
        (self.sums, self.count) = ([0; 4], 0);
    }

    /// The entry that is heard `back` fiftieths before the moment `ms` of the song.
    fn at(&self, ms: u64, back: u64) -> [u8; 4] {
        let Some(number) = (ms * PER_SECOND / 1000).checked_sub(back) else {
            return [0; 4];
        };
        let place = number as usize % SLOTS;
        match self.numbers[place] == number {
            true => self.slots[place],
            false => [0; 4],
        }
    }

    /// Draws the picture of `kind` into `area` for the moment `ms` of the song.
    pub fn draw(&self, canvas: &mut Canvas, area: Rect, kind: Kind, ms: u64) {
        match kind {
            Kind::Off => {}
            Kind::Bars => self.bars(canvas, area, ms),
            Kind::Wave => self.wave(canvas, area, ms),
            Kind::Rings => self.rings(canvas, area, ms),
        }
    }

    /// The bars on the left are the low sounds, those on the right the high ones. Each is a
    /// little later than the one before, so that they move like a wave.
    fn bars(&self, canvas: &mut Canvas, area: Rect, ms: u64) {
        const COUNT: i32 = 24;
        let width = area.w / COUNT;
        for i in 0..COUNT {
            let band = (i * 3 / COUNT) as usize;
            let [a, b] = [i as u64 % 8, (i as u64 + 3) % 8].map(|back| self.at(ms, back)[band]);
            let level = (u32::from(a) + u32::from(b)) / 2;
            let height = ((area.h - 8) as u32 * level / 255) as i32;
            let bar = Rect::new(
                area.x + i * width + 2,
                area.y + area.h - 4 - height,
                width - 4,
                height.max(3),
            );
            let color = [ACCENT_AMBER, ACCENT, CYAN][band];
            canvas.rounded(bar, 3, color, 255);
        }
    }

    /// The loudest samples of the last second and a half, from the left to now on the right.
    fn wave(&self, canvas: &mut Canvas, area: Rect, ms: u64) {
        const COUNT: i32 = 72;
        let middle = area.y + area.h / 2;
        canvas.fill(Rect::new(area.x, middle, area.w, 1), PANEL_ALT);
        let width = area.w / COUNT;
        for i in 0..COUNT {
            let entry = self.at(ms, (COUNT - 1 - i) as u64);
            let half = ((area.h / 2 - 6) as u32 * u32::from(entry[PEAK]) / 255) as i32;
            let column = Rect::new(
                area.x + i * width,
                middle - half,
                (width - 1).max(1),
                2 * half + 1,
            );
            let color = if i > COUNT - 8 { ACCENT_AMBER } else { ACCENT };
            canvas.rounded(column, 1, color, 255);
        }
    }

    /// Three circles: the outer one is the low sounds, the inner one the high ones.
    fn rings(&self, canvas: &mut Canvas, area: Rect, ms: u64) {
        let entry = self.at(ms, 0);
        let (x, y) = (area.x + area.w / 2, area.y + area.h / 2);
        let most = area.w.min(area.h) / 2 - 6;
        for (band, color, share) in [
            (LOW, ACCENT_DIM, 100),
            (MIDDLE, ACCENT, 70),
            (HIGH, CYAN, 40),
        ] {
            let level = i32::from(entry[band]);
            let radius = (most * share / 100) * (40 + level * 60 / 255) / 100;
            let ring = Rect::new(x - radius, y - radius, 2 * radius, 2 * radius);
            canvas.rounded(ring, radius, color, 120 + (level as u8 / 2));
        }
    }
}

/// From 0 to 255, growing like the square root, as ears hear loudness.
fn loudness(average: u32) -> u8 {
    let root = average.isqrt();
    // The square root of 32767 is 181.
    (root * 255 / 181).min(255) as u8
}
