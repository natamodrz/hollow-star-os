//! The first account, which gets the files that were in `/user` before.

use libdelta::{Result, fs, uptime_ms};
use vfs_core::accounts;

/// Makes the account `name` for an administrator, moves the files of the user into its folder,
/// and logs in.
pub fn create(name: &str, password: &str) -> Result<()> {
    let old = fs::read(accounts::FILE).ok();
    let old = old
        .as_deref()
        .and_then(|t| core::str::from_utf8(t).ok())
        .unwrap_or("");
    let first = accounts::all(old).next().is_none();
    let line = accounts::line(name, true, password, seed());
    let mut file = [0; 4096];
    let len = accounts::change(old, name, Some(&line), &mut file);
    fs::write(accounts::FILE, &file[..len])?;

    let mut folder = Path::new("/user/");
    folder.push(name);
    if fs::stat(folder.as_str()).is_err() {
        fs::make_dir(folder.as_str())?;
    }
    if first {
        move_files(name, old)?;
    }
    copy_settings(name)?;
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

/// The account starts with the settings that were chosen so far.
fn copy_settings(name: &str) -> Result<()> {
    let mut folder = Path::new("/user/");
    folder.push(name);
    folder.push("/config");
    if fs::stat(folder.as_str()).is_err() {
        fs::make_dir(folder.as_str())?;
    }
    let Ok(list) = fs::list("/user/config") else {
        return Ok(());
    };
    let list = core::str::from_utf8(&list).unwrap_or("");
    for line in list.lines().filter(|line| line.starts_with("[FILE]")) {
        let Some(file) = entry_name(line) else {
            continue;
        };
        let mut from = Path::new("/user/config/");
        from.push(file);
        let mut to = folder;
        to.push("/");
        to.push(file);
        if fs::stat(to.as_str()).is_err() {
            fs::write(to.as_str(), &fs::read(from.as_str())?)?;
        }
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

/// Differs every time: the time since the start and the counter of the processor.
fn seed() -> u64 {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::_rdtsc;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::_rdtsc;
    // SAFETY: reading the time stamp counter has no effect on memory; every supported processor
    // has the instruction.
    let counter = unsafe { _rdtsc() };
    counter ^ uptime_ms().rotate_left(32)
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
