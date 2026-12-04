//! Answers requests of the FUSE driver in the Linux kernel (`linux/fuse.h`).

use std::ffi::{c_int, c_void};
use std::fs::File;
use std::io::{self, Read, Write};
use std::mem::size_of_val;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::ptr::null_mut;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::tree::{self, Error, Result, Tree};

pub const HOW_TO_CLOSE: &str =
    "Close it in the file manager or with `fusermount3 -u <folder>` before you unplug the disk.";

const MAX_WRITE: usize = 1 << 20;
const HEADER: usize = 40;
const TRUNCATE: u32 = 0o1000;

pub fn run(
    mut tree: Tree,
    folder: &Path,
    ready: impl FnOnce(),
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let mut driver = connect(folder)?;
    ready();
    let mut request = vec![0; MAX_WRITE + 4096];
    loop {
        let len = match driver.read(&mut request) {
            Ok(len) => len,
            // Somebody took the request back, or there was a signal.
            Err(e) if matches!(e.raw_os_error(), Some(2 | 4 | 11)) => continue,
            Err(_) => break, // The folder was closed.
        };
        let request = Request(&request[..len]);
        let Some(result) = handle(&mut tree, &request) else {
            continue; // It wants no answer.
        };
        let (error, data) = match result {
            Ok(data) => (0, data.0),
            Err(error) => (-linux_error(error), Vec::new()),
        };
        let mut reply = Reply(Vec::new());
        reply.u32(16 + data.len() as u32);
        reply.u32(error as u32);
        reply.u64(request.u64(8));
        reply.0.extend(data);
        let _ = driver.write(&reply.0);
    }
    tree.save_all();
    Ok(())
}

/// Opens the folder with `fusermount3`, which is allowed to do that and sends us the connection.
fn connect(folder: &Path) -> std::result::Result<File, Box<dyn std::error::Error>> {
    let (ours, theirs) = UnixStream::pair()?;
    let mut last_error = None;
    for program in ["fusermount3", "fusermount"] {
        let output = Command::new(program)
            .args(["-o", "fsname=deltafs,subtype=deltafs", "--"])
            .arg(folder)
            .env("_FUSE_COMMFD", "0")
            .stdin(Stdio::from(OwnedFd::from(theirs.try_clone()?)))
            .output();
        match output {
            Ok(output) if output.status.success() => return Ok(receive_file(&ours)?),
            Ok(output) => {
                return Err(String::from_utf8_lossy(&output.stderr)
                    .trim()
                    .to_string()
                    .into());
            }
            Err(error) => last_error = Some(format!("{program}: {error}").into()),
        }
    }
    Err(last_error.expect("there was an attempt"))
}

#[repr(C)]
struct Buffer {
    start: *mut c_void,
    len: usize,
}

#[repr(C)]
struct Message {
    name: *mut c_void,
    name_len: u32,
    buffers: *mut Buffer,
    buffer_count: usize,
    control: *mut c_void,
    control_len: usize,
    flags: c_int,
}

#[repr(C)]
#[derive(Default)]
struct Control {
    len: usize,
    level: c_int,
    kind: c_int,
    file: RawFd,
    _padding: c_int,
}

unsafe extern "C" {
    fn recvmsg(socket: c_int, message: *mut Message, flags: c_int) -> isize;
}

/// Receives an open file from another program.
fn receive_file(socket: &UnixStream) -> io::Result<File> {
    const CLOSE_ON_EXEC: c_int = 0x4000_0000;
    let mut byte = 0u8;
    let mut buffer = Buffer {
        start: (&raw mut byte).cast(),
        len: 1,
    };
    let mut control = Control::default();
    let mut message = Message {
        name: null_mut(),
        name_len: 0,
        buffers: &mut buffer,
        buffer_count: 1,
        control: (&raw mut control).cast(),
        control_len: size_of_val(&control),
        flags: 0,
    };
    // SAFETY: all pointers belong to variables that live longer than the call, with their sizes.
    let len = unsafe { recvmsg(socket.as_raw_fd(), &mut message, CLOSE_ON_EXEC) };
    if len < 0 {
        return Err(io::Error::last_os_error());
    }
    // Level 1 and kind 1 are open files.
    if message.control_len == 0 || (control.level, control.kind) != (1, 1) {
        return Err(io::Error::other("fusermount did not send the connection"));
    }
    // SAFETY: the kernel just created this file for us, so nothing else owns it.
    Ok(unsafe { File::from_raw_fd(control.file) })
}

/// Most numbers are the same as in NFS.
fn linux_error(error: Error) -> i32 {
    match error {
        tree::ENAMETOOLONG => 36,
        tree::ENOTEMPTY => 39,
        tree::ESTALE => 116,
        Error(number) => number as i32,
    }
}

struct Request<'a>(&'a [u8]);

/// Positions count from the beginning of the request. Values that are missing are zero.
impl<'a> Request<'a> {
    fn u32(&self, at: usize) -> u32 {
        let bytes = self.0.get(at..at + 4).and_then(|b| b.try_into().ok());
        u32::from_ne_bytes(bytes.unwrap_or_default())
    }

    fn u64(&self, at: usize) -> u64 {
        let bytes = self.0.get(at..at + 8).and_then(|b| b.try_into().ok());
        u64::from_ne_bytes(bytes.unwrap_or_default())
    }

    /// The text at `at` and the one after it.
    fn names(&self, at: usize) -> Result<(&'a str, &'a str)> {
        let mut names = self
            .0
            .get(at..)
            .unwrap_or_default()
            .split(|byte| *byte == 0);
        let mut name = || std::str::from_utf8(names.next().unwrap_or_default());
        let (Ok(first), Ok(second)) = (name(), name()) else {
            return Err(tree::EINVAL);
        };
        Ok((first, second))
    }
}

#[derive(Default)]
struct Reply(Vec<u8>);

impl Reply {
    fn u32(&mut self, value: u32) {
        self.0.extend(value.to_ne_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.0.extend(value.to_ne_bytes());
    }

    fn attributes(&mut self, tree: &mut Tree, id: u64) -> Result<()> {
        let attributes = tree.attributes(id)?;
        let time = attributes
            .changed
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        for value in [id, attributes.size, attributes.size.div_ceil(512)] {
            self.u64(value);
        }
        for _ in ["read", "changed", "attributes changed"] {
            self.u64(time.as_secs());
        }
        for _ in ["read", "changed", "attributes changed"] {
            self.u32(time.subsec_nanos());
        }
        let mode = if attributes.is_dir {
            0o40_755
        } else {
            0o100_644
        };
        for value in [mode, 1, tree.user, tree.group, 0, 4096, 0] {
            self.u32(value);
        }
        Ok(())
    }

    /// A file that the kernel may remember for a second.
    fn entry(&mut self, tree: &mut Tree, id: u64) -> Result<()> {
        for value in [id, 0, 1, 1, 0] {
            self.u64(value);
        }
        self.attributes(tree, id)
    }
}

/// Returns `None` if the kernel wants no answer.
fn handle(tree: &mut Tree, request: &Request) -> Option<Result<Reply>> {
    const FORGET: u32 = 2;
    const INTERRUPT: u32 = 36;
    const FORGET_MANY: u32 = 42;
    match request.u32(4) {
        FORGET | INTERRUPT | FORGET_MANY => None,
        operation => Some(answer(tree, operation, request)),
    }
}

fn answer(tree: &mut Tree, operation: u32, request: &Request) -> Result<Reply> {
    let id = request.u64(16);
    let mut out = Reply::default();
    match operation {
        // Look up.
        1 => {
            let found = tree.lookup(id, request.names(HEADER)?.0)?;
            out.entry(tree, found)?;
        }
        // Get and set attributes.
        3 | 4 => {
            if operation == 4 {
                let valid = request.u32(HEADER);
                if valid & 1 << 3 != 0 {
                    tree.resize(id, request.u64(HEADER + 16))?;
                    if valid & 1 << 6 == 0 {
                        tree.save(id)?; // No program will close the file.
                    }
                }
                if valid & 1 << 8 != 0 {
                    tree.set_changed(id, SystemTime::now())?;
                } else if valid & 1 << 5 != 0 {
                    let time = Duration::new(request.u64(HEADER + 40), request.u32(HEADER + 60));
                    tree.set_changed(id, UNIX_EPOCH + time)?;
                }
            }
            out.u64(1);
            out.u64(0);
            out.attributes(tree, id)?;
        }
        // New folder.
        9 => {
            let folder = tree.make_dir(id, request.names(HEADER + 8)?.0)?;
            out.entry(tree, folder)?;
        }
        // Remove a file or folder.
        10 | 11 => tree.remove(id, request.names(HEADER)?.0, operation == 11)?,
        // Rename, also with options.
        12 | 45 => {
            let options = if operation == 45 {
                request.u32(HEADER + 8)
            } else {
                0
            };
            let (name, new_name) = request.names(HEADER + if operation == 45 { 16 } else { 8 })?;
            let target = request.u64(HEADER);
            match options {
                0 => {}
                1 if tree.lookup(target, new_name).is_ok() => return Err(tree::EEXIST),
                1 => {}
                _ => return Err(tree::EINVAL),
            }
            tree.rename(id, name, target, new_name)?;
        }
        // Open.
        14 => {
            if request.u32(HEADER) & TRUNCATE != 0 {
                tree.resize(id, 0)?;
            }
            tree.opened(id)?;
            out.u64(0);
            out.u64(0);
        }
        // Read.
        15 => {
            let len = request.u32(HEADER + 16) as usize;
            out.0 = tree.read(id, request.u64(HEADER + 8), len.min(MAX_WRITE))?;
        }
        // Write.
        16 => {
            let len = request.u32(HEADER + 16);
            let data = request
                .0
                .get(HEADER + 40..)
                .and_then(|data| data.get(..len as usize));
            tree.write(id, request.u64(HEADER + 8), data.ok_or(tree::EINVAL)?)?;
            out.u64(len.into());
        }
        // Free space.
        17 => {
            let (total, free) = tree.space()?;
            for value in [total / 4096, free / 4096, free / 4096, 0, 0] {
                out.u64(value);
            }
            for value in [4096, vfs_core::deltafs::MAX_NAME as u32, 4096] {
                out.u32(value);
            }
            out.0.resize(80, 0);
        }
        // The last program closed the file.
        18 => {
            let _ = tree.save(id);
            tree.closed(id)?;
        }
        // Save, or a program closes the file.
        20 | 25 => tree.save(id)?,
        // Start.
        26 => {
            const MAX_PAGES: u32 = 1 << 22;
            // Open with truncation, and long writes.
            const FEATURES: u32 = 1 << 3 | 1 << 5 | MAX_PAGES;
            for value in [
                7,
                31,
                request.u32(HEADER + 8),
                FEATURES & request.u32(HEADER + 12),
            ] {
                out.u32(value);
            }
            for value in [0, MAX_WRITE as u32, 1, (MAX_WRITE / 4096) as u32] {
                out.u32(value);
            }
            out.0.resize(64, 0);
        }
        // Open a folder.
        27 => {
            tree.list(id)?;
            out.u64(0);
            out.u64(0);
        }
        // List a folder.
        28 => {
            let (after, len) = (request.u64(HEADER + 8), request.u32(HEADER + 16) as usize);
            // New files come last, so the position stays correct when files are removed meanwhile.
            for (file, name) in tree.list(id)?.into_iter().filter(|(id, _)| *id > after) {
                if out.0.len() + (24 + name.len()).next_multiple_of(8) > len {
                    break;
                }
                out.u64(file);
                out.u64(file);
                out.u32(name.len() as u32);
                out.u32(if tree.attributes(file)?.is_dir { 4 } else { 8 });
                out.0.extend(name.as_bytes());
                out.0.resize(out.0.len().next_multiple_of(8), 0);
            }
        }
        // Close a folder.
        29 | 30 | 38 => {}
        // New file, which is also opened.
        35 => {
            let file = tree.create(id, request.names(HEADER + 16)?.0)?;
            tree.opened(file)?;
            out.entry(tree, file)?;
            out.u64(0);
            out.u64(0);
        }
        _ => return Err(Error(38)), // Not supported.
    }
    Ok(out)
}
