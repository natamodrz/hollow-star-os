//! Adds the sounds of all programs.

use libdelta::delta_abi::{AUDIO_QUEUE, AUDIO_STEREO, AudioPacket, errno};
use libdelta::{Result, Shm};

use crate::RATE;

const VOICES: usize = 16;
/// Sounds of one program at the same time, so that the others always find room.
const MAX_OWN: usize = 8;

enum Source {
    /// Samples, how many of them belong to one moment, and the number of moments.
    Samples(Shm, usize, u32),
    /// Length of a soft tone that fades out.
    Tone(u32),
}

struct Voice {
    owner: u64,
    /// Later sounds have higher numbers.
    number: u32,
    /// Starts after the other sounds of its owner.
    waits: bool,
    source: Source,
    /// Moment that is played, and the way to the next one in 1/65536.
    at: u32,
    part: u32,
    /// How far each output sample moves on, in 1/65536. For tones: share of a wave.
    step: u32,
}

impl Voice {
    fn frame(&mut self) -> Option<(i32, i32)> {
        let frame = match &self.source {
            Source::Samples(memory, channels, count) => {
                if self.at >= *count {
                    return None;
                }
                // SAFETY: every bit pattern is a valid `i16`.
                let samples = unsafe { memory.align_to::<i16>().1 };
                let sample = |channel: usize| {
                    let at = |moment: u32| {
                        let index = moment.min(count - 1) as usize * channels + channel;
                        samples.get(index).copied().map_or(0, i32::from)
                    };
                    let (from, to) = (at(self.at), at(self.at + 1));
                    from + (((to - from) * (self.part as i32 >> 1)) >> 15)
                };
                (sample(0), sample(channels - 1))
            }
            Source::Tone(length) => {
                if self.at >= *length {
                    return None;
                }
                // Two parabolas are close to a sine.
                let x = (self.part as i32 - 0x8000) >> 1;
                let wave = (4 * x * (0x4000 - x.abs())) >> 14;
                let left = (length - self.at) * 256 / length;
                let value = (wave / 2 * left as i32) >> 8;
                self.at += 1;
                self.part = (self.part + self.step) & 0xFFFF;
                return Some((value, value));
            }
        };
        self.part += self.step;
        self.at += self.part >> 16;
        self.part &= 0xFFFF;
        Some(frame)
    }
}

pub struct Mixer {
    voices: [Option<Voice>; VOICES],
    last_number: u32,
    /// From 0 to 100.
    pub volume: u8,
    /// Number of output samples so far.
    pub frames: u64,
}

impl Default for Mixer {
    fn default() -> Self {
        Self {
            voices: [const { None }; VOICES],
            last_number: 0,
            volume: 80,
            frames: 0,
        }
    }
}

impl Mixer {
    pub fn playing(&self) -> bool {
        self.voices.iter().any(Option::is_some)
    }

    /// Plays samples of 16 bits from shared memory, while the program goes on.
    pub fn play(&mut self, owner: u64, flags: u32, request: &AudioPacket) -> Result<()> {
        let memory = Shm::open(request.shm_id as usize)?;
        let channels = if flags & AUDIO_STEREO != 0 { 2 } else { 1 };
        let rate = match request.freq_hz {
            0 => RATE,
            rate => rate.into(),
        };
        let count = (request.sample_count as usize).min(memory.len() / 2) / channels;
        let waits =
            flags & AUDIO_QUEUE != 0 && self.voices.iter().flatten().any(|v| v.owner == owner);
        self.add(
            owner,
            Source::Samples(memory, channels, count as u32),
            rate,
            waits,
        )
    }

    pub fn play_tone(&mut self, owner: u64, request: &AudioPacket) -> Result<()> {
        let length = u32::from(request.duration_ms.min(5000)) * (RATE / 1000);
        self.add(owner, Source::Tone(length), request.freq_hz.into(), false)
    }

    fn add(&mut self, owner: u64, source: Source, rate: u32, waits: bool) -> Result<()> {
        let own = self.voices.iter().flatten().filter(|v| v.owner == owner);
        if own.count() >= MAX_OWN {
            return Err(errno::EAGAIN);
        }
        self.last_number += 1;
        let free = self.voices.iter_mut().find(|voice| voice.is_none());
        *free.ok_or(errno::EAGAIN)? = Some(Voice {
            owner,
            number: self.last_number,
            waits,
            source,
            at: 0,
            part: 0,
            step: (rate << 12) / (RATE >> 4),
        });
        Ok(())
    }

    /// Ends the sounds of one program.
    pub fn stop(&mut self, owner: u64) {
        for voice in &mut self.voices {
            if voice.as_ref().is_some_and(|voice| voice.owner == owner) {
                *voice = None;
            }
        }
    }

    /// Next output sample, left and right.
    pub fn frame(&mut self) -> (i16, i16) {
        let mut sum = (0, 0);
        let mut ended = None;
        for slot in &mut self.voices {
            let Some(voice) = slot.as_mut().filter(|voice| !voice.waits) else {
                continue;
            };
            match voice.frame() {
                Some((left, right)) => sum = (sum.0 + left, sum.1 + right),
                None => {
                    ended = Some(voice.owner);
                    *slot = None;
                }
            }
        }
        if let Some(owner) = ended {
            let voices = self.voices.iter_mut().flatten();
            let next = voices.filter(|voice| voice.owner == owner && voice.waits);
            if let Some(next) = next.min_by_key(|voice| voice.number) {
                next.waits = false;
            }
        }
        self.frames += 1;
        // Ears hear loudness roughly as a square.
        let volume = i32::from(self.volume);
        let gain = volume * volume * 256 / 10_000;
        let scale = |value: i32| (value * gain / 256).clamp(-0x8000, 0x7FFF) as i16;
        (scale(sum.0), scale(sum.1))
    }
}
