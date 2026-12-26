//! Where the files of programs made for Linux are, for the desktop and the program Linux. The layer
//! that runs them is `lin-compat`.

#[cfg(target_os = "none")]
use libdelta::{Result, fs};

use crate::Text;

/// The layer itself, which a package brings.
pub const PROGRAM: &str = "/system/bin/linux";
/// Has the folder in its first line if it is not [`USUAL`]. Only administrators change `/system`.
pub const SETTING: &str = "/system/etc/linux-root";
pub const USUAL: &str = "/user/linux";
/// Inside the system: what `linux -f` runs.
pub const FULL: &str = "/usr/local/sbin/debian-full";
/// [`crate::client::Window::argument`] of the Terminal: the rest is what [`PROGRAM`] gets.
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

/// Uses another folder from now on.
#[cfg(target_os = "none")]
pub fn set_root(path: &str) -> Result<()> {
    let mut line = Text::<100>::from(path);
    line.push_str("\n");
    fs::write(SETTING, line.as_bytes())
}

/// Whether a folder has a Linux system.
#[cfg(target_os = "none")]
pub fn is_system(root: &str) -> bool {
    let mut path = Text::<128>::from(root);
    path.push_str("/etc");
    let etc = fs::stat(&path).is_ok_and(|stat| stat.is_dir);
    let mut path = Text::<128>::from(root);
    path.push_str("/usr/bin");
    etc && fs::stat(&path).is_ok_and(|stat| stat.is_dir)
}

/// Whether programs made for Linux can run.
#[cfg(target_os = "none")]
pub fn is_ready() -> bool {
    fs::stat(PROGRAM).is_ok() && is_system(&root())
}

/// What a `.desktop` file says about a program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry<'a> {
    pub name: &'a str,
    /// Its command, for a shell.
    pub command: Text<160>,
    /// It needs a terminal.
    pub terminal: bool,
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
    fn reads_desktop_files() {
        let text = "[Desktop Entry]\nType=Application\nName=Clock\nName[pl]=Zegar\n\
                    Exec=xclock -d %U\nTerminal=false\n[Desktop Action new]\nName=New\nExec=no\n";
        let found = entry(text, true).unwrap();
        assert_eq!((found.name, &*found.command), ("Zegar", "xclock -d"));
        assert_eq!(entry(text, false).unwrap().name, "Clock");
        assert!(entry("[Desktop Entry]\nType=Link\nName=a\nExec=b\n", false).is_none());
        let hidden = text.replace("Terminal=false", "NoDisplay=true");
        assert!(entry(&hidden, false).is_none());
        assert_eq!(&*without_fields("date +%%H %f").unwrap(), "date +%H");
    }
}
