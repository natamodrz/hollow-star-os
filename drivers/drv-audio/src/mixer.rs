//! Adds the sounds of all programs.

use libdelta::delta_abi::{AUDIO_QUEUE, AUDIO_STEREO, AudioPacket, errno};
use libdelta::{Result, Shm};

use crate::RATE;

const LOUDEST: i32 = 4096;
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
    /// Last samples of the sound that this one follows.
    before: Option<(i32, i32)>,
    /// Moment that is played, and the way to the next one in 1/65536.
    at: u32,
    part: u32,
    /// How far each output sample moves on, in 1/65536. For tones: share of a wave.
    step: u32,
}

impl Voice {
    /// Samples at a moment. Those of the sound before come first.
    fn sample(&self, moment: u32) -> (i32, i32) {
        let (Source::Samples(memory, channels, _), Some(moment)) = (
            &self.source,
            moment.checked_sub(self.before.is_some().into()),
        ) else {
            return self.before.unwrap_or_default();
        };
        // SAFETY: every bit pattern is a valid `i16`.
        let samples = unsafe { memory.align_to::<i16>().1 };
        let sample = |channel: usize| {
            let index = moment as usize * channels + channel;
            samples.get(index).copied().map_or(0, i32::from)
        };
        (sample(0), sample(channels - 1))
    }

    /// Goes on from the last moment of `old` without a gap.
    fn follow(&mut self, old: &Self) {
        self.waits = false;
        if let (Source::Samples(.., count), Source::Samples(..)) = (&old.source, &self.source)
            && let Some(last) = (count + u32::from(old.before.is_some())).checked_sub(1)
        {
            self.before = Some(old.sample(last));
            (self.at, self.part) = (old.at - last, old.part);
        }
    }

    fn frame(&mut self) -> Option<(i32, i32)> {
        let frame = match &self.source {
            Source::Samples(.., count) => {
                if self.at + 1 >= count + u32::from(self.before.is_some()) {
                    return None;
                }
                let (from, to) = (self.sample(self.at), self.sample(self.at + 1));
                let part = self.part as i32 >> 1;
                let mix = |from: i32, to: i32| from + (((to - from) * part) >> 15);
                (mix(from.0, to.0), mix(from.1, to.1))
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
    /// What the samples are multiplied with now, at most [`LOUDEST`].
    gain: i32,
    /// Number of output samples so far.
    pub frames: u64,
}

impl Default for Mixer {
    fn default() -> Self {
        Self {
            voices: [const { None }; VOICES],
            last_number: 0,
            volume: 50,
            gain: 0,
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
            before: None,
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

    /// The next waiting sound of a program.
    fn next(&self, owner: u64) -> Option<usize> {
        let voices = self.voices.iter().enumerate();
        let own = voices.filter_map(|(i, v)| Some((i, v.as_ref().filter(|v| v.owner == owner)?)));
        let next = own.filter(|(_, v)| v.waits).min_by_key(|(_, v)| v.number);
        next.map(|(i, _)| i)
    }

    /// Next output sample, left and right.
    pub fn frame(&mut self) -> (i16, i16) {
        let mut sum = (0, 0);
        for i in 0..VOICES {
            while let Some(voice) = self.voices[i].as_mut().filter(|voice| !voice.waits) {
                if let Some((left, right)) = voice.frame() {
                    sum = (sum.0 + left, sum.1 + right);
                    break;
                }
                if let Some(old) = self.voices[i].take()
                    && let Some(next) = self.next(old.owner)
                    && let Some(mut next) = self.voices[next].take()
                {
                    next.follow(&old);
                    self.voices[i] = Some(next);
                }
            }
        }
        self.frames += 1;
        // Ears hear loudness roughly as a square. Sudden changes would crackle.
        let volume = i32::from(self.volume);
        let wanted = volume * volume * LOUDEST / 10_000;
        self.gain += (wanted - self.gain).clamp(-4, 4);
        let gain = self.gain;
        let scale = |value: i32| {
            (value.clamp(-0x10000, 0xFFFF) * gain / LOUDEST).clamp(-0x8000, 0x7FFF) as i16
        };
        (scale(sum.0), scale(sum.1))
    }
}
