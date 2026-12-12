//! Sounds of the desktop, and sound files.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sound {
    Startup,
    Shutdown,
    Error,
    Notice,
    Trash,
    Folder,
    Menu,
    Open,
    Close,
    Minimize,
    Maximize,
    Restore,
    Exclamation,
    Asterisk,
    Question,
    /// Something was chosen in a menu.
    Command,
    /// A device was plugged in or out.
    Connect,
    Disconnect,
    /// Somebody logs in or out.
    Logon,
    Logoff,
}

impl Sound {
    /// With their names in sound themes.
    pub const ALL: [(Self, &str); 20] = [
        (Self::Startup, "startup"),
        (Self::Shutdown, "shutdown"),
        (Self::Error, "error"),
        (Self::Notice, "default"),
        (Self::Trash, "trash"),
        (Self::Folder, "folder"),
        (Self::Menu, "menu"),
        (Self::Open, "open"),
        (Self::Close, "close"),
        (Self::Minimize, "minimize"),
        (Self::Maximize, "maximize"),
        (Self::Restore, "restore"),
        (Self::Exclamation, "exclamation"),
        (Self::Asterisk, "asterisk"),
        (Self::Question, "question"),
        (Self::Command, "command"),
        (Self::Connect, "connect"),
        (Self::Disconnect, "disconnect"),
        (Self::Logon, "logon"),
        (Self::Logoff, "logoff"),
    ];

    /// Played if a theme does not have this one.
    pub fn substitute(self) -> Option<Self> {
        match self {
            Self::Exclamation | Self::Asterisk | Self::Question => Some(Self::Notice),
            Self::Logon => Some(Self::Startup),
            Self::Logoff => Some(Self::Shutdown),
            _ => None,
        }
    }
}

/// Whether a sound is not in the list of those that are turned off, like `menu,open`.
pub fn is_on(silent: &str, sound: Sound) -> bool {
    let name = Sound::ALL.iter().find(|s| s.0 == sound).map_or("", |s| s.1);
    !silent.split(',').any(|other| other == name)
}

/// Finds a WAV file in a sound theme (`.stheme`, made by `tools/stheme.py`).
pub fn in_theme<'a>(theme: &'a [u8], name: &str) -> Option<&'a [u8]> {
    const ENTRY: usize = 24;
    let rest = theme.strip_prefix(b"HSTHEME1")?;
    let count = u32::from_le_bytes(*rest.first_chunk()?) as usize;
    let entries = rest[4..].as_chunks::<ENTRY>().0.iter().take(count);
    let mut found = entries.filter(|entry| {
        let end = entry[..16].iter().position(|byte| *byte == 0);
        &entry[..end.unwrap_or(16)] == name.as_bytes()
    });
    let [.., a, b, c, d, e, f, g, h] = *found.next()?;
    let start = u32::from_le_bytes([a, b, c, d]) as usize;
    let length = u32::from_le_bytes([e, f, g, h]) as usize;
    theme.get(start..start.checked_add(length)?)
}

/// Samples of 16 bits in a WAV file.
#[derive(Debug, PartialEq, Eq)]
pub struct Wav {
    /// Place of the samples in the file.
    pub start: usize,
    pub bytes: usize,
    pub channels: u16,
    pub rate: u16,
}

impl Wav {
    /// `None` if the file has another format.
    pub fn parse(file: &[u8]) -> Option<Self> {
        let word = |at: usize| Some(u16::from_le_bytes(file.get(at..at + 2)?.try_into().ok()?));
        let long = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
        if file.get(..4)? != b"RIFF" || file.get(8..12)? != b"WAVE" {
            return None;
        }
        let (mut at, mut format) = (12, None);
        loop {
            let (kind, start) = (file.get(at..at + 4)?, at + 8);
            let bytes = long(at + 4)? as usize;
            if kind == b"fmt " {
                let pcm = word(start)? == 1 && word(start + 14)? == 16;
                let rate = u16::try_from(long(start + 4)?).ok()?;
                let channels = word(start + 2)?;
                format = (pcm && matches!(channels, 1 | 2)).then_some((channels, rate));
            } else if kind == b"data" {
                let (channels, rate) = format?;
                return Some(Self {
                    start,
                    bytes: bytes.min(file.len() - start),
                    channels,
                    rate,
                });
            }
            // Parts start at even places.
            at = start.checked_add(bytes)?.checked_add(bytes % 2)?;
        }
    }
}

#[cfg(target_os = "none")]
mod requests {
    use libdelta::delta_abi::{IpcMessage, MSG_SOUND_PLAY, MSG_SOUND_SETTINGS, SVC_SOUNDS};

    use super::Sound;

    fn send(msg: &IpcMessage) {
        if let Ok(port) = libdelta::service_lookup(SVC_SOUNDS) {
            let _ = libdelta::port_send(port, msg);
        }
    }

    /// Plays a sound while the program goes on, if the user has not turned it off.
    pub fn play(sound: Sound) {
        send(&IpcMessage::from_bytes(MSG_SOUND_PLAY, &[sound as u8]));
    }

    /// Plays a sound even if it is turned off.
    pub fn test(sound: Sound) {
        send(&IpcMessage::from_bytes(MSG_SOUND_PLAY, &[sound as u8, 1]));
    }

    /// The volume, the theme or the sounds that are turned off have changed.
    pub fn settings_changed() {
        send(&IpcMessage::new(MSG_SOUND_SETTINGS));
    }
}

#[cfg(target_os = "none")]
pub use requests::{play, settings_changed, test};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_sounds_in_themes() {
        let mut theme = [0; 40];
        theme[..8].copy_from_slice(b"HSTHEME1");
        theme[8] = 1;
        theme[12..16].copy_from_slice(b"open");
        (theme[28], theme[32], theme[37]) = (36, 4, 7);
        assert_eq!(in_theme(&theme, "open"), Some(&[0, 7, 0, 0][..]));
        assert_eq!(in_theme(&theme, "ope"), None);
        theme[32] = 5;
        assert_eq!(in_theme(&theme, "open"), None);
        assert_eq!(in_theme(b"RIFF", "open"), None);
    }

    #[test]
    fn sounds_can_be_turned_off() {
        assert!(is_on("", Sound::Menu));
        assert!(is_on("command,minimize", Sound::Menu));
        assert!(!is_on("command,menu", Sound::Menu));
        assert!(!is_on("command,menu", Sound::Command));
    }

    #[test]
    fn finds_the_samples() {
        let mut file = [0; 60];
        file[..4].copy_from_slice(b"RIFF");
        file[8..16].copy_from_slice(b"WAVEfmt ");
        file[16] = 16;
        (file[20], file[22], file[34]) = (1, 2, 16);
        file[24..26].copy_from_slice(&44_100u16.to_le_bytes());
        file[36..40].copy_from_slice(b"data");
        file[40] = 200;
        let wav = Wav {
            start: 44,
            bytes: 16,
            channels: 2,
            rate: 44_100,
        };
        assert_eq!(Wav::parse(&file), Some(wav));
        file[34] = 8;
        assert_eq!(Wav::parse(&file), None);
        assert_eq!(Wav::parse(&file[..30]), None);
    }
}
