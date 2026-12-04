#![deny(unsafe_op_in_unsafe_fn)]

//! Shows the DeltaFS partitions of a disk or disk image as a folder: `deltafs <disk> <folder>`.
//! `deltafs --format <partition>` makes an empty partition usable.
//!
//! The file system code is the one of Hollow Star OS. macOS reaches it through its own NFS client,
//! Linux through FUSE. Neither needs an extension or an administrator.

#[cfg(target_os = "linux")]
#[path = "fuse.rs"]
mod mount;
#[cfg(target_os = "macos")]
#[path = "nfs.rs"]
mod mount;
mod tree;

use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::{env, fs, io};

use tree::Tree;

/// Tells the program to do the work instead of starting a copy of itself.
const SERVE: &str = "--serve";
const READY: &str = "ready";
const FORMAT: &str = "--format";

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let result = match &arguments[..] {
        [serve, disk, folder] if serve.as_os_str() == SERVE => {
            let result = serve_disk(disk, folder);
            if let Err(error) = &result {
                // The first copy shows this. It is gone once the disk is open.
                let _ = writeln!(io::stdout(), "{error}");
            }
            return if result.is_ok() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            };
        }
        [format, disk] if format.as_os_str() == FORMAT => tree::format(disk).map_err(Into::into),
        [disk, folder] => start(disk, folder),
        _ => Err(
            "usage: deltafs <disk or disk image> <empty folder>, or deltafs --format <partition>"
                .into(),
        ),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("deltafs: {error}");
            ExitCode::FAILURE
        }
    }
}

type AnyResult = Result<(), Box<dyn std::error::Error>>;

/// Starts a copy that keeps running, and waits until the disk is open.
fn start(disk: &Path, folder: &Path) -> AnyResult {
    let find = |path: &Path| fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()));
    let (disk, folder) = (find(disk)?, find(folder)?);
    if fs::read_dir(&folder)?.next().is_some() {
        return Err(format!("{} is not empty", folder.display()).into());
    }
    let mut server = Command::new(env::current_exe()?)
        .arg(SERVE)
        .args([&disk, &folder])
        .current_dir("/")
        // Ctrl+C in the terminal must not stop it.
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let output = server.stdout.take().expect("it is a pipe");
    let mut answer = String::new();
    BufReader::new(output).read_line(&mut answer)?;
    if answer.trim() != READY {
        server.wait()?;
        return Err(answer.trim().into());
    }
    println!("{} is open. {}", folder.display(), mount::HOW_TO_CLOSE);
    Ok(())
}

fn serve_disk(disk: &Path, folder: &Path) -> AnyResult {
    mount::run(Tree::open(disk, folder)?, folder, || {
        let _ = writeln!(io::stdout(), "{READY}");
    })
}
