//! Settings of the user, as `key=value` lines that Deck understands too.

use crate::Text;

pub type Settings = Text<1024>;

/// Normal size of the icons in the dock.
pub const DOCK_ICON: i32 = 34;

/// Size of the icons in the dock, which the user chooses in percent.
pub fn dock_icon(settings: &str) -> i32 {
    let percent = get(settings, "dock_size").and_then(|value| value.parse().ok());
    DOCK_ICON * percent.unwrap_or(100).clamp(100, 200) / 100
}

/// Game mode: the wallpaper stands still, nothing is blurred, and animations get fewer frames,
/// so that games have the processor.
pub fn game_mode(settings: &str) -> bool {
    get(settings, "game") == Some("1")
}

/// Value of a setting.
pub fn get<'a>(settings: &'a str, key: &str) -> Option<&'a str> {
    let mut pairs = settings.lines().filter_map(|line| line.split_once('='));
    pairs.find(|(k, _)| k.trim() == key).map(|(_, v)| v.trim())
}

/// Changes one setting and keeps the others.
pub fn set(settings: &str, key: &str, value: &str) -> Settings {
    let mut new = Settings::default();
    let other = |line: &&str| line.split_once('=').is_none_or(|(k, _)| k.trim() != key);
    for part in settings.lines().filter(other).flat_map(|l| [l, "\n"]) {
        new.push_str(part);
    }
    for part in [key, "=", value, "\n"] {
        new.push_str(part);
    }
    new
}

#[cfg(target_os = "none")]
mod file {
    use libdelta::{Result, fs};

    use super::{Settings, get};
    use crate::{Text, i18n, theme, wallpaper};

    const FILE: &str = "/user/config/os.cfg";
    /// Directories with sound themes. Those of the user come first.
    pub const THEMES: [&str; 2] = ["/user/sounds", "/system/sounds"];

    /// Reads the settings and uses their language, colors and wallpaper. They are empty if there are none yet.
    pub fn load() -> Settings {
        let file = fs::read(FILE);
        let text = file.as_deref().map(core::str::from_utf8);
        let settings = match text {
            Ok(Ok(text)) => Settings::from(text),
            _ => Settings::default(),
        };
        i18n::set_polish(get(&settings, "lang") == Some("pl"));
        let color = get(&settings, "accent").and_then(|color| color.parse().ok());
        theme::set_scheme(color.unwrap_or(0));
        theme::set_aurora(get(&settings, "theme") == Some("aurora"));
        theme::set_aurora_color(wallpaper::color(&settings).into());
        wallpaper::use_picture(wallpaper::Picture::new(&settings));
        settings
    }

    /// Whether F2 opens the ★ menu.
    pub fn menu_key(settings: &str) -> bool {
        get(settings, "menu_key") != Some("0")
    }

    /// The sounds that are part of the system.
    const STANDARD: &str = "Freedesktop";

    /// Chosen sounds of the desktop: `off`, [`STANDARD`] or a theme in [`THEMES`].
    pub fn sounds(settings: &str) -> Text<32> {
        match get(settings, "sounds") {
            // `tones` was the standard before 0.7.76.
            Some("tones") => Text::from(STANDARD),
            Some(name) => Text::from(name),
            None => sound_choices()[1].unwrap_or(Text::from(STANDARD)),
        }
    }

    /// [`STANDARD`] first, and then the themes in [`THEMES`].
    pub fn sound_choices() -> [Option<Text<32>>; 5] {
        let mut choices = [None; 5];
        choices[0] = Some(Text::from(STANDARD));
        for dir in THEMES {
            let list = fs::list(dir);
            let text = list.as_deref().map_or(Ok(""), core::str::from_utf8);
            for line in text.unwrap_or("").lines() {
                let name = line.split_once(']').map_or("", |part| part.1.trim_start());
                let Some((name, _)) = name.rsplit_once(".stheme") else {
                    continue;
                };
                let name = Some(Text::from(name));
                if !choices.contains(&name)
                    && let Some(free) = choices.iter_mut().find(|choice| choice.is_none())
                {
                    *free = name;
                }
            }
        }
        let count = choices.iter().flatten().count();
        choices[1..count].sort_unstable_by(|a, b| a.as_deref().cmp(&b.as_deref()));
        choices
    }

    pub fn save(settings: &str) -> Result<()> {
        let _ = fs::make_dir("/user/config");
        fs::write(FILE, settings.as_bytes())
    }

    /// The values that Settings shows as the defaults and goes back to, from
    /// [`super::DEFAULTS`]. Empty without the file.
    pub fn defaults() -> Settings {
        let file = fs::read(super::DEFAULTS);
        match file.as_deref().map(core::str::from_utf8) {
            Ok(Ok(text)) => Settings::from(text),
            _ => Settings::default(),
        }
    }
}

/// Default values of settings, as `key=value` lines. On the disk it comes from
/// `userland/libdelta-ui/defaults.cfg`, so that they are changed there and not in the code.
pub const DEFAULTS: &str = "/system/config/defaults.cfg";

#[cfg(target_os = "none")]
pub use file::{THEMES, defaults, load, menu_key, save, sound_choices, sounds};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_one_setting() {
        let text = set("lang=en\nvol=80\n", "lang", "pl");
        assert_eq!(&*text, "vol=80\nlang=pl\n");
        assert_eq!(get(&text, "vol"), Some("80"));
        assert_eq!(get(&text, "la"), None);
    }
}
