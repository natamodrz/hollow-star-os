//! Which applications may use the network.
//!
//! An application is what the desktop started: everything that it starts itself belongs to it, whatever
//! the names of those programs are (`libdelta::process_app`). The rules are in the file [`RULES`],
//! which only the system may change. The network server (`drivers/drv-net`) follows them.

use core::fmt::{self, Write};

/// One line each: `new=allow`, `new=ask` or `new=block` for applications without a rule of their own,
/// `allow=<application>` and `block=<application>`.
pub const RULES: &str = "/system/guardian/firewall";
/// Most bytes of the file.
pub const RULES_MAX: usize = 16 * 1024;
/// The terminal, in which everything can run.
pub const TERMINAL: &str = "Terminal";
/// In front of the names of programs made for Linux.
pub const LINUX: &str = "linux:";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Rule {
    #[default]
    Allow,
    Ask,
    Block,
}

impl Rule {
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "allow" => Some(Self::Allow),
            "ask" => Some(Self::Ask),
            "block" => Some(Self::Block),
            _ => None,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Ask => "ask",
            Self::Block => "block",
        }
    }
}

/// The text of [`RULES`].
#[derive(Clone, Copy, Default)]
pub struct Rules<'a>(pub &'a str);

impl<'a> Rules<'a> {
    fn lines(self) -> impl Iterator<Item = (&'a str, &'a str)> {
        self.0.lines().filter_map(|line| line.split_once('='))
    }

    /// For applications without a rule. Something that nobody understands does not open the network.
    pub fn new_ones(self) -> Rule {
        let mut lines = self.lines().filter(|(key, _)| *key == "new");
        lines.next().map_or(Rule::Allow, |(_, word)| {
            Rule::parse(word).unwrap_or(Rule::Ask)
        })
    }

    /// The applications that have a rule: whether they may use the network.
    pub fn all(self) -> impl Iterator<Item = (&'a str, bool)> {
        self.lines().filter_map(|(key, app)| match key {
            "allow" => Some((app, true)),
            "block" => Some((app, false)),
            _ => None,
        })
    }

    /// The rule that somebody made for `app`. Blocking wins.
    pub fn own(self, app: &str) -> Option<bool> {
        let mut found = self.all().filter(|(name, _)| *name == app);
        found
            .next()
            .map(|(_, first)| first && found.all(|(_, allow)| allow))
    }

    /// What happens when `app` wants to use the network.
    pub fn of(self, app: &str) -> Rule {
        match self.own(app) {
            Some(true) => Rule::Allow,
            Some(false) => Rule::Block,
            // Update and the others belong to the system, which could do without the network server.
            None if is_system(app) => Rule::Allow,
            None => self.new_ones(),
        }
    }

    /// Writes the rules with another one for new applications.
    pub fn with_new(self, rule: Rule, out: &mut impl Write) -> fmt::Result {
        writeln!(out, "new={}", rule.word())?;
        self.copy(|key, _| key != "new", out)
    }

    /// Writes the rules with another one for `app`, or without one.
    pub fn with(self, app: &str, allow: Option<bool>, out: &mut impl Write) -> fmt::Result {
        self.copy(|key, name| key == "new" || name != app, out)?;
        match allow {
            Some(true) => writeln!(out, "allow={app}"),
            Some(false) => writeln!(out, "block={app}"),
            None => Ok(()),
        }
    }

    fn copy(self, stays: impl Fn(&str, &str) -> bool, out: &mut impl Write) -> fmt::Result {
        let mut lines = self.lines().filter(|(key, value)| stays(key, value));
        lines.try_for_each(|(key, value)| writeln!(out, "{key}={value}"))
    }
}

/// Whether `app` can stand in a rule.
pub fn is_app(app: &str) -> bool {
    !app.is_empty() && app.len() <= delta_abi::APP_NAME && !app.chars().any(char::is_control)
}

/// Whether `app` is a part of the system that only does what it was made for.
pub fn is_system(app: &str) -> bool {
    let of_system = !app.contains('/') || app.starts_with("/system/");
    of_system && !app.is_empty() && app != TERMINAL && !app.starts_with(LINUX)
}

/// The name of `app` for people, such as `Wget` for `/user/apps/Wget.hsapp`.
pub fn title(app: &str) -> &str {
    let app = app.strip_prefix(LINUX).unwrap_or(app);
    let app = app.strip_suffix("/exec").unwrap_or(app);
    let name = app.rsplit('/').next().unwrap_or(app);
    name.strip_suffix(".hsapp").unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WGET: &str = "/user/apps/Wget.hsapp";
    const TEXT: &str = "new=ask\nallow=Terminal\nblock=/user/apps/Wget.hsapp\nblock=Update\n";

    #[test]
    fn follows_the_rules() {
        let rules = Rules(TEXT);
        assert_eq!(rules.of(TERMINAL), Rule::Allow);
        assert_eq!(rules.of(WGET), Rule::Block);
        assert_eq!(rules.of("/user/apps/wget.hsapp"), Rule::Ask);
        assert_eq!(rules.of("Update"), Rule::Block);
        // The system goes on without a rule, but not somebody who only has its name.
        assert_eq!(rules.of("Settings"), Rule::Allow);
        assert_eq!(rules.of("/system/tray/tray-update"), Rule::Allow);
        assert_eq!(rules.of("/user/apps/Settings.hsapp"), Rule::Ask);
        assert_eq!(rules.of("linux:Settings"), Rule::Ask);
        assert_eq!(rules.of(""), Rule::Ask);
        assert_eq!(rules.all().count(), 3);
    }

    #[test]
    fn everything_is_allowed_without_rules() {
        assert_eq!(Rules("").of(WGET), Rule::Allow);
        assert_eq!(Rules("").of(TERMINAL), Rule::Allow);
        // Damaged, and both at once.
        assert_eq!(Rules("new=x\n").of(WGET), Rule::Ask);
        let both = format!("allow={WGET}\nblock={WGET}\n");
        assert_eq!(Rules(&both).of(WGET), Rule::Block);
    }

    #[test]
    fn changes_one_rule_at_a_time() {
        let mut out = String::new();
        Rules(TEXT).with(WGET, Some(true), &mut out).unwrap();
        assert_eq!(Rules(&out).of(WGET), Rule::Allow);
        assert_eq!(Rules(&out).own("Update"), Some(false));
        assert_eq!(Rules(&out).new_ones(), Rule::Ask);
        let mut less = String::new();
        Rules(&out).with(WGET, None, &mut less).unwrap();
        assert_eq!(Rules(&less).own(WGET), None);
        let mut block = String::new();
        Rules(&less).with_new(Rule::Block, &mut block).unwrap();
        assert_eq!(Rules(&block).of(WGET), Rule::Block);
        assert_eq!(block.matches("new=").count(), 1);
        assert_eq!(Rules(&block).own(TERMINAL), Some(true));
    }

    #[test]
    fn names_are_one_line() {
        assert!(is_app(WGET) && is_app("linux:Firefox"));
        assert!(!is_app("a\nallow=b") && !is_app("") && !is_app(&"x".repeat(97)));
        assert_eq!(title(WGET), "Wget");
        assert_eq!(title("/user/apps/Wget.hsapp/exec"), "Wget");
        assert_eq!(title("linux:xterm"), "xterm");
        assert_eq!(title(TERMINAL), "Terminal");
    }
}
