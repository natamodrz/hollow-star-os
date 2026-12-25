//! Copies a Linux system to another folder.

use core::fmt::Write;

use libdelta::delta_abi::errno;
use libdelta::fs::Batch;
use libdelta::{Result, fs};
use libdelta_ui::Text;

/// Longest path that is copied.
const PATH: usize = 240;
type Path = Text<PATH>;

/// Is there while the copy is not complete.
pub const MARK: &str = "/.copying";
/// A list that is longer may miss something.
const FULL_LIST: usize = 64 * 1024 - 256;

pub fn joined(folder: &str, name: &str) -> Result<Path> {
    if folder.len() + 1 + name.len() > PATH {
        return Err(errno::EINVAL);
    }
    let mut path = Path::from(folder);
    let _ = write!(path, "/{name}");
    Ok(path)
}

/// Calls `visit` with the name of each entry of a folder, and whether it is a folder.
fn each(folder: &str, mut visit: impl FnMut(&str, bool) -> Result<()>) -> Result<()> {
    let list = fs::list(folder)?;
    if list.len() > FULL_LIST {
        return Err(errno::EINVAL);
    }
    let text = core::str::from_utf8(&list).map_err(|_| errno::EIO)?;
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("[DIR]") {
            let name = name.trim_start().trim_end_matches('/');
            if name != "." && name != ".." {
                visit(name, true)?;
            }
        } else if let Some(name) = line.strip_prefix("[FILE]") {
            let name = name.trim_start();
            visit(name.rsplit_once(" (").map_or(name, |(name, _)| name), false)?;
        }
    }
    Ok(())
}

/// Number of files in a folder and in those below it.
pub fn count(folder: &str) -> Result<usize> {
    let mut files = 0;
    each(folder, |name, is_folder| {
        files += match is_folder {
            true => count(&joined(folder, name)?)?,
            false => 1,
        };
        Ok(())
    })?;
    Ok(files)
}

/// Copies everything. `done` hears about each file, and `false` stops the copy.
pub fn all(from: &str, to: &str, done: &mut impl FnMut() -> bool) -> Result<()> {
    if fs::stat(to).is_err() {
        make_way(to)?;
    }
    let mut mark = Path::from(to);
    mark.push_str(MARK);
    fs::write(&mark, b"This copy is not complete.\n")?;
    let mut batch = Batch::new()?;
    folder(from, to, &mut batch, done)?;
    batch.finish()?;
    fs::remove(&mark)
}

/// Makes a folder and those above it.
fn make_way(path: &str) -> Result<()> {
    for (place, _) in path.match_indices('/').skip(1) {
        let above = &path[..place];
        if fs::stat(above).is_err() {
            fs::make_dir(above)?;
        }
    }
    fs::make_dir(path)
}

fn folder(from: &str, to: &str, batch: &mut Batch, done: &mut impl FnMut() -> bool) -> Result<()> {
    each(from, |name, is_folder| {
        let (source, target) = (joined(from, name)?, joined(to, name)?);
        if is_folder {
            batch.make_dir(&target)?;
            return folder(&source, &target, batch, done);
        }
        file(&source, &target, batch)?;
        match done() {
            true => Ok(()),
            false => Err(errno::EINTR),
        }
    })
}

fn file(from: &str, to: &str, batch: &mut Batch) -> Result<()> {
    let size = fs::stat(from)?.size;
    if size == 0 {
        return batch.write(to, &[]);
    }
    if size <= fs::PART {
        return batch.write(to, &fs::read(from)?);
    }
    // The folder of the file may still be missing.
    batch.finish()?;
    fs::create(to, size as u64)?;
    for at in (0..size).step_by(fs::PART) {
        let part = fs::read_part(from, at as u64, fs::PART.min(size - at))?;
        fs::write_part(to, at as u64, &part)?;
    }
    Ok(())
}
