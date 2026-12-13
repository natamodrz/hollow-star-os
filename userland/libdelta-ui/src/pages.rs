//! Pages of the Settings and Help programs. Any program can add some, as text files:
//!
//! ```text
//! [Notes|Notatki]
//! icon = notes
//! notes_font = Letters|Litery; text Normal|Zwykłe; mono Same width|Równej szerokości
//! ```
//!
//! Texts are `English|Polish`. Lines with `=` are entries of the page above. In Settings these are
//! the key in the settings file, the title, and the choices with their values, or a range like
//! `0..100 % 80` for a slider, with its unit and a first value for when `/system/config/defaults.cfg` (`settings::DEFAULTS`) has none. In Help they are a key and what it does. A page with the same English name as another one adds to it.

use crate::i18n::tr;

/// The part in the language of the user.
pub fn local(text: &str) -> &str {
    let (english, polish) = text.split_once('|').unwrap_or((text, text));
    tr(english, polish).trim()
}

fn english(text: &str) -> &str {
    text.split('|').next().unwrap_or("").trim()
}

fn title(line: &str) -> Option<&str> {
    line.trim().strip_prefix('[')?.strip_suffix(']')
}

/// Titles of all pages, each one once.
pub fn titles(text: &str) -> impl Iterator<Item = &str> {
    let all = text.lines().filter_map(title).enumerate();
    all.filter_map(move |(i, name)| {
        let mut earlier = text.lines().filter_map(title).take(i);
        let known = earlier.any(|other| english(other) == english(name));
        (!known).then_some(name)
    })
}

/// Keys and values of a page.
pub fn entries<'a>(text: &'a str, page: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
    let mut inside = false;
    text.lines().filter_map(move |line| {
        if let Some(name) = title(line) {
            inside = english(name) == english(page);
        }
        let (key, value) = line.split_once(" = ").filter(|_| inside)?;
        Some((key.trim(), value.trim()))
    })
}

/// Special entries, which describe the page.
pub fn property<'a>(text: &'a str, page: &'a str, key: &str) -> Option<&'a str> {
    let found = entries(text, page).find(|entry| entry.0 == key);
    found.map(|entry| entry.1)
}

/// Entries that are not special.
pub fn visible<'a>(text: &'a str, page: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
    entries(text, page).filter(|entry| !["icon", "needs", "group"].contains(&entry.0))
}

/// Same page, whatever the language.
pub fn same(page: &str, other: &str) -> bool {
    english(page) == english(other)
}

#[cfg(target_os = "none")]
mod file {
    use core::fmt::Write;

    use libdelta::{Result, fs};

    use crate::Text;

    const FOLDERS: [&str; 2] = ["/system/pages", "/user/config/pages"];
    /// Endings of the files with pages.
    pub const SETTINGS: &str = ".settings";
    pub const HELP: &str = ".help";

    /// `built_in` and the pages that programs have added. What does not fit is left out.
    pub fn load<const N: usize>(kind: &str, built_in: &str) -> Text<N> {
        let mut all = Text::from(built_in);
        for folder in FOLDERS {
            let list = fs::list(folder);
            let list = list.as_deref().map_or(Ok(""), core::str::from_utf8);
            for line in list.unwrap_or("").lines() {
                let name = line.split_once(']').map_or("", |part| part.1.trim_start());
                let Some(end) = name.find(kind) else { continue };
                let mut path = Text::<64>::default();
                let _ = write!(path, "{folder}/{}{kind}", &name[..end]);
                if let Ok(data) = fs::read(&path)
                    && let Ok(text) = core::str::from_utf8(&data)
                    && all.len() + text.len() + 1 < N
                {
                    all.push_str("\n");
                    all.push_str(text);
                }
            }
        }
        all
    }

    /// Adds pages to Settings or Help, or replaces those that the program has added before.
    pub fn add(program: &str, kind: &str, text: &str) -> Result<()> {
        let _ = fs::make_dir("/user/config");
        let _ = fs::make_dir(FOLDERS[1]);
        let mut path = Text::<64>::default();
        let _ = write!(path, "{}/{program}{kind}", FOLDERS[1]);
        match fs::read(&path) {
            Ok(old) if *old == *text.as_bytes() => Ok(()),
            _ => fs::write(&path, text.as_bytes()),
        }
    }
}

#[cfg(target_os = "none")]
pub use file::{HELP, SETTINGS, add, load};

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "[A|Ą]\nicon = x\nk = T|t; 1 One\n[B]\nq = 2\n[A]\nm = 3\n";

    #[test]
    fn pages_with_one_name_belong_together() {
        assert!(titles(TEXT).eq(["A|Ą", "B"]));
        assert!(visible(TEXT, "A").eq([("k", "T|t; 1 One"), ("m", "3")]));
        assert_eq!(property(TEXT, "A|Ą", "icon"), Some("x"));
        assert_eq!(property(TEXT, "B", "icon"), None);
        assert_eq!(local("One|Jeden"), "One");
    }
}
