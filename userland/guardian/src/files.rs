//! The open files that a program run as the system gets from the one that asks: `DELTA_FDS` (see
//! `libdelta-posix`, `files.rs`).
//!
//! Files are opened again by their path, then with the rights of the system. So only those are passed
//! on that the account could open itself; otherwise `sudo echo x > /some/file` would write where the
//! account may not, although only `echo x` was shown.

use core::fmt::{self, Write};

use crate::Buffer;

/// Input, output and errors. Others stay with the caller, as with `sudo` elsewhere.
const PASSED: usize = 3;
/// `O_ACCMODE`, `O_CREAT`, `O_TRUNC` and `O_APPEND` of `fcntl.h`.
const WRITES: u32 = 3 | 0o100 | 0o1000 | 0o2000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Refused {
    /// A file that the account may not open, or something that cannot be passed on.
    File,
    NoRoom,
}

impl From<fmt::Error> for Refused {
    fn from(_: fmt::Error) -> Self {
        Self::NoRoom
    }
}

/// Writes those of the descriptors in `text` that the program gets. `may` tells whether the account
/// may open a path (`true`: to write).
pub fn pass(
    text: &str,
    may: impl Fn(&str, bool) -> bool,
    out: &mut impl Write,
) -> Result<(), Refused> {
    let mut passed = [false; PASSED];
    for (fd, what) in entries(text) {
        let mut chars = what.chars();
        let kind = chars.next().ok_or(Refused::File)?;
        let rest = chars.as_str();
        let good = match kind {
            // The terminal, and `/dev/null`, `/dev/zero` and `/dev/random`.
            't' | 'n' | 'z' | 'r' => rest.is_empty(),
            'p' | 'u' => ends(what).next().is_some(),
            // The same as one before it.
            'd' => number(rest).is_some_and(|other| other < fd && passed[other]),
            'f' | 'o' => file(rest, &may).is_some(),
            _ => false,
        };
        if !good {
            return Err(Refused::File);
        }
        write!(out, "{fd}={what};")?;
        passed[fd] = true;
    }
    Ok(())
}

/// Those of the first [`PASSED`] descriptors that are open.
fn entries(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let entries = text.split(';').filter_map(|entry| entry.split_once('='));
    entries.filter_map(|(fd, what)| Some((number(fd).filter(|fd| *fd < PASSED)?, what)))
}

/// Only digits, so that everybody reads the same.
fn number(text: &str) -> Option<usize> {
    let digits = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    text.parse().ok().filter(|_| digits)
}

/// `<flags>:<path>`, or `<flags>,<place>,<note or ->:<path>`.
fn file(text: &str, may: &impl Fn(&str, bool) -> bool) -> Option<()> {
    let (numbers, name) = text.split_once(':')?;
    let flags = number(numbers.split(',').next()?)?;
    // `%25` and `%3B` stand for `%` and `;`.
    let mut path = Buffer::<256>::default();
    let mut rest = name;
    while let Some(c) = rest.chars().next() {
        let (c, used) = match c {
            '%' if rest.starts_with("%25") => ('%', 3),
            '%' if rest.starts_with("%3B") => (';', 3),
            c => (c, c.len_utf8()),
        };
        path.write_char(c).ok()?;
        rest = &rest[used..];
    }
    let path = path.as_str();
    let plain = path.starts_with('/') && !path.split('/').any(|part| part == "..");
    let writes = u32::try_from(flags).ok()? & WRITES != 0;
    (plain && may(path, writes)).then_some(())
}

/// The ends of pipes (number, and whether it is for writing) of all descriptors that a program gets.
/// They belong to it as soon as it runs.
pub fn passed_ends(text: &str) -> impl Iterator<Item = (u32, bool)> {
    entries(text).flat_map(|(_, what)| ends(what))
}

/// The ends that belong to one entry: a pipe, a pair, or the note with the place in a shared file.
fn ends(what: &str) -> impl Iterator<Item = (u32, bool)> + use<> {
    let id = |text: &str| number(text).and_then(|id| u32::try_from(id).ok());
    let found = || {
        let kind = what.chars().next()?;
        let rest = &what[kind.len_utf8()..];
        let waits = rest.strip_suffix('n').unwrap_or(rest);
        Some(match kind {
            'p' => match waits.strip_suffix('w') {
                Some(rest) => [Some((id(rest)?, true)), None],
                None => [Some((id(waits.strip_suffix('r')?)?, false)), None],
            },
            'u' => {
                let (read, write) = waits.split_once(',')?;
                [Some((id(read)?, false)), Some((id(write)?, true))]
            }
            'f' => {
                let note = id(rest.split_once(':')?.0.split(',').nth(2)?)?;
                [Some((note, false)), Some((note, true))]
            }
            _ => return None,
        })
    };
    found().unwrap_or([None, None]).into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The account may read everything and write below `/user`.
    fn passed(text: &str) -> Result<String, Refused> {
        let mut out = String::new();
        let may = |path: &str, writes: bool| !writes || path.starts_with("/user/");
        pass(text, may, &mut out).map(|()| out)
    }

    #[test]
    fn the_first_three_go_on() {
        let all = "0=t;1=p3w;2=d1;3=p4r;4=s1;63=f577,0,-:/system/x;";
        assert_eq!(passed(all).as_deref(), Ok("0=t;1=p3w;2=d1;"));
        assert_eq!(passed(""), Ok(String::new()));
        let kinds = "0=u3,4n;1=n;2=r;";
        assert_eq!(passed(kinds).as_deref(), Ok(kinds));
    }

    #[test]
    fn files_need_the_rights_of_the_account() {
        for good in [
            "0=f0,12,-:/system/a;",
            "1=f577,0,7:/user/a%3Bb%25;",
            "1=o1089:/user/x;",
        ] {
            assert_eq!(passed(good).as_deref(), Ok(good));
        }
        for bad in [
            "1=f577,0,-:/system/a;",
            "1=o1:/system/a;",
            // Reading only, but it would empty the file or make one.
            "0=f512,0,-:/system/a;",
            "0=o64:/system/a;",
            "1=o1:/user/../system/a;",
            "1=o1:system/a;",
            "1=o1:/%75ser/../x;",
            "1=o-1:/user/a;",
            "1=o+1:/system/a;",
            "1=o4294967297:/system/a;",
            "1=f1;",
        ] {
            assert_eq!(passed(bad), Err(Refused::File), "{bad}");
        }
    }

    #[test]
    fn other_things_stay() {
        for bad in [
            "0=s3;",
            "0=l3;",
            "0=m3;",
            "1=d2;2=t;",
            "1=d1;",
            "1=d0;",
            "0=;",
            "0=p3;",
            "0=px",
        ] {
            assert_eq!(passed(bad), Err(Refused::File), "{bad}");
        }
    }

    #[test]
    fn ends_of_pipes_are_found() {
        let text = "0=p3r;1=u5,6n;2=f577,0,7:/user/p9w;3=p8w;";
        let ends: Vec<_> = passed_ends(text).collect();
        assert_eq!(
            ends,
            [(3, false), (5, false), (6, true), (7, false), (7, true)]
        );
        assert_eq!(passed_ends("0=t;1=n;2=f0,0,-:/x;").count(), 0);
    }
}
