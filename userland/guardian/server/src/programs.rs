//! Finds the program of a command and reads it into the memory of Guardian.

use core::fmt::Write;

use guardian_core::Buffer;
use guardian_core::command::{self, Command, PATH_MAX, PROGRAMS, TOOLS};
use libdelta::delta_abi::errno;
use libdelta::{Result, Shm, fs};

const ENOEXEC: isize = -8;
const EISDIR: isize = -21;

/// What runs after the answer. It is not read from the disk again.
pub struct Program {
    pub path: Buffer<PATH_MAX>,
    pub elf: Shm,
    /// It is one of [`TOOLS`] and gets the name of the command as an argument.
    pub tool: bool,
}

impl Program {
    /// For lists of processes.
    pub fn name(&self) -> &str {
        let path = self.path.as_str().trim_end_matches("/exec");
        path.rsplit('/').next().unwrap_or(path)
    }

    /// Whether it lies where only administrators can change it.
    pub fn of_system(&self) -> bool {
        self.path.as_str().starts_with("/system/")
    }
}

pub fn find(command: &Command) -> Result<Program> {
    let mut path = Buffer::default();
    let long = |_| errno::EINVAL;
    if command.path(&mut path).map_err(long)? {
        return read(path);
    }
    let name = command.name();
    command::join(PROGRAMS, name, &mut path).map_err(long)?;
    match read(path) {
        Err(errno::ENOENT) => {}
        found => return found,
    }
    for tool in TOOLS {
        let mut list = Buffer::<PATH_MAX>::default();
        write!(list, "{tool}.applets").map_err(long)?;
        let Ok(list) = fs::read(list.as_str()) else {
            continue;
        };
        let text = core::str::from_utf8(&list).unwrap_or("");
        if text.lines().any(|line| line.trim_end() == name) {
            let mut path = Buffer::default();
            path.write_str(tool).map_err(long)?;
            let mut program = read(path)?;
            program.tool = true;
            return Ok(program);
        }
    }
    Err(errno::ENOENT)
}

fn read(mut path: Buffer<PATH_MAX>) -> Result<Program> {
    if fs::stat(path.as_str())?.is_dir {
        if !path.as_str().ends_with(".hsapp") {
            return Err(EISDIR);
        }
        path.write_str("/exec").map_err(|_| errno::EINVAL)?;
    }
    let elf = fs::read(path.as_str())?;
    if !elf.starts_with(b"\x7FELF") {
        return Err(ENOEXEC);
    }
    Ok(Program {
        path,
        elf,
        tool: false,
    })
}
