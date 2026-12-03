//! Settings of the user, as `key=value` lines that Plus understands too.

use crate::Text;

pub type Settings = Text<1024>;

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
    use crate::{i18n, theme};

    const FILE: &str = "/user/config/os.cfg";

    /// Reads the settings and uses their language and color. They are empty if there are none yet.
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
        settings
    }

    pub fn save(settings: &str) -> Result<()> {
        let _ = fs::make_dir("/user/config");
        fs::write(FILE, settings.as_bytes())
    }
}

#[cfg(target_os = "none")]
pub use file::{load, save};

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
