//! The command that somebody wants to run as the system: what it says, how it is shown, and what the
//! program gets.

use core::fmt::{self, Write};

use delta_abi::START_INFO_MAX;

use crate::Buffer;

/// Where programs with a name but no path come from. The caller has no say in it (`PATH`).
pub const PROGRAMS: &str = "/system/bin";
/// Programs that are many commands, with a list of their names in `<program>.applets`.
pub const TOOLS: [&str; 3] = [
    "/system/bin/busybox",
    "/system/bin/nettools",
    "/system/bin/systools",
];
/// The home folder of what runs as the system. That of the account could make it do something else,
/// as with `.bashrc`.
pub const HOME: &str = "/system/root";
/// Longest path of a program or folder.
pub const PATH_MAX: usize = 255;

/// Arguments and variables, as at `START_INFO`.
#[derive(Clone, Copy, Debug)]
pub struct Command<'a> {
    arguments: &'a str,
    variables: &'a str,
}

impl<'a> Command<'a> {
    /// `None` for anything but texts that end with a zero byte, with an empty one after the
    /// arguments and another one after the variables.
    pub fn read(info: &'a [u8]) -> Option<Self> {
        let text = core::str::from_utf8(info).ok()?;
        let (arguments, rest) = text.split_once("\0\0")?;
        let variables = match rest {
            "\0" => "",
            rest => rest.split_once("\0\0")?.0,
        };
        let found = Self {
            arguments,
            variables,
        };
        (!found.name().is_empty()).then_some(found)
    }

    /// What was typed first.
    pub fn name(&self) -> &'a str {
        self.arguments.split('\0').next().unwrap_or("")
    }

    /// The arguments after the name.
    pub fn rest(&self) -> impl Iterator<Item = &'a str> + use<'a> {
        self.arguments.split('\0').skip(1)
    }

    /// All variables, with zero bytes between them.
    pub fn variables(&self) -> &'a str {
        self.variables
    }

    pub fn variable(&self, name: &str) -> Option<&'a str> {
        let mut all = self.variables.split('\0');
        all.find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
    }

    /// The folder in which it runs.
    pub fn folder(&self) -> &'a str {
        self.variable("PWD").unwrap_or("/")
    }

    /// Writes the path of the program if a path was typed, without `.` and `..`. `false` for a mere
    /// name, which is looked for in [`PROGRAMS`].
    pub fn path(&self, out: &mut impl Write) -> Result<bool, fmt::Error> {
        if !self.name().contains('/') {
            return Ok(false);
        }
        join(self.folder(), self.name(), out).map(|()| true)
    }

    /// Writes the command as somebody would type it. Characters that cannot be seen, or that look
    /// like others, are written as numbers, so that nothing hides in it.
    pub fn show(&self, out: &mut impl Write) -> fmt::Result {
        show(self.name(), out)?;
        self.rest().try_for_each(|argument| {
            out.write_char(' ')?;
            show(argument, out)
        })
    }
}

/// Writes `path`, seen from `folder`, from `/` on.
pub fn join(folder: &str, path: &str, out: &mut impl Write) -> fmt::Result {
    const DEEPEST: usize = 32;
    let folder = if path.starts_with('/') { "" } else { folder };
    let mut parts = [""; DEEPEST];
    let mut count = 0_usize;
    for part in folder.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => count = count.saturating_sub(1),
            part => {
                *parts.get_mut(count).ok_or(fmt::Error)? = part;
                count += 1;
            }
        }
    }
    if count == 0 {
        return out.write_char('/');
    }
    let length: usize = parts[..count].iter().map(|part| part.len() + 1).sum();
    if length > PATH_MAX {
        return Err(fmt::Error);
    }
    parts[..count]
        .iter()
        .try_for_each(|part| write!(out, "/{part}"))
}

/// Whether everybody reads the character as what it is, and the fonts have it.
fn clear(c: char) -> bool {
    c == ' ' || c.is_ascii_graphic() || "ąćęłńóśźżĄĆĘŁŃÓŚŹŻ".contains(c)
}

/// Writes one argument, in quotes if a shell would need them.
pub fn show(argument: &str, out: &mut impl Write) -> fmt::Result {
    let plain = |c: char| clear(c) && (c.is_alphanumeric() || "_-./:=@%+,~".contains(c));
    if !argument.is_empty() && argument.chars().all(plain) {
        return out.write_str(argument);
    }
    out.write_char('\'')?;
    for c in argument.chars() {
        match c {
            '\\' | '\'' => write!(out, "\\{c}")?,
            c if clear(c) => out.write_char(c)?,
            c => write!(out, "\\u{{{:x}}}", u32::from(c))?,
        }
    }
    out.write_char('\'')
}

/// Whether a variable of the caller may go on to the program, which it cannot make do something
/// else.
fn harmless(name: &str, value: &str) -> bool {
    match name {
        // Programs read a file if there is a path in it.
        "TERMCAP" => !value.starts_with('/'),
        "TERM" | "LANG" | "COLUMNS" | "LINES" => value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.@".contains(c)),
        _ => false,
    }
}

/// What the program finds at `START_INFO`.
pub type Start = Buffer<START_INFO_MAX>;

/// For the program at `program`. `tool`: it is one of [`TOOLS`], which reads the name of the command
/// from its arguments. `account` has asked. `files` are the descriptors that it gets. An error if
/// there is no room.
pub fn start(
    command: &Command,
    program: &str,
    tool: bool,
    account: &str,
    files: &str,
) -> Result<Start, fmt::Error> {
    let mut start = Start::default();
    let out = &mut start;
    write!(out, "{program}\0")?;
    if tool {
        write!(out, "{}\0", command.name())?;
    }
    for argument in command.rest() {
        write!(out, "{argument}\0")?;
    }
    write!(out, "\0PATH={PROGRAMS}\0HOME={HOME}\0")?;
    write!(out, "SHELL={PROGRAMS}/bash\0SUDO_USER={account}\0")?;
    for name in ["TERM", "TERMCAP", "LANG", "COLUMNS", "LINES"] {
        if let Some(value) = command.variable(name).filter(|v| harmless(name, v)) {
            write!(out, "{name}={value}\0")?;
        }
    }
    write!(out, "PWD=")?;
    join("/", command.folder(), out)?;
    // Without it, a program uses the terminal.
    if !files.is_empty() {
        write!(out, "\0DELTA_FDS={files}")?;
    }
    write!(out, "\0\0")?;
    Ok(start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(info: &str) -> String {
        let mut text = String::new();
        let command = Command::read(info.as_bytes()).expect("a command");
        command.show(&mut text).expect("strings have room");
        text
    }

    fn joined(folder: &str, path: &str) -> Option<String> {
        let mut text = String::new();
        join(folder, path, &mut text).ok().map(|()| text)
    }

    #[test]
    fn reads_what_the_kernel_gives_programs() {
        let info = b"rm\0-r\0/system/x y\0\0PWD=/user/a\0LANG=pl\0\0";
        let command = Command::read(info).expect("a command");
        assert_eq!(command.name(), "rm");
        assert_eq!(command.rest().collect::<Vec<_>>(), ["-r", "/system/x y"]);
        assert_eq!(command.folder(), "/user/a");
        assert_eq!(command.variable("LANG"), Some("pl"));
        assert_eq!(command.variable("LAN"), None);
        let bare = Command::read(b"ls\0\0\0").expect("no variables");
        assert_eq!((bare.folder(), bare.rest().count()), ("/", 0));
        for wrong in [
            &b""[..],
            b"ls",
            b"ls\0",
            b"\0\0\0",
            b"\0ls\0\0\0",
            b"ls\0\0PWD=/",
            b"l\xFF\0\0\0",
        ] {
            assert!(Command::read(wrong).is_none(), "{wrong:?}");
        }
    }

    #[test]
    fn nothing_hides_in_what_is_shown() {
        assert_eq!(shown("ls\0-l\0/user/żółw\0\0\0"), "ls -l /user/żółw");
        assert_eq!(
            shown("sh\0-c\0rm -r /; echo 'x'\0\0\0"),
            r"sh -c 'rm -r /; echo \'x\''"
        );
        // A new line, a text from right to left, a Cyrillic `а`, and one that only looks like a
        // number.
        assert_eq!(
            shown("sh\0a\nb\0\u{202E}cba\0\u{430}\0\\u{a}\0\0\0"),
            r"sh 'a\u{a}b' '\u{202e}cba' '\u{430}' '\\u{a}'"
        );
        assert_eq!(shown("e\x1B[2J\0\0\0"), r"'e\u{1b}[2J'");
    }

    #[test]
    fn paths_are_made_simple() {
        let long = "x/".repeat(40);
        for (folder, path, result) in [
            ("/user/a", "./run", Some("/user/a/run")),
            ("/user/a", "../../system//bin/x", Some("/system/bin/x")),
            ("/user/a", "/../../bin/./x", Some("/bin/x")),
            ("/", "..", Some("/")),
            ("/", &long, None),
            ("/", &"y".repeat(300), None),
        ] {
            assert_eq!(joined(folder, path).as_deref(), result);
        }
        let mut path = String::new();
        let command = Command::read(b"bin/x\0\0PWD=/user\0\0").expect("a command");
        assert_eq!(command.path(&mut path), Ok(true));
        assert_eq!(path, "/user/bin/x");
        let command = Command::read(b"x\0\0PWD=/user\0\0").expect("a command");
        assert_eq!(command.path(&mut path), Ok(false));
    }

    #[test]
    fn the_program_gets_what_was_shown_and_only_harmless_variables() {
        let info = b"tool\0a b\0\0PATH=/user/bin\0BASH_ENV=/user/x\0HOME=/user/a\0PWD=/user/a/../b\0\
            LANG=pl_PL\0TERM=../x\0TERMCAP=/user/x\0LD_PRELOAD=x\0DELTA_FDS=0=ofoo\0SUDO_USER=x\0\0";
        let command = Command::read(info).expect("a command");
        let made = start(&command, "/system/bin/tool", false, "bob", "0=t;").expect("room");
        assert_eq!(
            made.as_str(),
            "/system/bin/tool\0a b\0\0PATH=/system/bin\0HOME=/system/root\0\
             SHELL=/system/bin/bash\0SUDO_USER=bob\0LANG=pl_PL\0PWD=/user/b\0DELTA_FDS=0=t;\0\0"
        );
        let again = Command::read(made.as_bytes()).expect("the same form");
        assert_eq!(again.rest().collect::<Vec<_>>(), ["a b"]);
        let made = start(&command, TOOLS[0], true, "bob", "").expect("room");
        assert!(
            made.as_bytes()
                .starts_with(b"/system/bin/busybox\0tool\0a b\0\0")
        );
        // Too much, but only with the variables of Guardian.
        let long = format!("x\0{}\0\0\0", "y".repeat(START_INFO_MAX - 6));
        let command = Command::read(long.as_bytes()).expect("a command");
        assert!(start(&command, "/x", false, "bob", "").is_err());
    }
}
