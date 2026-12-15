//! The song that plays. Its file is read and decoded on the way.

use libdelta::delta_abi::{
    AUDIO_QUEUE, AUDIO_STEREO, AudioPacket, IpcMessage, MSG_AUDIO_PLAY_PCM_SHM, MSG_AUDIO_STATUS,
    MSG_AUDIO_STOP, SVC_AUDIO, errno, pack_msg, unpack_msg,
};
use libdelta::{Result, Shm, fs, port_call, service_lookup, vm_allocate};
use libdelta_ui::sound::Wav;
use libmedia::aac::{Config, Decoder, FRAME};
use libmedia::mp3::{FrameHeader, MAX_FRAME_BYTES, MAX_FRAME_SAMPLES, Mp3Decoder, Mp3Info};
use libmedia::mp4::{Cursor, Song, Sound, Source};

use crate::file::File;
use crate::library::Path;
use crate::visual::Levels;

const PAGE_SIZE: usize = 4096;
const HEADER: usize = 4096;
/// The driver always has this much.
const AHEAD_MS: u64 = 2000;
/// Moments of the driver per millisecond.
const DRIVER_RATE: u64 = 48;
/// Frames that are decoded at once, about half a second.
const FRAMES: usize = 20;
/// Longest frame that AAC allows for two channels.
const LONGEST_FRAME: usize = 1536;

enum Format {
    Wav(Wav),
    Aac(File, Song, Config, Cursor),
    Mp3(File, Mp3Info, u64),
}

pub struct Track {
    audio: Option<usize>,
    path: Path,
    format: Option<Format>,
    decoder: &'static mut Decoder,
    mp3: &'static mut Mp3Decoder,
    /// Length in moments.
    moments: u64,
    /// What the driver had played in total when this would have been at its start.
    start: Option<u64>,
    /// Where to continue, in milliseconds.
    paused_at: u64,
    /// End of what the driver has got, in moments.
    sent: u64,
    /// The next part if the driver had no room for it: samples, channels and moments.
    waiting: Option<(Shm, u16, u64)>,
    /// What the visualizations show.
    pub levels: Levels,
}

impl Track {
    pub fn new() -> Result<Self> {
        let memory = vm_allocate(size_of::<Decoder>().div_ceil(PAGE_SIZE))?;
        // SAFETY: nobody else uses the new pages, and all fields may be zero.
        let decoder = unsafe { &mut *memory.cast::<Decoder>() };
        let mp3_mem = vm_allocate(size_of::<Mp3Decoder>().div_ceil(PAGE_SIZE))?;
        // SAFETY: nobody else uses the new pages, and all fields may be zero.
        let mp3 = unsafe { &mut *mp3_mem.cast::<Mp3Decoder>() };
        Ok(Self {
            audio: service_lookup(SVC_AUDIO).ok(),
            path: Path::default(),
            format: None,
            decoder,
            mp3,
            moments: 0,
            start: None,
            paused_at: 0,
            sent: 0,
            waiting: None,
            levels: Levels::NEW,
        })
    }

    /// Starts another song.
    pub fn open(&mut self, path: &str) -> Result<()> {
        self.pause();
        self.format = None;
        self.paused_at = 0;
        self.path = Path::from(path);
        let mut file = File::open(path)?;
        let format = match Song::open(&mut file) {
            Some(song) => {
                let Sound::Aac(config) = song.sound else {
                    return Err(errno::EINVAL);
                };
                self.moments = u64::from(song.frames) * FRAME as u64;
                Format::Aac(file, song, config, Cursor::default())
            }
            None => {
                let header = fs::read_part(path, 0, HEADER)?;
                if let Some(wav) = Wav::parse(&header) {
                    let size = header[wav.start - 4..wav.start].first_chunk();
                    let size = u32::from_le_bytes(*size.ok_or(errno::EINVAL)?).into();
                    let room = file.size() - wav.start as u64;
                    self.moments = room.min(size) / frame(&wav);
                    Format::Wav(wav)
                } else if let Some((info, _)) = libmedia::mp3::probe(&mut file) {
                    self.moments = info.total_moments;
                    let start = info.first_frame;
                    Format::Mp3(file, info, start)
                } else {
                    return Err(errno::EINVAL);
                }
            }
        };
        self.format = Some(format);
        self.play()
    }

    pub fn is_open(&self) -> bool {
        self.format.is_some()
    }

    fn rate(&self) -> u64 {
        match &self.format {
            Some(Format::Wav(wav)) => u64::from(wav.rate).max(1),
            Some(Format::Aac(_, _, config, _)) => config.rate.into(),
            Some(Format::Mp3(_, info, _)) => u64::from(info.sample_rate).max(1),
            None => 1,
        }
    }

    /// In milliseconds.
    pub fn length(&self) -> u64 {
        match self.format {
            Some(_) => self.moments * 1000 / self.rate(),
            None => 0,
        }
    }

    pub fn plays(&self) -> bool {
        self.start.is_some()
    }

    pub fn position(&self) -> u64 {
        let Some(start) = self.start else {
            return self.paused_at;
        };
        let now = self.call(MSG_AUDIO_STATUS, 0, &AudioPacket::EMPTY);
        // The song starts a little later than it was sent.
        let played = now.map_or(0, |reply| reply.frames_mixed.wrapping_sub(start) as i64);
        (played.max(0) as u64 / DRIVER_RATE).min(self.length())
    }

    pub fn play(&mut self) -> Result<()> {
        let now = self.call(MSG_AUDIO_STATUS, 0, &AudioPacket::EMPTY)?;
        self.sent = (self.paused_at * self.rate() / 1000).min(self.moments);
        self.waiting = None;
        self.levels.clear();
        if let Some(Format::Aac(file, song, config, cursor)) = &mut self.format {
            self.decoder.restart(*config);
            let frame = self.sent / FRAME as u64;
            self.sent = frame * FRAME as u64;
            // A frame completes the one before.
            *cursor = Cursor::at(file, song, frame.saturating_sub(1) as u32);
            if frame > 0 {
                let mut unused = [0; 2 * FRAME];
                decode(file, song, cursor, self.decoder, &mut unused);
            }
        } else if let Some(Format::Mp3(file, info, pos)) = &mut self.format {
            self.mp3.reset();
            let spf = u64::from(info.samples_per_frame).max(1);
            let frame_idx = self.sent / spf;
            self.sent = frame_idx * spf;
            let approx = info.first_frame + frame_idx * u64::from(info.avg_frame_bytes);
            *pos = find_mp3_sync(
                file,
                approx.min(file.size()),
                info.sample_rate,
                info.channels,
            )
            .unwrap_or(info.first_frame);
        }
        // Earlier than the driver has started if the place is far in the file.
        self.start = Some(now.frames_mixed.wrapping_sub(self.paused_at * DRIVER_RATE));
        self.send()
    }

    pub fn pause(&mut self) {
        if self.plays() {
            self.paused_at = self.position();
            self.start = None;
            let _ = self.call(MSG_AUDIO_STOP, 0, &AudioPacket::EMPTY);
        }
    }

    pub fn seek(&mut self, ms: u64) {
        let plays = self.plays();
        self.pause();
        self.paused_at = ms;
        if plays {
            let _ = self.play();
        }
    }

    /// Keeps the sound going. Returns whether the end was reached.
    pub fn tick(&mut self) -> bool {
        self.plays() && (self.send().is_err() || self.position() >= self.length())
    }

    /// Gives the driver the next part if it needs one.
    fn send(&mut self) -> Result<()> {
        let rate = self.rate();
        let until = (self.position() + AHEAD_MS) * rate / 1000;
        if self.sent >= until.min(self.moments) {
            return Ok(());
        }
        let (part, channels, moments) = match self.waiting.take() {
            Some(part) => part,
            None => {
                let (part, channels, moments) = self.next_part()?;
                // SAFETY: every bit pattern is a valid `i16`.
                let samples = unsafe { part.align_to::<i16>().1 };
                self.levels.look(samples, channels.into(), self.sent, rate);
                (part, channels, moments)
            }
        };
        // Playing has paused if the driver had nothing left.
        let late = (self.position() * self.rate() / 1000).saturating_sub(self.sent);
        if let Some(start) = &mut self.start {
            *start = start.wrapping_add(late * 1000 * DRIVER_RATE / rate);
        }
        let audio = self.audio.ok_or(errno::ENODEV)?;
        part.allow(audio)?;
        let mut request = AudioPacket::EMPTY;
        request.shm_id = part.id() as u64;
        request.sample_count = part.len() as u32 / 2;
        request.freq_hz = rate as _;
        let stereo = if channels == 2 { AUDIO_STEREO } else { 0 };
        match self.call(MSG_AUDIO_PLAY_PCM_SHM, AUDIO_QUEUE | stereo, &request) {
            Ok(_) => self.sent += moments,
            // The driver is busy, for example with the sounds of the settings. The song goes on
            // with the same part instead of being skipped.
            Err(code) if code != errno::ENODEV => self.waiting = Some((part, channels, moments)),
            Err(code) => return Err(code),
        }
        Ok(())
    }

    /// Samples, channels and moments.
    fn next_part(&mut self) -> Result<(Shm, u16, u64)> {
        Ok(match &mut self.format {
            Some(Format::Wav(wav)) => {
                let moments = (u64::from(wav.rate) / 2).min(self.moments - self.sent);
                let offset = wav.start as u64 + self.sent * frame(wav);
                let bytes = (moments * frame(wav)) as usize;
                let part = fs::read_part(&self.path, offset, bytes)?;
                (part, wav.channels, moments)
            }
            Some(Format::Aac(file, song, config, cursor)) => {
                let channels = u16::from(config.channels);
                let size = FRAME * usize::from(channels);
                let mut part = Shm::new(FRAMES * size * 2)?;
                // SAFETY: every bit pattern is a valid `i16`.
                let samples = unsafe { part.align_to_mut::<i16>().1 };
                for frame in samples.chunks_exact_mut(size) {
                    decode(file, song, cursor, self.decoder, frame);
                }
                (part, channels, (FRAMES * FRAME) as u64)
            }
            Some(Format::Mp3(file, info, pos)) => {
                let channels = u16::from(info.channels);
                let spf = usize::from(info.samples_per_frame);
                let size = spf * usize::from(channels);
                let mut part = Shm::new(FRAMES * size * 2)?;
                // SAFETY: every bit pattern is a valid `i16`.
                let samples = unsafe { part.align_to_mut::<i16>().1 };
                let mut raw = [0u8; MAX_FRAME_BYTES];
                let mut produced = 0u64;
                for frame_out in samples.chunks_exact_mut(size) {
                    if *pos + 4 > file.size() {
                        frame_out.fill(0);
                        continue;
                    }
                    let mut h = [0u8; 4];
                    file.read(*pos, &mut h);
                    let hdr = match FrameHeader::parse(&h).filter(|hdr| {
                        hdr.sample_rate == info.sample_rate && hdr.channels == info.channels
                    }) {
                        Some(hdr) => hdr,
                        None => match find_mp3_sync(file, *pos, info.sample_rate, info.channels) {
                            Some(synced) => {
                                *pos = synced;
                                file.read(*pos, &mut h);
                                match FrameHeader::parse(&h).filter(|hdr| {
                                    hdr.sample_rate == info.sample_rate
                                        && hdr.channels == info.channels
                                }) {
                                    Some(hdr) => hdr,
                                    None => {
                                        frame_out.fill(0);
                                        continue;
                                    }
                                }
                            }
                            None => {
                                *pos = file.size();
                                frame_out.fill(0);
                                continue;
                            }
                        },
                    };
                    let fbytes = hdr.frame_bytes.min(MAX_FRAME_BYTES);
                    if *pos + fbytes as u64 > file.size() {
                        *pos = file.size();
                        frame_out.fill(0);
                        continue;
                    }
                    file.read(*pos, &mut raw[..fbytes]);
                    *pos += fbytes as u64;
                    let mut tmp = [0i16; MAX_FRAME_SAMPLES * 2];
                    if let Some(n) = self.mp3.decode_frame(&raw[..fbytes], &mut tmp) {
                        let copy = n.min(frame_out.len());
                        frame_out[..copy].copy_from_slice(&tmp[..copy]);
                        frame_out[copy..].fill(0);
                    } else {
                        frame_out.fill(0);
                    }
                    produced += spf as u64;
                }
                if produced == 0 {
                    return Err(errno::EIO);
                }
                (part, channels, produced)
            }
            None => return Err(errno::EINVAL),
        })
    }

    fn call(&self, tag: u64, flags: u32, request: &AudioPacket) -> Result<AudioPacket> {
        let audio = self.audio.ok_or(errno::ENODEV)?;
        let mut msg: IpcMessage = pack_msg(tag, request);
        msg.flags = flags;
        let reply: AudioPacket = unpack_msg(&port_call(audio, &msg)?).ok_or(errno::EIO)?;
        match reply.status {
            0 => Ok(reply),
            code => Err(code as isize),
        }
    }
}

/// Bytes of each moment.
fn frame(wav: &Wav) -> u64 {
    u64::from(wav.channels) * 2
}

/// Writes the next frame, or silence if there is none.
fn decode(
    file: &mut File,
    song: &Song,
    cursor: &mut Cursor,
    decoder: &mut Decoder,
    out: &mut [i16],
) {
    let mut data = [0; LONGEST_FRAME];
    let part = cursor.next(file, song);
    let decoded = part.is_some_and(|part| {
        let data = data.get_mut(..part.len());
        data.is_some_and(|data| {
            file.read(part.start, data);
            decoder.decode(data, out).is_ok()
        })
    });
    if !decoded {
        out.fill(0);
    }
}

/// Finds the next valid MP3 frame sync from `start` with matching `sample_rate` and `channels`,
/// confirming a second valid frame header follows to avoid false syncs in payload data.
fn find_mp3_sync(file: &mut File, start: u64, sample_rate: u32, channels: u8) -> Option<u64> {
    let mut buf = [0u8; 2048];
    let limit = file.size();
    let mut base = start;
    for _ in 0..4 {
        if base + 4 > limit {
            return None;
        }
        let n = ((limit - base) as usize).min(buf.len());
        file.read(base, &mut buf[..n]);
        for i in 0..=n - 4 {
            if let Some(hdr) = FrameHeader::parse(&buf[i..i + 4])
                && hdr.sample_rate == sample_rate
                && hdr.channels == channels
            {
                let pos = base + i as u64;
                let next_pos = pos + hdr.frame_bytes as u64;
                if next_pos + 4 <= limit {
                    let mut next_h = [0u8; 4];
                    file.read(next_pos, &mut next_h);
                    if let Some(nh) = FrameHeader::parse(&next_h)
                        && nh.sample_rate == sample_rate
                        && nh.channels == channels
                    {
                        return Some(pos);
                    }
                } else {
                    return Some(pos);
                }
            }
        }
        base += (n - 3) as u64;
    }
    None
}

impl Drop for Track {
    fn drop(&mut self) {
        self.pause();
    }
}
