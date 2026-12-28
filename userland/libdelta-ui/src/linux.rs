//! Where the files of programs made for Linux are, for the desktop and the program Linux. The layer
//! that runs them is `lin-compat`.

#[cfg(target_os = "none")]
use libdelta::fs;

use crate::Text;

/// The layer itself. Only computers with 64 bits have it.
pub const PROGRAM: &str = "/system/bin/linux";
/// Has the folder in its first line if it is not [`USUAL`], and other systems in the next ones. Only
/// administrators change `/system`.
pub const SETTING: &str = "/system/etc/linux-root";
pub const USUAL: &str = "/user/linux";
/// [`crate::client::Window::argument`] of the Terminal: the rest is a command for the shell of the
/// system, or options for [`PROGRAM`].
pub const TERMINAL: &str = "linux:";

pub type Root = Text<96>;

/// The folder that Linux programs see as `/`.
#[cfg(target_os = "none")]
pub fn root() -> Root {
    let file = fs::read(SETTING).ok();
    let text = file.as_deref().and_then(|f| core::str::from_utf8(f).ok());
    let line = text.and_then(|text| text.lines().next()).unwrap_or("");
    let path = line.trim_end().trim_end_matches('/');
    Root::from(match path.starts_with('/') {
        true if path.len() <= 96 => path,
        _ => USUAL,
    })
}

/// Whether a folder has a Linux system.
#[cfg(target_os = "none")]
pub fn is_system(root: &str) -> bool {
    ["/etc", "/usr/bin"].iter().all(|folder| {
        let mut path = Text::<128>::from(root);
        path.push_str(folder);
        fs::stat(&path).is_ok_and(|stat| stat.is_dir)
    })
}

/// Whether programs made for Linux can run.
#[cfg(target_os = "none")]
pub fn is_ready() -> bool {
    libdelta::linux_allowed().unwrap_or(false) && is_system(&root())
}

/// What a `.desktop` file says about a program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry<'a> {
    pub name: &'a str,
    /// Its command, for a shell.
    pub command: Text<160>,
    /// It needs a terminal.
    pub terminal: bool,
    /// Name or path of its icon, and the class of its windows. Both may be empty.
    pub icon: &'a str,
    pub class: &'a str,
}

/// Reads a `.desktop` file. `None` if no menu shall show it.
pub fn entry(text: &str, polish: bool) -> Option<Entry<'_>> {
    let mut entry = Entry::default();
    let mut translated = "";
    let (mut inside, mut application) = (false, false);
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
        }
        let Some((key, value)) = line.split_once('=').filter(|_| inside) else {
            continue;
        };
        let value = value.trim_start();
        match key.trim_end() {
            "Type" => application = value == "Application",
            "Name" => entry.name = value,
            "Name[pl]" if polish => translated = value,
            "Terminal" => entry.terminal = value == "true",
            "Icon" => entry.icon = value,
            "StartupWMClass" => entry.class = value,
            "NoDisplay" | "Hidden" if value == "true" => return None,
            "Exec" => entry.command = without_fields(value)?,
            _ => {}
        }
    }
    if !translated.is_empty() {
        entry.name = translated;
    }
    (application && !entry.name.is_empty() && !entry.command.is_empty()).then_some(entry)
}

/// The name of a program in the title of its window, as in `Welcome - Mail — Mozilla Firefox`.
/// `program` has the names that windows give for their program, such as `firefox-esr`, one in a line.
pub fn name_in_title<'a>(title: &'a str, program: &str) -> Option<&'a str> {
    /// Longer ones are rather the name of a page or file.
    const LONGEST: usize = 32;
    let separate = |c: char| !c.is_alphanumeric();
    let means_it = |part: &&str| {
        let known = |word: &str| {
            let mut names = program.split(separate);
            // `org.gnome.gedit` is also the address of a page.
            names.any(|name| {
                let says_much = name.len() > 2 && !["org", "com", "net"].contains(&name);
                says_much && name.eq_ignore_ascii_case(word)
            })
        };
        part.len() <= LONGEST && part.split(separate).any(known)
    };
    let parts = [" — ", " – ", " - "].map(|between| title.rsplit_once(between));
    let mut ends = parts.iter().flatten().map(|(_, end)| end.trim());
    let mut starts = [" — ", " – ", " - "]
        .into_iter()
        .filter_map(|between| Some(title.split_once(between)?.0.trim()));
    let whole = parts.iter().all(Option::is_none).then_some(title.trim());
    ends.find(means_it)
        .or_else(|| starts.find(means_it))
        .or(whole.filter(means_it))
}

/// What a program without a `.desktop` file is called: `org.gnome.gedit` is `Gedit`.
pub fn name_of_class(class: &str) -> Text<40> {
    let last = class.rsplit('.').find(|part| !part.is_empty());
    let mut letters = last.unwrap_or(class).chars();
    let mut name = Text::default();
    letters.next().into_iter().for_each(|first| {
        name.push(first.to_ascii_uppercase());
    });
    name.push_str(letters.as_str());
    name
}

/// The name that the `.desktop` file of a program has for it. `program` as in [`name_in_title`].
#[cfg(target_os = "none")]
pub fn name_in_menu(program: &str) -> Option<Text<40>> {
    let root = root();
    let read = |name: &str| {
        let mut path = Text::<240>::from(&*root);
        path.push_str("/usr/share/applications/");
        path.push_str(name);
        path.push_str(".desktop");
        let file = fs::read(&path).ok()?;
        let entry = entry(core::str::from_utf8(&file).ok()?, crate::i18n::polish())?;
        Some(Text::from(entry.name))
    };
    let names = program
        .lines()
        .filter(|name| !name.is_empty() && !name.contains('/'));
    names.into_iter().find_map(|name| {
        let mut small = Text::<64>::default();
        name.chars().for_each(|c| {
            small.push(c.to_ascii_lowercase());
        });
        read(name).or_else(|| read(&small))
    })
}

/// The command without `%f`, `%U` and similar, which stand for files to open.
fn without_fields(command: &str) -> Option<Text<160>> {
    if command.len() > 160 {
        return None;
    }
    let mut out = Text::<160>::default();
    let mut parts = command.split('%');
    out.push_str(parts.next()?);
    while let Some(part) = parts.next() {
        if part.is_empty() {
            // `%%` is one of them.
            out.push_str("%");
            out.push_str(parts.next().unwrap_or(""));
        } else {
            let mut characters = part.chars();
            characters.next();
            out.push_str(characters.as_str());
        }
    }
    Some(Text::from(out.trim_end()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_program_in_a_title() {
        let firefox = "firefox-esr\nNavigator";
        for title in [
            "Mozilla Firefox",
            "Welcome - Gmail — Mozilla Firefox",
            "A page about firefox - News — Mozilla Firefox",
        ] {
            assert_eq!(name_in_title(title, firefox), Some("Mozilla Firefox"));
        }
        // Without the end, as long titles come.
        assert_eq!(
            name_in_title("A very long title of a page - ", firefox),
            None
        );
        assert_eq!(name_in_title("Welcome - Gmail", firefox), None);
        assert_eq!(name_in_title("ola@star: ~", "XTerm\nxterm"), None);
        assert_eq!(
            name_in_title("Krita - picture.png", "org.kde.krita"),
            Some("Krita")
        );
        assert_eq!(name_in_title("a.org - b", "org.gnome.gedit"), None);
        assert_eq!(name_in_title("Files", ""), None);
        assert_eq!(&*name_of_class("org.gnome.gedit"), "Gedit");
        assert_eq!(&*name_of_class("XTerm"), "XTerm");
        assert_eq!(&*name_of_class(""), "");
    }

    #[test]
    fn reads_desktop_files() {
        let text = "[Desktop Entry]\nType=Application\nName=Clock\nName[pl]=Zegar\n\
                    Exec=xclock -d %U\nTerminal=false\nIcon=clock\n\
                    StartupWMClass=XClock\n[Desktop Action new]\nName=New\nExec=no\n";
        let found = entry(text, true).unwrap();
        assert_eq!((found.name, &*found.command), ("Zegar", "xclock -d"));
        assert_eq!((found.icon, found.class), ("clock", "XClock"));
        assert_eq!(entry(text, false).unwrap().name, "Clock");
        assert!(entry("[Desktop Entry]\nType=Link\nName=a\nExec=b\n", false).is_none());
        let hidden = text.replace("Terminal=false", "NoDisplay=true");
        assert!(entry(&hidden, false).is_none());
        assert_eq!(&*without_fields("date +%%H %f").unwrap(), "date +%H");
    }
}
