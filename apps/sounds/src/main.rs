#![no_std]
#![no_main]

//! Plays the sounds of the desktop (`svc.sounds`), so that nobody waits for the disk.

use core::fmt::Write;

use libdelta::delta_abi::{
    AUDIO_STEREO, AudioPacket, IpcMessage, MSG_AUDIO_PLAY_PCM_SHM, MSG_AUDIO_PLAY_TONE,
    MSG_AUDIO_SET_VOL, MSG_SOUND_PLAY, SVC_AUDIO, SVC_SOUNDS, errno, pack_msg, unpack_msg,
};
use libdelta::{
    Result, fs, port_call, port_create, port_recv, service_lookup, service_register, sleep,
};
use libdelta_ui::sound::{Sound, Wav};
use libdelta_ui::{Text, settings};

/// Used without sound files: frequencies that play together, and how long.
const TONES: [(Sound, [u16; 3], u16); 4] = [
    (Sound::Startup, [262, 392, 659], 2200),
    (Sound::Shutdown, [196, 294, 392], 1500),
    (Sound::Error, [165, 196, 0], 350),
    (Sound::Notice, [880, 1320, 0], 450),
];

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    serve().map_or(1, |()| 0)
}

fn serve() -> Result<()> {
    let port = port_create(16)?;
    service_register(SVC_SOUNDS, port)?;
    let audio = find_audio()?;
    let mut scheme = load(audio);
    play(audio, &scheme, Sound::Startup);
    loop {
        let msg = port_recv(port)?;
        if msg.tag != MSG_SOUND_PLAY {
            scheme = load(audio);
            continue;
        }
        let number = msg.payload().first().copied();
        let mut sounds = Sound::ALL.iter().map(|s| s.0);
        if let Some(sound) = sounds.find(|s| Some(*s as u8) == number) {
            play(audio, &scheme, sound);
        }
    }
}

/// The driver may still be busy with its device.
fn find_audio() -> Result<usize> {
    for _ in 0..30 {
        if let Ok(port) = service_lookup(SVC_AUDIO) {
            return Ok(port);
        }
        sleep(100);
    }
    Err(errno::ENODEV)
}

/// Uses the settings, and returns the name of the chosen sounds.
fn load(audio: usize) -> Text<32> {
    let text = settings::load();
    let mut request = AudioPacket::EMPTY;
    let volume = settings::get(&text, "vol").and_then(|v| v.parse().ok());
    request.volume = volume.unwrap_or(80);
    let _ = port_call(audio, &pack_msg(MSG_AUDIO_SET_VOL, &request));
    settings::sounds(&text)
}

fn play(audio: usize, scheme: &str, sound: Sound) {
    let _ = match scheme {
        "off" => Ok(()),
        "tones" => play_tones(audio, sound),
        scheme => play_file(audio, scheme, sound),
    };
}

fn play_tones(audio: usize, sound: Sound) -> Result<()> {
    let tones = TONES.iter().find(|tones| tones.0 == sound);
    let (_, notes, length) = tones.ok_or(errno::ENOENT)?;
    for note in notes.iter().filter(|note| **note > 0) {
        let mut request = AudioPacket::EMPTY;
        request.freq_hz = *note;
        request.duration_ms = *length;
        port_call(audio, &pack_msg(MSG_AUDIO_PLAY_TONE, &request))?;
    }
    Ok(())
}

fn play_file(audio: usize, scheme: &str, sound: Sound) -> Result<()> {
    let name = Sound::ALL.iter().find(|s| s.0 == sound).map_or("", |s| s.1);
    let mut path = Text::<64>::default();
    let _ = write!(path, "{}/{scheme}/{name}.wav", settings::SOUNDS);
    let mut file = fs::read(&path)?;
    let wav = Wav::parse(&file).ok_or(errno::EINVAL)?;
    // Some sounds start with seconds of silence.
    let samples = file[wav.start..wav.start + wav.bytes].as_chunks::<2>().0;
    let is_quiet = |sample: &&[u8; 2]| i16::from_le_bytes(**sample).unsigned_abs() < 40;
    let quiet = samples.iter().take_while(is_quiet).count() / 2 * 4;
    let bytes = wav.bytes - quiet;
    // The driver expects the samples at the start.
    file.copy_within(wav.start + quiet..wav.start + wav.bytes, 0);
    file.allow(audio)?;
    let mut request = AudioPacket::EMPTY;
    request.shm_id = file.id() as u64;
    request.sample_count = bytes as u32 / 2;
    request.freq_hz = wav.rate;
    let mut msg: IpcMessage = pack_msg(MSG_AUDIO_PLAY_PCM_SHM, &request);
    msg.flags = if wav.channels == 2 { AUDIO_STEREO } else { 0 };
    let reply = unpack_msg::<AudioPacket>(&port_call(audio, &msg)?).ok_or(errno::EIO)?;
    match reply.status {
        0 => Ok(()),
        code => Err(code as isize),
    }
}
