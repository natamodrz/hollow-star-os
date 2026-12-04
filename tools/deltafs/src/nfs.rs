//! Server for the NFS client of macOS (version 3, RFC 1813). It listens on a socket in a private
//! folder, so no other computer and no other user can reach it.

use std::io::{self, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fs, process, thread};

use crate::tree::{self, Error, ROOT, Result, Tree};

pub const HOW_TO_CLOSE: &str =
    "Eject it in the Finder or with `umount` before you unplug the disk.";

const NFS: u32 = 100_003;
const MOUNT: u32 = 100_005;
const MAX_IO: u32 = 1 << 20;
const BAD_HANDLE: Error = Error(10_001);
const NOT_SUPPORTED: Error = Error(10_004);
const TOO_SMALL: Error = Error(10_005);

pub fn run(
    tree: Tree,
    folder: &Path,
    ready: impl FnOnce(),
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    // `TMPDIR` is too long for the address of a socket.
    let private = Path::new("/tmp").join(format!("deltafs-{}", process::id()));
    fs::DirBuilder::new().mode(0o700).create(&private)?;
    let result = serve(tree, folder, &private, ready);
    let _ = fs::remove_dir_all(&private);
    result
}

fn serve(
    tree: Tree,
    folder: &Path,
    private: &Path,
    ready: impl FnOnce(),
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let socket = private.join("nfs");
    let socket_name = socket.display().to_string();
    let listener = UnixListener::bind(&socket)?;
    let session = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos() as u64;
    let tree = Arc::new(Mutex::new(tree));
    let (closed, connection_closed) = mpsc::channel();
    let shared = Arc::clone(&tree);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (tree, closed) = (Arc::clone(&shared), closed.clone());
            thread::spawn(move || {
                let _ = connection(stream, &tree, session);
                let _ = closed.send(());
            });
        }
    });

    let options = format!(
        "vers=3,port={socket_name},mountport={socket_name},nolocks,nfc,intr,deadtimeout=30,\
         rsize={MAX_IO},wsize={MAX_IO}"
    );
    let source = format!("<{socket_name}>:/");
    let output = Command::new("/sbin/mount_nfs")
        .args(["-o", &options, &source])
        .arg(folder)
        .output()?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr)
            .trim()
            .replace('\n', " ")
            .into());
    }
    ready();

    // The connection also ends when the client wants a new one.
    while is_mounted(&source) {
        let _ = connection_closed.recv_timeout(Duration::from_secs(30));
        while connection_closed.try_recv().is_ok() {}
        thread::sleep(Duration::from_millis(200));
    }
    tree.lock().unwrap_or_else(|e| e.into_inner()).save_all();
    Ok(())
}

fn is_mounted(source: &str) -> bool {
    let mounts = Command::new("/sbin/mount").output();
    mounts.map_or(true, |list| {
        String::from_utf8_lossy(&list.stdout).contains(source)
    })
}

fn connection(mut stream: UnixStream, tree: &Mutex<Tree>, session: u64) -> io::Result<()> {
    loop {
        let mut request = Vec::new();
        let mut last = false;
        while !last {
            let mut header = [0; 4];
            stream.read_exact(&mut header)?;
            let header = u32::from_be_bytes(header);
            last = header >> 31 == 1;
            let part = (header & 0x7FFF_FFFF) as usize;
            let start = request.len();
            if start + part > 2 * MAX_IO as usize {
                return Err(io::ErrorKind::InvalidData.into());
            }
            request.resize(start + part, 0);
            stream.read_exact(&mut request[start..])?;
        }
        let mut reply = Output(vec![0; 4]);
        {
            let mut tree = tree.lock().unwrap_or_else(|e| e.into_inner());
            let mut server = Server {
                tree: &mut tree,
                session,
            };
            if server.answer(&mut Input(&request), &mut reply).is_none() {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        let header = (reply.0.len() - 4) as u32 | 1 << 31;
        reply.0[..4].copy_from_slice(&header.to_be_bytes());
        stream.write_all(&reply.0)?;
    }
}

/// Reads values in the format of RFC 4506. `None` means that the request is too short.
struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let (data, rest) = self.0.split_at_checked(len)?;
        self.0 = rest.get(len.next_multiple_of(4) - len..)?;
        Some(data)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_be_bytes(self.take(8)?.try_into().ok()?))
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let len = self.u32()? as usize;
        self.take(len)
    }

    fn name(&mut self) -> Option<&'a str> {
        Some(std::str::from_utf8(self.bytes()?).unwrap_or(""))
    }

    /// Size and time of change that a file should get.
    fn changes(&mut self) -> Option<(Option<u64>, Option<SystemTime>)> {
        for _ in ["mode", "user", "group"] {
            if self.u32()? == 1 {
                self.u32()?;
            }
        }
        let size = if self.u32()? == 1 {
            Some(self.u64()?)
        } else {
            None
        };
        let mut time = None;
        for _ in ["read", "changed"] {
            time = match self.u32()? {
                0 => None,
                1 => Some(SystemTime::now()),
                _ => Some(UNIX_EPOCH + Duration::new(self.u32()?.into(), self.u32()?)),
            };
        }
        Some((size, time))
    }
}

struct Output(Vec<u8>);

impl Output {
    fn u32(&mut self, value: u32) {
        self.0.extend(value.to_be_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.0.extend(value.to_be_bytes());
    }

    fn bytes(&mut self, data: &[u8]) {
        self.u32(data.len() as u32);
        self.0.extend(data);
        self.0.resize(self.0.len().next_multiple_of(4), 0);
    }
}

struct Server<'a> {
    tree: &'a mut Tree,
    /// Handles of an earlier session are not valid.
    session: u64,
}

impl Server<'_> {
    fn answer(&mut self, input: &mut Input, out: &mut Output) -> Option<()> {
        let id = input.u32()?;
        let (_call, _rpc) = (input.u32()?, input.u32()?);
        let (program, version, procedure) = (input.u32()?, input.u32()?, input.u32()?);
        let (kind, credentials) = (input.u32()?, input.bytes()?);
        let (_verifier, _) = (input.u32()?, input.bytes()?);
        out.u32(id);
        out.u32(1); // A reply.

        // The client also works for other users of the computer.
        let mut credentials = Input(credentials);
        let user = (kind == 1).then(|| {
            let _ = (credentials.u32(), credentials.bytes());
            credentials.u32()
        });
        let allowed = [0, self.tree.user];
        if user.is_some_and(|user| user.is_none_or(|user| !allowed.contains(&user))) {
            out.u32(1); // Denied, because of the user.
            out.u32(1);
            out.u32(5);
            return Some(());
        }
        out.u32(0); // Accepted.
        out.u64(0);
        let start = out.0.len();
        out.u32(0);
        let known = match (program, version) {
            (_, 3) if procedure == 0 => true,
            (NFS, 3) if user.is_some() => self.nfs(procedure, input, out)?,
            (MOUNT, 3) => self.mount(procedure, out),
            _ => false,
        };
        if !known {
            out.0.truncate(start);
            out.u32(3); // No such procedure.
        }
        Some(())
    }

    fn mount(&mut self, procedure: u32, out: &mut Output) -> bool {
        match procedure {
            1 => {
                out.u32(0);
                self.put_handle(ROOT, out);
                out.u32(1); // Programs are known by their user number.
                out.u32(1);
            }
            // The client closes the disk, and waits until everything is on it.
            3 => self.tree.save_all(),
            _ => return false,
        }
        true
    }

    fn put_handle(&self, id: u64, out: &mut Output) {
        let mut handle = self.session.to_be_bytes().to_vec();
        handle.extend(id.to_be_bytes());
        out.bytes(&handle);
    }

    /// A handle that makes no sense becomes a node that does not exist.
    fn handle(&self, input: &mut Input) -> Option<u64> {
        let mut handle = Input(input.bytes()?);
        let (session, id) = (handle.u64(), handle.u64());
        Some(id.filter(|_| session == Some(self.session)).unwrap_or(0))
    }

    fn put_attributes(&mut self, id: u64, out: &mut Output) -> Result<()> {
        let attributes = self.tree.attributes(id)?;
        let time = attributes
            .changed
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        out.u32(if attributes.is_dir { 2 } else { 1 });
        out.u32(if attributes.is_dir { 0o755 } else { 0o644 });
        out.u32(1);
        out.u32(self.tree.user);
        out.u32(self.tree.group);
        out.u64(attributes.size);
        out.u64(attributes.size);
        out.u64(0);
        out.u64(self.session);
        out.u64(id);
        for _ in ["read", "changed", "attributes changed"] {
            out.u32(time.as_secs() as u32);
            out.u32(time.subsec_nanos());
        }
        Ok(())
    }

    fn maybe_attributes(&mut self, id: u64, out: &mut Output) {
        let start = out.0.len();
        out.u32(1);
        if self.put_attributes(id, out).is_err() {
            out.0.truncate(start);
            out.u32(0);
        }
    }

    /// Attributes after a change. Those before the change are left out.
    fn changed(&mut self, id: u64, out: &mut Output) {
        out.u32(0);
        self.maybe_attributes(id, out);
    }

    /// Handles a request. Returns `false` if it is unknown.
    fn nfs(&mut self, procedure: u32, input: &mut Input, out: &mut Output) -> Option<bool> {
        let id = self.handle(input)?;
        let start = out.0.len();
        out.u32(0);
        let result = match procedure {
            1 => self.put_attributes(id, out),
            2 => {
                let (size, time) = input.changes()?;
                let guard = input.u32()?;
                if guard == 1 {
                    input.u64()?;
                }
                let result = (size.map_or(Ok(()), |size| {
                    self.tree.resize(id, size)?;
                    self.tree.save(id)
                }))
                .and_then(|()| time.map_or(Ok(()), |time| self.tree.set_changed(id, time)));
                self.changed(id, out);
                result
            }
            3 => {
                let name = input.name()?;
                let found = match name {
                    "." => Ok(id),
                    ".." => self.tree.parent(id),
                    _ => self.tree.lookup(id, name),
                };
                if let Ok(found) = found {
                    self.put_handle(found, out);
                    self.maybe_attributes(found, out);
                }
                self.maybe_attributes(id, out);
                found.map(drop)
            }
            4 => {
                let wanted = input.u32()?;
                self.maybe_attributes(id, out);
                out.u32(wanted);
                self.tree.attributes(id).map(drop)
            }
            6 => {
                let (offset, len) = (input.u64()?, input.u32()?.min(MAX_IO));
                let data = self.tree.read(id, offset, len as usize);
                self.maybe_attributes(id, out);
                data.map(|data| {
                    out.u32(data.len() as u32);
                    out.u32((data.len() < len as usize).into());
                    out.bytes(&data);
                })
            }
            7 => {
                let (offset, _, stable) = (input.u64()?, input.u32()?, input.u32()?);
                let data = input.bytes()?;
                let mut result = self.tree.write(id, offset, data);
                if stable != 0 && result.is_ok() {
                    result = self.tree.save(id);
                }
                self.changed(id, out);
                out.u32(data.len() as u32);
                out.u32(stable);
                out.u64(self.session);
                result
            }
            8 | 9 => {
                let name = input.name()?;
                let (mut exclusive, mut size) = (false, None);
                if procedure == 9 {
                    input.changes()?;
                } else {
                    let how = input.u32()?;
                    exclusive = how != 0;
                    if how < 2 {
                        size = input.changes()?.0;
                    }
                }
                let created = match procedure {
                    9 => self.tree.make_dir(id, name),
                    _ => match self.tree.create(id, name) {
                        Err(tree::EEXIST) if !exclusive => self.tree.lookup(id, name),
                        other => other,
                    },
                };
                let created = created.and_then(|file| match size {
                    Some(size) if self.tree.attributes(file)?.size != size => {
                        self.tree.resize(file, size)?;
                        self.tree.save(file)?;
                        Ok(file)
                    }
                    _ => Ok(file),
                });
                if let Ok(created) = created {
                    out.u32(1);
                    self.put_handle(created, out);
                    self.maybe_attributes(created, out);
                }
                self.changed(id, out);
                created.map(drop)
            }
            // Links and special files.
            5 | 10 | 11 | 15 => Err(NOT_SUPPORTED),
            12 | 13 => {
                let name = input.name()?;
                let result = self.tree.remove(id, name, procedure == 13);
                self.changed(id, out);
                result
            }
            14 => {
                let name = input.name()?;
                let target = self.handle(input)?;
                let new_name = input.name()?;
                let result = self.tree.rename(id, name, target, new_name);
                self.changed(id, out);
                self.changed(target, out);
                result
            }
            16 | 17 => {
                let (cookie, _, mut len) = (input.u64()?, input.u64()?, input.u32()?);
                if procedure == 17 {
                    len = input.u32()?;
                }
                self.maybe_attributes(id, out);
                self.list(id, cookie, len as usize, procedure == 17, out)
            }
            18 => {
                self.maybe_attributes(id, out);
                self.tree.space().map(|(total, free)| {
                    for value in [total, free, free, 32_768, 32_768, 32_768] {
                        out.u64(value);
                    }
                    out.u32(0);
                })
            }
            19 => {
                self.maybe_attributes(id, out);
                for value in [MAX_IO, MAX_IO, 4096, MAX_IO, MAX_IO, 4096, 65_536] {
                    out.u32(value);
                }
                out.u64(u32::MAX.into()); // Largest file.
                out.u64(1); // Times have nanoseconds.
                out.u32(0x18); // The same everywhere, and times can be changed.
                Ok(())
            }
            20 => {
                self.maybe_attributes(id, out);
                // Hard links, longest name, exact names only, owners cannot change, letter case.
                for value in [1, vfs_core::deltafs::MAX_NAME as u32, 1, 1, 0, 1] {
                    out.u32(value);
                }
                Ok(())
            }
            21 => {
                let result = self.tree.save(id);
                self.changed(id, out);
                out.u64(self.session);
                result
            }
            _ => return Some(false),
        };
        if let Err(error) = result {
            let error = if id == 0 { BAD_HANDLE } else { error };
            self.fail(procedure, error, id, start, out);
        }
        Some(true)
    }

    /// Replaces an answer with an error, which carries less.
    fn fail(&mut self, procedure: u32, error: Error, id: u64, start: usize, out: &mut Output) {
        out.0.truncate(start);
        out.u32(error.0);
        match procedure {
            1 => {}
            3..=6 | 16..=20 => self.maybe_attributes(id, out),
            15 => {
                self.maybe_attributes(id, out);
                out.u64(0);
            }
            14 => {
                self.changed(id, out);
                out.u64(0);
            }
            _ => self.changed(id, out),
        }
    }

    /// Lists a folder from a position, `detailed` with attributes and handles.
    fn list(
        &mut self,
        id: u64,
        after: u64,
        len: usize,
        detailed: bool,
        out: &mut Output,
    ) -> Result<()> {
        let mut entries = vec![
            (1, id, ".".to_string()),
            (2, self.tree.parent(id)?, "..".into()),
        ];
        // New files come last, so the position stays correct when files are removed meanwhile.
        entries.extend(
            self.tree
                .list(id)?
                .into_iter()
                .map(|(id, name)| (id + 2, id, name)),
        );
        let end = out.0.len() + len.saturating_sub(128);
        out.u64(0);
        let (mut complete, mut empty) = (true, true);
        for (position, id, name) in entries.into_iter().filter(|e| e.0 > after) {
            let details = if detailed { 112 } else { 0 };
            if out.0.len() + name.len() + 32 + details > end {
                complete = false;
                break;
            }
            empty = false;
            out.u32(1);
            out.u64(id);
            out.bytes(name.as_bytes());
            out.u64(position);
            if detailed {
                self.maybe_attributes(id, out);
                out.u32(1);
                self.put_handle(id, out);
            }
        }
        if empty && !complete {
            return Err(TOO_SMALL);
        }
        out.u32(0);
        out.u32(complete.into());
        Ok(())
    }
}
