//! Many small changes in one request (`MSG_VFS_BATCH`): installing a package of thousands of files
//! one by one waits for the disk several times for each.

use delta_abi::{BATCH_HEAD, BATCH_MAKE_DIR, BATCH_REMOVE, BATCH_WRITE};

use crate::accounts::{self, Names, PLACE_BYTES, Session};
use crate::disk::{Error, Result, u32_at};

pub enum Step<'a> {
    /// Creates or replaces a file.
    Write(&'a str, &'a [u8]),
    /// Creates a directory unless it exists.
    MakeDir(&'a str),
    /// Removes a file or an empty directory, if it is there.
    Remove(&'a str),
}

/// The steps of a request. Another program can still change them, so each path is copied before it
/// is checked.
pub struct Batch<'a> {
    pub data: &'a [u8],
    /// The folder in `/` that all paths begin with, such as `user`.
    pub mount: &'a str,
    pub session: Option<Session>,
    pub names: Names,
    /// Whether the caller may change this path; the second value tells whether it removes it.
    pub allowed: &'a dyn Fn(&str, bool) -> bool,
}

impl Batch<'_> {
    /// Calls `act` for each step, with its path inside the partition.
    pub fn each(&self, mut act: impl FnMut(Step) -> Result<()>) -> Result<()> {
        let mut rest = self.data;
        while !rest.is_empty() {
            let (head, after) = rest.split_at_checked(BATCH_HEAD).ok_or(Error::BadName)?;
            let kind = u32_at(head, 0);
            let path_len = u32_at(head, 4) as usize;
            let (path, after) = after.split_at_checked(path_len).ok_or(Error::BadName)?;
            let (data, after) = after
                .split_at_checked(u32_at(head, 8) as usize)
                .ok_or(Error::BadName)?;
            rest = after;

            let mut copy = [0; PLACE_BYTES];
            let copy = copy.get_mut(..path_len).ok_or(Error::BadName)?;
            copy.copy_from_slice(path);
            let path = core::str::from_utf8(copy).map_err(|_| Error::BadName)?;
            if !(self.allowed)(path, kind == BATCH_REMOVE) {
                return Err(Error::Denied);
            }
            let inside = path.trim_start_matches('/').strip_prefix(self.mount);
            let inside = inside.and_then(|path| path.strip_prefix('/'));
            let inside = inside.ok_or(Error::BadName)?;
            let mut buffer = [0; PLACE_BYTES];
            let inside = match self.mount {
                "user" => accounts::place(self.session.as_ref(), &self.names, inside, &mut buffer),
                _ => inside,
            };
            act(match kind {
                BATCH_WRITE => Step::Write(inside, data),
                BATCH_MAKE_DIR => Step::MakeDir(inside),
                BATCH_REMOVE => Step::Remove(inside),
                _ => return Err(Error::BadName),
            })?;
        }
        Ok(())
    }
}
