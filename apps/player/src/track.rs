//! One open file, which is read while it plays.

use libdelta::delta_abi::{
    AUDIO_QUEUE, AUDIO_STEREO, AudioPacket, IpcMessage, MSG_AUDIO_PLAY_PCM_SHM, MSG_AUDIO_STATUS,
    MSG_AUDIO_STOP, SVC_AUDIO, errno, pack_msg, unpack_msg,
};
use libdelta::{Result, fs, port_call, service_lookup};
use libdelta_ui::Text;
use libdelta_ui::sound::Wav;

const HEADER: usize = 4096;
/// The driver always has this much.
const AHEAD_MS: u64 = 2000;
const PART_MS: u64 = 1000;
/// Sounds of the driver per millisecond.
const FRAMES: u64 = 48;

pub struct Track {
    path: Text<128>,
    audio: usize,
    wav: Wav,
    bytes: u64,
    /// What the driver had played in total when this would have been at its start.
    start: Option<u64>,
    /// Where to continue.
    paused_at: u64,
    /// End of what the driver has got.
    sent: u64,
}

impl Track {
    pub fn open(path: &str) -> Result<Self> {
        let header = fs::read_part(path, 0, HEADER)?;
        let wav = Wav::parse(&header).ok_or(errno::EINVAL)?;
        let size = header[wav.start - 4..wav.start].first_chunk();
        let size = u32::from_le_bytes(*size.ok_or(errno::EINVAL)?) as usize;
        let room = fs::stat(path)?.size - wav.start;
        Ok(Self {
            path: Text::from(path),
            audio: service_lookup(SVC_AUDIO)?,
            bytes: size.min(room) as u64,
            wav,
            start: None,
            paused_at: 0,
            sent: 0,
        })
    }

    fn frame(&self) -> u64 {
        u64::from(self.wav.channels) * 2
    }

    /// Place in the file after this time.
    fn byte_at(&self, ms: u64) -> u64 {
        (ms * u64::from(self.wav.rate) / 1000 * self.frame()).min(self.bytes)
    }

    /// In milliseconds.
    pub fn length(&self) -> u64 {
        self.bytes / self.frame() * 1000 / u64::from(self.wav.rate.max(1))
    }

    pub fn plays(&self) -> bool {
        self.start.is_some()
    }

    pub fn position(&self) -> u64 {
        let Some(start) = self.start else {
            return self.paused_at;
        };
        let now = self.call(MSG_AUDIO_STATUS, 0, &AudioPacket::EMPTY);
        let played = now.map_or(0, |reply| reply.frames_mixed.wrapping_sub(start));
        (played / FRAMES).min(self.length())
    }

    pub fn play(&mut self) -> Result<()> {
        let now = self.call(MSG_AUDIO_STATUS, 0, &AudioPacket::EMPTY)?;
        self.sent = self.byte_at(self.paused_at);
        // Earlier than the driver has started if the place is far in the file.
        self.start = Some(now.frames_mixed.wrapping_sub(self.paused_at * FRAMES));
        self.send()
    }

    pub fn pause(&mut self) {
        self.paused_at = self.position();
        self.start = None;
        let _ = self.call(MSG_AUDIO_STOP, 0, &AudioPacket::EMPTY);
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

    fn send(&mut self) -> Result<()> {
        let until = self.byte_at(self.position() + AHEAD_MS);
        while self.sent < until {
            let bytes = self.byte_at(PART_MS).min(self.bytes - self.sent);
            let offset = self.wav.start as u64 + self.sent;
            let part = fs::read_part(&self.path, offset, bytes as usize)?;
            part.allow(self.audio)?;
            let mut request = AudioPacket::EMPTY;
            request.shm_id = part.id() as u64;
            request.sample_count = part.len() as u32 / 2;
            request.freq_hz = self.wav.rate;
            let stereo = if self.wav.channels == 2 {
                AUDIO_STEREO
            } else {
                0
            };
            self.call(MSG_AUDIO_PLAY_PCM_SHM, AUDIO_QUEUE | stereo, &request)?;
            self.sent += bytes;
        }
        Ok(())
    }

    fn call(&self, tag: u64, flags: u32, request: &AudioPacket) -> Result<AudioPacket> {
        let mut msg: IpcMessage = pack_msg(tag, request);
        msg.flags = flags;
        let reply: AudioPacket = unpack_msg(&port_call(self.audio, &msg)?).ok_or(errno::EIO)?;
        match reply.status {
            0 => Ok(reply),
            code => Err(code as isize),
        }
    }
}

impl Drop for Track {
    fn drop(&mut self) {
        let _ = self.call(MSG_AUDIO_STOP, 0, &AudioPacket::EMPTY);
    }
}
