//! The first account, which gets the files that were in `/user` before.

use libdelta::{Result, fs};
use libdelta_ui::accounts::{self as people, Change};
use vfs_core::accounts;

/// Makes the account `name` for an administrator, moves the files of the user into its folder,
/// and logs in. The file server makes the folder with the settings chosen so far.
pub fn create(name: &str, password: &str) -> Result<()> {
    let old = fs::read(accounts::FILE).ok();
    let old = old
        .as_deref()
        .and_then(|t| core::str::from_utf8(t).ok())
        .unwrap_or("");
    let first = accounts::all(old).next().is_none();
    let admin = true;
    people::change(name, Change::Add { admin, password })?;
    if first {
        move_files(name, old)?;
    }
    fs::log_in(name, password)
}

/// Moves everything that belongs to the user into the folder of the account.
fn move_files(name: &str, accounts_text: &str) -> Result<()> {
    let list = fs::list("/user")?;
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
        let mut from = Path::new("/user/");
        from.push(entry);
        let mut to = Path::new("/user/");
        to.push(name);
        to.push("/");
        to.push(entry);
        fs::rename(from.as_str(), to.as_str())?;
    }
    Ok(())
}

/// Name in a line of a folder list: `[DIR]  name/` or `[FILE] name (12 B)`.
fn entry_name(line: &str) -> Option<&str> {
    if let Some(name) = line.strip_prefix("[DIR]  ") {
        return Some(name.trim_end_matches('/'));
    }
    let name = line.strip_prefix("[FILE] ")?;
    Some(name.rsplit_once(" (").map_or(name, |(name, _)| name))
}

/// A path of at most 64 bytes, as the file server takes them.
#[derive(Clone, Copy)]
struct Path {
    bytes: [u8; 64],
    len: usize,
}

impl Path {
    fn new(start: &str) -> Self {
        let mut path = Self {
            bytes: [0; 64],
            len: 0,
        };
        path.push(start);
        path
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
