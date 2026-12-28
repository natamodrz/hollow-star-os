//! Whole folders: counts, copies and removes them.

use core::fmt::Write;

use libdelta::delta_abi::errno;
use libdelta::fs::Batch;
use libdelta::{Result, fs};
use libdelta_ui::Text;

use crate::{Failure, Step, Watch};

/// Longest path that is used. Programs for Linux do not see longer ones.
const PATH: usize = 240;
pub type Path = Text<PATH>;

/// Is there while something is missing in a system.
const MARK: &str = ".copying";

pub fn joined(folder: &str, name: &str) -> Result<Path> {
    if folder.len() + 1 + name.len() > PATH {
        return Err(errno::EINVAL);
    }
    let mut path = Path::from(folder);
    let _ = write!(path, "/{name}");
    Ok(path)
}

/// Calls `visit` with the name of each entry of a folder, and whether it is a folder.
pub fn each(folder: &str, mut visit: impl FnMut(&str, bool) -> Result<()>) -> Result<()> {
    let list = fs::list(folder)?;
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
fn count(folder: &str) -> Result<u64> {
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

/// Makes a folder and those above it.
pub fn make_way(path: &str) -> Result<()> {
    let above = path.match_indices('/').skip(1).map(|(place, _)| place);
    for end in above.chain([path.len()]) {
        if fs::stat(&path[..end]).is_err() {
            fs::make_dir(&path[..end])?;
        }
    }
    Ok(())
}

/// Says that the system in `root` is not complete.
pub fn mark(root: &str) -> Result<()> {
    fs::write(&joined(root, MARK)?, b"This system is not complete.\n")
}

pub fn unmark(root: &str) -> Result<()> {
    fs::remove(&joined(root, MARK)?)
}

pub fn is_marked(root: &str) -> bool {
    joined(root, MARK).is_ok_and(|path| fs::stat(&path).is_ok())
}

/// Copies a whole system.
pub fn copy(from: &str, to: &str, watch: Watch) -> core::result::Result<(), Failure> {
    let inside = |path: &str, folder: &str| {
        let rest = path.strip_prefix(folder);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    if inside(to, from) || inside(from, to) {
        return Err(Failure::Path);
    }
    let all = count(from)?;
    make_way(to)?;
    mark(to)?;
    let mut batch = Batch::new()?;
    let mut part = 0;
    copy_folder(from, to, &mut batch, &mut || {
        part += 1;
        watch(Step::Copy { part, all })
    })?;
    batch.finish()?;
    unmark(to)?;
    Ok(fs::sync()?)
}

fn copy_folder(
    from: &str,
    to: &str,
    batch: &mut Batch,
    next: &mut dyn FnMut() -> bool,
) -> Result<()> {
    each(from, |name, is_folder| {
        let (source, target) = (joined(from, name)?, joined(to, name)?);
        if is_folder {
            batch.make_dir(&target)?;
            return copy_folder(&source, &target, batch, next);
        }
        copy_file(&source, &target, batch)?;
        next().then_some(()).ok_or(errno::EINTR)
    })
}

pub fn copy_file(from: &str, to: &str, batch: &mut Batch) -> Result<()> {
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
        batch.write_part(to, at as u64, &part)?;
    }
    Ok(())
}

/// Removes a whole system.
pub fn remove(root: &str, watch: Watch) -> core::result::Result<(), Failure> {
    let all = count(root)?;
    // If it is stopped, nobody uses what is left.
    mark(root)?;
    let mut batch = Batch::new()?;
    let mut part = 0;
    each(root, |name, is_folder| match is_folder {
        true => remove_folder(&joined(root, name)?, &mut batch, &mut || {
            part += 1;
            watch(Step::Remove { part, all })
        }),
        false if name == MARK => Ok(()),
        false => batch.remove(&joined(root, name)?),
    })?;
    batch.remove(&joined(root, MARK)?)?;
    batch.remove(root)?;
    Ok(batch.finish()?)
}

fn remove_folder(path: &str, batch: &mut Batch, next: &mut dyn FnMut() -> bool) -> Result<()> {
    each(path, |name, is_folder| {
        let inside = joined(path, name)?;
        if is_folder {
            return remove_folder(&inside, batch, next);
        }
        batch.remove(&inside)?;
        next().then_some(()).ok_or(errno::EINTR)
    })?;
    batch.remove(path)
}
