//! The switch in the kernel, and what `linux` reads from the settings (`read_settings` in
//! lin-compat/src/main.c).

use core::fmt::Write;

use libdelta::{Result, fs};
use libdelta_ui::Text;
use vfs_core::linux::{SETTINGS, is_on, value};

/// What can be chosen for all programs.
pub struct Choice {
    pub key: &'static str,
    /// The first one is what programs get without settings.
    pub values: [&'static str; 2],
    pub about: &'static str,
}

/// Places in [`CHOICES`].
pub const GRAPHICS: usize = 0;
pub const FILES: usize = 1;
pub const USER: usize = 2;
pub const MISSING: usize = 3;

pub const CHOICES: [Choice; 4] = [
    Choice {
        key: "graphics",
        values: ["auto", "mesa"],
        about: "the fastest OpenGL that there is, or always that of the Linux system (Mesa)",
    },
    Choice {
        key: "files",
        values: ["all", "own"],
        about: "programs see all files, or only those of their system and your folder",
    },
    Choice {
        key: "user",
        values: ["own", "root"],
        about: "programs see your account or user 0, which gives them no rights",
    },
    Choice {
        key: "missing",
        values: ["quiet", "tell"],
        about: "whether programs tell which system calls are missing",
    },
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Programs may run, also after a restart.
    pub on: bool,
    /// For each of [`CHOICES`] whether it has the second value.
    pub second: [bool; CHOICES.len()],
}

impl Options {
    pub fn read() -> Self {
        let file = fs::read(SETTINGS).ok();
        let text = file.as_deref().and_then(|f| core::str::from_utf8(f).ok());
        let text = text.unwrap_or("");
        Self {
            on: is_on(text),
            second: CHOICES.map(|choice| value(text, choice.key) == Some(choice.values[1])),
        }
    }

    /// The value of one of [`CHOICES`].
    pub fn value(&self, choice: usize) -> &'static str {
        CHOICES[choice].values[usize::from(self.second[choice])]
    }

    pub fn save(&self) -> Result<()> {
        let mut text = Text::<160>::default();
        let _ = writeln!(text, "on={}", u8::from(self.on));
        for (i, choice) in CHOICES.iter().enumerate() {
            let _ = writeln!(text, "{}={}", choice.key, self.value(i));
        }
        let folder = SETTINGS.rsplit_once('/').map_or("", |parts| parts.0);
        crate::files::make_way(folder)?;
        fs::write(SETTINGS, text.as_bytes())
    }
}

/// Whether programs made for Linux can run now.
pub fn is_switched_on() -> bool {
    libdelta::linux_allowed().unwrap_or(false)
}

/// Lets programs made for Linux run or not, also after a restart. Returns whether that was saved: a
/// system that runs from a CD forgets it.
pub fn switch(on: bool) -> Result<bool> {
    fs::allow_linux(on)?;
    let options = Options {
        on,
        ..Options::read()
    };
    Ok(options.save().is_ok())
}
