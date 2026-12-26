//! Where the systems for programs made for Linux are.

use core::fmt::Write;

use libdelta::{Result, fs};
use libdelta_ui::Text;
use libdelta_ui::linux::{self, Root, SETTING, USUAL};

use crate::files::{self, each, joined};

/// For all systems on the partition of the accounts but the first.
const MORE: &str = "/user/linux-systems";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// Nothing is there.
    #[default]
    Empty,
    /// Installing or removing it was stopped.
    Unfinished,
    Ready,
    /// Something else is there.
    Other,
}

pub fn state(root: &str) -> State {
    if files::is_marked(root) {
        return State::Unfinished;
    }
    if linux::is_system(root) {
        return State::Ready;
    }
    let mut entries = 0;
    let _ = each(root, |_, _| {
        entries += 1;
        Ok(())
    });
    match entries {
        0 => State::Empty,
        _ => State::Other,
    }
}

/// `PRETTY_NAME` of `os-release`.
pub fn name(root: &str) -> Text<48> {
    Text::from(&*about(root, "PRETTY_NAME"))
}

/// A line of `os-release`.
pub(crate) fn about(root: &str, key: &str) -> Text<48> {
    // The one in `etc` is a link to this one.
    for name in ["usr/lib/os-release", "etc/os-release"] {
        let Ok(file) = joined(root, name).and_then(|path| fs::read(&path)) else {
            continue;
        };
        let text = core::str::from_utf8(&file).unwrap_or("");
        let mut lines = text.lines().filter_map(|line| line.split_once('='));
        if let Some((_, value)) = lines.find(|line| line.0 == key) {
            return Text::from(value.trim_matches('"'));
        }
    }
    Text::default()
}

/// Partitions that can have a system, with their free space.
pub struct Partitions {
    list: [(Root, u64); 8],
    count: usize,
}

impl Partitions {
    pub fn now() -> Self {
        let mut all = Self {
            list: Default::default(),
            count: 0,
        };
        let _ = fs::partitions(|part| {
            // FAT32 cannot have all the names that Linux uses.
            if part.writable && !part.kind.starts_with("FAT") && all.count < all.list.len() {
                let path = Root::from(part.path.trim_end_matches('/'));
                all.list[all.count] = (path, part.free_bytes);
                all.count += 1;
            }
        });
        all
    }

    fn all(&self) -> &[(Root, u64)] {
        &self.list[..self.count]
    }

    /// Free space for the folder `path`.
    pub fn free(&self, path: &str) -> Option<u64> {
        let on = |mount: &str| {
            let rest = path.strip_prefix(mount);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        // The longest one that fits is its partition.
        let its = self.all().iter().filter(|(mount, _)| on(mount));
        its.max_by_key(|(mount, _)| mount.len()).map(|part| part.1)
    }

    /// Those besides the one with our system and that of the accounts, which has [`USUAL`].
    fn others(&self) -> impl Iterator<Item = &str> {
        let all = self.all().iter().map(|(mount, _)| &**mount);
        all.filter(|mount| !matches!(*mount, "" | "/user" | "/system" | "/boot"))
    }
}

/// Whether a folder can be the place of a system: a whole path below a partition.
pub fn is_place(path: &str) -> bool {
    path.starts_with('/')
        && path.len() <= 96
        && path.split('/').count() > 2
        && path.split('/').skip(1).all(|part| {
            !matches!(part, "" | "." | "..") && !part.contains(|c: char| c.is_control())
        })
}

/// Calls `visit` with the folder of each system, the one in use first, and with those that may have
/// one by their name.
fn folders(partitions: &Partitions, visit: &mut dyn FnMut(&str)) {
    visit(&linux::root());
    let known = fs::read(SETTING).ok();
    let known = known.as_deref().and_then(|k| core::str::from_utf8(k).ok());
    known.unwrap_or("").lines().for_each(&mut *visit);
    visit(USUAL);
    let mut inside = |folder: &str, start: &str| {
        let _ = each(folder, |name, is_folder| {
            if is_folder && name.starts_with(start) {
                visit(&joined(folder, name)?);
            }
            Ok(())
        });
    };
    inside(MORE, "");
    for mount in partitions.others() {
        inside(mount, "linux");
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct System {
    pub root: Root,
    pub state: State,
    pub name: Text<48>,
}

/// The systems of the computer. The first one is in use, and it may be missing.
pub fn list<const N: usize>(partitions: &Partitions) -> ([System; N], usize) {
    let mut list = [System::default(); N];
    let mut count = 0;
    folders(partitions, &mut |root| {
        let known = list[..count].iter().any(|system| *system.root == *root);
        if known || count == N || !is_place(root) {
            return;
        }
        let state = state(root);
        if count > 0 && matches!(state, State::Empty | State::Other) {
            return;
        }
        list[count] = System {
            root: Root::from(root),
            state,
            name: name(root),
        };
        count += 1;
    });
    (list, count)
}

/// Good places for a new system, whose short name is `id`: one on each partition.
pub fn places<const N: usize>(partitions: &Partitions, id: &str) -> ([Root; N], usize) {
    let mut list = [Root::default(); N];
    let mut count = 0;
    let mut add = |first: &str, folder: &str, start: &str| {
        let mut place = Root::from(first);
        for number in 0.. {
            if matches!(state(&place), State::Empty) {
                break;
            }
            place = Root::from(folder);
            let _ = match number {
                0 => write!(place, "/{start}{id}"),
                _ => write!(place, "/{start}{id}-{}", number + 1),
            };
        }
        if count < N {
            list[count] = place;
            count += 1;
        }
    };
    add(USUAL, MORE, "");
    for mount in partitions.others() {
        let mut first = Root::from(mount);
        first.push_str("/linux");
        add(&first, mount, "linux-");
    }
    (list, count)
}

/// Programs that start from now on see the system in `root`. The others stay known.
pub fn select(root: &str) -> Result<()> {
    write_known(Some(root), "")
}

/// Forgets a system that was removed. If it was in use, another one is used now.
pub fn forget(root: &str) -> Result<()> {
    let used = linux::root();
    let next = match *used == *root {
        false => Some(used),
        true => {
            let (all, count) = list::<16>(&Partitions::now());
            let mut ready = all[..count].iter().filter(|s| s.state == State::Ready);
            ready.find(|s| *s.root != *root).map(|s| s.root)
        }
    };
    write_known(next.as_deref(), root)
}

/// The file of [`SETTING`]: the system in use, then the others.
fn write_known(first: Option<&str>, without: &str) -> Result<()> {
    let mut text = Text::<1500>::default();
    let _ = writeln!(text, "{}", first.unwrap_or(USUAL));
    let old = fs::read(SETTING).ok();
    let old = old.as_deref().and_then(|k| core::str::from_utf8(k).ok());
    for line in old.unwrap_or("").lines() {
        if !text.lines().any(|known| known == line) && line != without {
            let _ = writeln!(text, "{line}");
        }
    }
    let folder = SETTING.rsplit_once('/').map_or("", |parts| parts.0);
    files::make_way(folder)?;
    fs::write(SETTING, text.as_bytes())
}
