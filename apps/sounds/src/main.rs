#![no_std]
#![no_main]

//! Plays the sounds of the desktop (`svc.sounds`), so that nobody waits for the disk.

use core::fmt::Write;

use libdelta::delta_abi::{
    AUDIO_STEREO, AudioPacket, IpcMessage, MSG_AUDIO_PLAY_PCM_SHM, MSG_AUDIO_PLAY_TONE,
    MSG_AUDIO_SET_VOL, MSG_AUDIO_STOP, MSG_SOUND_PLAY, SVC_AUDIO, SVC_SOUNDS, errno, pack_msg,
    unpack_msg,
};
use libdelta::{
    Result, Shm, fs, port_call, port_create, port_recv, service_lookup, service_register, sleep,
};
use libdelta_ui::sound::{self, Sound, Wav};
use libdelta_ui::{Text, settings};

/// Used without sound files: frequencies that play together, and how long.
const TONES: [(Sound, [u16; 3], u16); 6] = [
    (Sound::Startup, [262, 392, 659], 2200),
    (Sound::Shutdown, [196, 294, 392], 1500),
    (Sound::Logon, [392, 587, 988], 1300),
    (Sound::Logoff, [247, 330, 494], 1000),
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
    let mut theme = load(audio, None);
    // The sound of the start belongs to the first account that logs in.
    let mut started = false;
    let mut last = Sound::Startup;
    loop {
        let msg = port_recv(port)?;
        if msg.tag != MSG_SOUND_PLAY {
            theme = load(audio, Some(theme));
            continue;
        }
        let number = msg.payload().first().copied();
        let mut sounds = Sound::ALL.iter().map(|s| s.0);
        if let Some(sound) = sounds.find(|s| Some(*s as u8) == number) {
            let sound = match sound {
                Sound::Startup if started => continue,
                Sound::Startup | Sound::Logon if !started => {
                    started = true;
                    Sound::Startup
                }
                sound => sound,
            };
            // Many copies of a sound at once would be very loud.
            if sound == last {
                let _ = port_call(audio, &IpcMessage::new(MSG_AUDIO_STOP));
            }
            last = sound;
            play(audio, &theme, sound);
        }
    }
}

/// Chosen sounds.
struct Theme {
    name: Text<32>,
    volume: u8,
    /// Stays in memory, so that sounds never wait for the disk.
    file: Option<Shm>,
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

/// Uses the settings.
fn load(audio: usize, old: Option<Theme>) -> Theme {
    let text = settings::load();
    let mut request = AudioPacket::EMPTY;
    let volume = settings::get(&text, "vol").and_then(|v| v.parse().ok());
    // Never suddenly loud if the settings cannot be read.
    let known = old.as_ref().map_or(50, |old| old.volume);
    let volume = volume.unwrap_or(known);
    request.volume = volume;
    let _ = port_call(audio, &pack_msg(MSG_AUDIO_SET_VOL, &request));

    let name = settings::sounds(&text);
    if let Some(old) = old.filter(|old| old.name == name) {
        return Theme { volume, ..old };
    }
    let file = settings::THEMES.iter().find_map(|dir| {
        let mut path = Text::<64>::default();
        let _ = write!(path, "{dir}/{}.stheme", &*name);
        fs::read(&path).ok()
    });
    Theme { name, volume, file }
}

fn play(audio: usize, theme: &Theme, sound: Sound) {
    let play = |sound| match &theme.file {
        Some(file) => play_file(audio, file, sound),
        None if &*theme.name == "off" => Ok(()),
        None => play_tones(audio, sound),
    };
    if play(sound).is_err()
        && let Some(sound) = sound.substitute()
    {
        let _ = play(sound);
    }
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

fn play_file(audio: usize, theme: &[u8], sound: Sound) -> Result<()> {
    let name = Sound::ALL.iter().find(|s| s.0 == sound).map_or("", |s| s.1);
    let file = sound::in_theme(theme, name).ok_or(errno::ENOENT)?;
    let wav = Wav::parse(file).ok_or(errno::EINVAL)?;
    let mut samples = Shm::new(wav.bytes)?;
    samples[..wav.bytes].copy_from_slice(&file[wav.start..wav.start + wav.bytes]);
    samples.allow(audio)?;
    let mut request = AudioPacket::EMPTY;
    request.shm_id = samples.id() as u64;
    request.sample_count = wav.bytes as u32 / 2;
    request.freq_hz = wav.rate;
    let mut msg: IpcMessage = pack_msg(MSG_AUDIO_PLAY_PCM_SHM, &request);
    msg.flags = if wav.channels == 2 { AUDIO_STEREO } else { 0 };
    let reply = unpack_msg::<AudioPacket>(&port_call(audio, &msg)?).ok_or(errno::EIO)?;
    match reply.status {
        0 => Ok(()),
        code => Err(code as isize),
    }
}
