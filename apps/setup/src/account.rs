//! The first account, which gets the files that were in `/user` before.

use libdelta::delta_abi::{VFS_MAX_PATH, errno};
use libdelta::{Result, fs, println};
use libdelta_ui::accounts::{self as people, Change};
use vfs_core::accounts;

/// Makes the account `name` for an administrator, moves the files of the user into its folder,
/// and logs in. The file server makes the folder with the settings chosen so far. Goes on with an
/// account that was made before but whose files were not all moved, if the password is right.
pub fn create(name: &str, password: &str) -> Result<()> {
    let old = fs::read(accounts::FILE).ok();
    let old = old
        .as_deref()
        .and_then(|t| core::str::from_utf8(t).ok())
        .unwrap_or("");
    let only = accounts::all(old).all(|account| account.name == name);
    let admin = true;
    if accounts::find(old, name).is_some() {
        fs::log_in(name, password)?;
        // `/user` must be the folder of nobody while the files are moved.
        fs::log_out()?;
    } else {
        people::change(name, Change::Add { admin, password })?;
    }
    if only {
        move_files(name, old);
    }
    fs::log_in(name, password)
}

/// Moves everything that belongs to the user into the folder of the account. What cannot be moved
/// stays where it is, because the account works without it too.
fn move_files(name: &str, accounts_text: &str) {
    let Ok(list) = fs::list("/user") else { return };
    let list = core::str::from_utf8(&list).unwrap_or("");
    let others = accounts::Names::read(accounts_text);
    for entry in list.lines().filter_map(entry_name) {
        let stays = accounts::SHARED.contains(&entry)
            || matches!(entry, "config" | "lost+found")
            || entry == name
            || others.contains(entry);
        if stays {
            continue;
        }
        let from = Path::new("/user").join(entry);
        let to = Path::new("/user").join(name).join(entry);
        if let Err(code) = move_entry(&from, &to) {
            println!("{} was not moved: error {code}", from.as_str());
        }
    }
}

/// Moves a file or folder. If there is such a folder already, like the empty `desktop` of a new
/// account, everything inside goes into it.
fn move_entry(from: &Path, to: &Path) -> Result<()> {
    if from.len > VFS_MAX_PATH || to.len > VFS_MAX_PATH {
        return Err(errno::EINVAL);
    }
    let moved = fs::rename(from.as_str(), to.as_str());
    let both = |path: &Path| fs::stat(path.as_str()).is_ok_and(|entry| entry.is_dir);
    if moved.is_ok() || !both(from) || !both(to) {
        return moved;
    }
    let list = fs::list(from.as_str())?;
    let mut result = Ok(());
    for entry in core::str::from_utf8(&list).unwrap_or("").lines() {
        if let Some(entry) = entry_name(entry) {
            result = result.and(move_entry(&from.join(entry), &to.join(entry)));
        }
    }
    // Only an empty folder can be removed.
    result.and_then(|()| fs::remove(from.as_str()))
}

/// Name in a line of a folder list: `[DIR]  name/` or `[FILE] name (12 B)`.
pub fn entry_name(line: &str) -> Option<&str> {
    if let Some(name) = line.strip_prefix("[DIR]  ") {
        return Some(name.trim_end_matches('/'));
    }
    let name = line.strip_prefix("[FILE] ")?;
    Some(name.rsplit_once(" (").map_or(name, |(name, _)| name))
}

/// A path that may become longer than the file server takes.
#[derive(Clone, Copy)]
struct Path {
    bytes: [u8; 2 * VFS_MAX_PATH],
    len: usize,
}

impl Path {
    fn new(start: &str) -> Self {
        let mut path = Self {
            bytes: [0; _],
            len: 0,
        };
        path.push(start);
        path
    }

    /// This path and `/part`.
    fn join(mut self, part: &str) -> Self {
        self.push("/");
        self.push(part);
        self
    }

    fn push(&mut self, part: &str) {
        let end = (self.len + part.len()).min(self.bytes.len());
        self.bytes[self.len..end].copy_from_slice(&part.as_bytes()[..end - self.len]);
        self.len = end;
    }

    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}
