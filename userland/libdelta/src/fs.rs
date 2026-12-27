//! Files, served by `svc.vfs`.

use core::sync::atomic::{AtomicBool, Ordering};

use delta_abi::{
    BATCH_HEAD, BATCH_MAKE_DIR, BATCH_REMOVE, BATCH_WRITE, LOGIN_ALL_OUT, LOGIN_CHECK, LOGIN_LOCK,
    MSG_NETFS_CONNECT, MSG_VFS_ACCOUNT, MSG_VFS_BATCH, MSG_VFS_CONSOLE, MSG_VFS_CREATE,
    MSG_VFS_EJECT, MSG_VFS_FORMAT, MSG_VFS_LABEL, MSG_VFS_LINUX, MSG_VFS_LOGIN, MSG_VFS_MKDIR,
    MSG_VFS_MODIFY, MSG_VFS_READ_FILE, MSG_VFS_READDIR, MSG_VFS_REMOVE, MSG_VFS_RENAME,
    MSG_VFS_SHORTEN, MSG_VFS_STAT, MSG_VFS_STATFS, MSG_VFS_SYNC, MSG_VFS_WATCH, MSG_VFS_WRITE_AT,
    MSG_VFS_WRITE_FILE, NET_FOLDER, SVC_NETFS, SVC_VFS, VFS_LONG_PATH, VFS_MAX_PATH,
    VFS_PATH_IN_MEMORY, VFS_WATCHED, VfsPacket, VfsPartitionStat, WATCH_HAPPENED, errno, pack_msg,
    unpack_msg,
};

pub use crate::new_file::NewFile;
use crate::{Result, Shm, port_call, service_lookup};

/// See [`take_watched`].
static WATCHED: AtomicBool = AtomicBool::new(false);

/// Longest file that can be read or written at once.
pub const MAX_FILE: usize = 16 * 1024 * 1024;
const MAX_LIST: usize = 64 * 1024;

#[derive(Debug, Clone, Copy)]
pub struct Stat {
    /// `usize::MAX` if it is larger.
    pub size: usize,
    pub is_dir: bool,
    /// User number of the program that a path in `/proc` is about.
    pub owner: u32,
}

#[derive(Debug, Clone, Copy)]
pub struct Partition<'a> {
    /// Where its files are.
    pub path: &'a str,
    /// File system.
    pub kind: &'a str,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub writable: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct DiskInfo<'a> {
    /// Its most important folder.
    pub path: &'a str,
    /// What the disk calls itself.
    pub name: &'a str,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

impl DiskInfo<'_> {
    pub fn removable(&self) -> bool {
        is_removable(self.path)
    }
}

/// Whether a folder belongs to a disk that can be unplugged.
pub fn is_removable(path: &str) -> bool {
    path.starts_with("/usb") || is_card(path)
}

/// Whether a folder belongs to a memory card.
pub fn is_card(path: &str) -> bool {
    let name = path.split('/').nth(1).unwrap_or("");
    matches!(name, "sd1" | "sd2" | "sd3" | "sd4")
}

/// Whether a folder belongs to a disc in a CD or DVD drive.
pub fn is_disc(path: &str) -> bool {
    matches!(path.split('/').nth(1), Some("cd" | "cd2"))
}

/// Whether [`eject`] works with a folder: a disk that can be unplugged or a disc.
pub fn can_eject(path: &str) -> bool {
    is_removable(path) || is_disc(path)
}

/// Whether a path is on a network drive, or the folder with all of them.
pub fn is_network(path: &str) -> bool {
    let rest = path.strip_prefix(NET_FOLDER);
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The folder of the network drive that a path is on.
pub fn network_drive(path: &str) -> Option<&str> {
    let rest = path.strip_prefix(NET_FOLDER)?.strip_prefix('/')?;
    let name = rest.split('/').next().filter(|name| !name.is_empty())?;
    path.get(..NET_FOLDER.len() + 1 + name.len())
}

/// The folder of a new network drive.
#[derive(Clone, Copy)]
pub struct Place(VfsPacket);

impl core::ops::Deref for Place {
    type Target = str;

    fn deref(&self) -> &str {
        core::str::from_utf8(self.0.path_bytes()).unwrap_or("")
    }
}

/// Connects a server as a network drive (`kind` is `delta_abi::NETFS_FTP` or `NETFS_SMB`) and
/// returns its folder, `/net/` with `name` if that is free. [`eject`] disconnects it. Waits for the
/// server, which can take some seconds.
pub fn connect(kind: u64, name: &str, address: &str, user: &str, password: &str) -> Result<Place> {
    let parts = [address, "\0", user, "\0", password];
    let mut memory = Shm::new(parts.iter().map(|part| part.len()).sum())?;
    let mut len = 0;
    for part in parts {
        memory[len..len + part.len()].copy_from_slice(part.as_bytes());
        len += part.len();
    }
    let data = Some((&memory, len));
    let reply = request_to(SVC_NETFS, MSG_NETFS_CONNECT, name, kind, data);
    memory.fill(0);
    reply.map(Place)
}

/// Size and free space of the network drive `path`; zeros if its server does not tell.
pub fn network_space(path: &str) -> Result<(u64, u64)> {
    let table = Shm::new(size_of::<VfsPartitionStat>())?;
    request(MSG_VFS_STATFS, path, Some(&table))?;
    // SAFETY: plain data of the right size, copied without assuming its alignment.
    let stat = unsafe { table.as_ptr().cast::<VfsPartitionStat>().read_unaligned() };
    Ok((stat.total_bytes, stat.free_bytes))
}

pub fn stat(path: &str) -> Result<Stat> {
    let reply = request(MSG_VFS_STAT, path, None)?;
    Ok(Stat {
        size: usize::try_from(reply.shm_id).unwrap_or(usize::MAX),
        is_dir: reply.is_dir != 0,
        owner: reply.offset as u32,
    })
}

/// Reads a whole file.
pub fn read(path: &str) -> Result<Shm> {
    let size = stat(path)?.size;
    if size > MAX_FILE {
        return Err(errno::ENOMEM);
    }
    // What the system writes there may have become longer since then.
    let more = match path.starts_with("/proc/") {
        true => 1024,
        false => 0,
    };
    let mut data = Shm::new(size + more)?;
    let reply = request(MSG_VFS_READ_FILE, path, Some(&data))?;
    data.truncate(reply.size as usize);
    Ok(data)
}

/// Reads at most `len` bytes from `offset` on.
pub fn read_part(path: &str, offset: u64, len: usize) -> Result<Shm> {
    let mut data = Shm::new(len)?;
    let reply = request_at(MSG_VFS_READ_FILE, path, offset, Some(&data))?;
    data.truncate(reply.size as usize);
    Ok(data)
}

/// Text with one line for each entry of a directory.
pub fn list(path: &str) -> Result<Shm> {
    /// Longest line. With less room left, one may be missing.
    const LINE: usize = 512;
    let mut room = MAX_LIST;
    loop {
        let mut text = Shm::new(room)?;
        let reply = request(MSG_VFS_READDIR, path, Some(&text))?;
        let len = reply.size as usize;
        if len + LINE <= room || room > 32 * MAX_LIST {
            text.truncate(len);
            return Ok(text);
        }
        room *= 4;
    }
}

/// Creates or replaces a file.
pub fn write(path: &str, data: &[u8]) -> Result<()> {
    let mut copy = Shm::new(data.len())?;
    copy[..data.len()].copy_from_slice(data);
    request(MSG_VFS_WRITE_FILE, path, Some(&copy)).map(drop)
}

/// Creates or replaces a file of `size` bytes, to be filled with [`write_part`].
pub fn create(path: &str, size: u64) -> Result<()> {
    request_at(MSG_VFS_CREATE, path, size, None).map(drop)
}

/// Writes `data` inside a file from `offset` on, a multiple of [`PART`].
pub fn write_part(path: &str, offset: u64, data: &[u8]) -> Result<()> {
    let mut copy = Shm::new(data.len())?;
    copy[..data.len()].copy_from_slice(data);
    request_at(MSG_VFS_WRITE_AT, path, offset, Some(&copy)).map(drop)
}

/// As [`write_part`], for data that is in shared memory already.
pub fn write_shared(path: &str, offset: u64, data: &Shm) -> Result<()> {
    request_at(MSG_VFS_WRITE_AT, path, offset, Some(data)).map(drop)
}

/// Writes the first `len` bytes of `data` into a file from any byte `offset` on, which is at most its
/// size. The file grows if they end behind it. [`shorten`] must come after the last one.
/// `EOPNOTSUPP` on network drives that cannot do it.
pub fn modify(path: &str, offset: u64, data: &Shm, len: usize) -> Result<()> {
    let data = Some((data, len.min(data.len())));
    request_to(server_of(path), MSG_VFS_MODIFY, path, offset, data).map(drop)
}

/// Cuts a file off behind `size` bytes. If it is not longer (`u64::MAX`), it only gives back the
/// room that it does not need after [`modify`].
pub fn shorten(path: &str, size: u64) -> Result<()> {
    request_at(MSG_VFS_SHORTEN, path, size, None).map(drop)
}

/// Size of the parts in which large files are copied.
pub const PART: usize = 1024 * 1024;

/// Many small changes, sent to the file server together: much faster than one by one. They are done
/// in their order, at the latest in [`Batch::finish`]. After an error, some may be done.
pub struct Batch {
    memory: Shm,
    len: usize,
    /// The first path, which tells the partition.
    first: ([u8; 255], usize),
}

impl Batch {
    pub fn new() -> Result<Self> {
        let memory = Shm::new(PART + 4096)?;
        Ok(Self {
            memory,
            len: 0,
            first: ([0; 255], 0),
        })
    }

    /// Creates or replaces a file. `data` is at most [`PART`] long.
    pub fn write(&mut self, path: &str, data: &[u8]) -> Result<()> {
        self.add(BATCH_WRITE, path, data)
    }

    /// Creates a folder unless it exists.
    pub fn make_dir(&mut self, path: &str) -> Result<()> {
        self.add(BATCH_MAKE_DIR, path, &[])
    }

    /// Removes a file or an empty folder, if it is there.
    pub fn remove(&mut self, path: &str) -> Result<()> {
        self.add(BATCH_REMOVE, path, &[])
    }

    fn add(&mut self, kind: u32, path: &str, data: &[u8]) -> Result<()> {
        let partition = |path: &[u8]| {
            let end = path.iter().skip(1).position(|b| *b == b'/');
            end.map_or(path.len(), |end| end + 1)
        };
        let bytes = BATCH_HEAD + path.len() + data.len();
        let first = &self.first.0[..self.first.1];
        let other = first[..partition(first)] != path.as_bytes()[..partition(path.as_bytes())];
        if self.len > 0 && (other || self.len + bytes > self.memory.len()) {
            self.finish()?;
        }
        let place = self.memory.get_mut(self.len..self.len + bytes);
        let place = place.ok_or(errno::EINVAL)?;
        if self.len == 0 {
            let to = self.first.0.get_mut(..path.len()).ok_or(errno::EINVAL)?;
            to.copy_from_slice(path.as_bytes());
            self.first.1 = path.len();
        }
        let numbers = [kind, path.len() as u32, data.len() as u32];
        let (head, rest) = place.split_at_mut(BATCH_HEAD);
        for (to, number) in head.chunks_mut(4).zip(numbers) {
            to.copy_from_slice(&number.to_le_bytes());
        }
        rest[..path.len()].copy_from_slice(path.as_bytes());
        rest[path.len()..].copy_from_slice(data);
        self.len += bytes;
        Ok(())
    }

    /// Does what is left. More can follow.
    pub fn finish(&mut self) -> Result<()> {
        let len = core::mem::take(&mut self.len);
        if len == 0 {
            return Ok(());
        }
        let path = core::str::from_utf8(&self.first.0[..self.first.1]);
        let path = path.map_err(|_| errno::EINVAL)?;
        request_at(MSG_VFS_BATCH, path, len as u64, Some(&self.memory)).map(drop)
    }
}

/// Asks about the list with the counter `id` (`WATCH_*`, see `MSG_VFS_WATCH`). Returns the offset and the
/// size of the answer.
pub fn watch(
    what: u64,
    id: u32,
    value: u32,
    path: &str,
    memory: Option<(&Shm, usize)>,
) -> Result<(u64, u32)> {
    let offset = u64::from(id & 0xFF) | what << 8 | u64::from(value) << 32;
    let reply = request_to(SVC_VFS, MSG_VFS_WATCH, path, offset, memory)?;
    Ok((reply.offset, reply.size))
}

/// Whether a file that this program asked about since the last call is watched by somebody who wants to
/// know what programs do with it.
pub fn take_watched() -> bool {
    WATCHED.swap(false, Ordering::Relaxed)
}

/// Tells those that watch `path` what this program did with it (`WATCH_OPENED` and others).
pub fn happened(path: &str, kinds: u32) {
    let _ = watch(WATCH_HAPPENED, 0, kinds, path, None);
}

/// Waits until all changes made so far survive a power failure. Otherwise the file server collects
/// changes in `/user` for about a second, as that is much faster.
pub fn sync() -> Result<()> {
    request(MSG_VFS_SYNC, "", None).map(drop)
}

/// Lets programs made for Linux run or not, until the computer is restarted (see `MSG_VFS_LINUX`).
pub fn allow_linux(on: bool) -> Result<()> {
    request_at(MSG_VFS_LINUX, "", on.into(), None).map(drop)
}

pub fn make_dir(path: &str) -> Result<()> {
    request(MSG_VFS_MKDIR, path, None).map(drop)
}

/// Removes a file or an empty directory.
pub fn remove(path: &str) -> Result<()> {
    request(MSG_VFS_REMOVE, path, None).map(drop)
}

/// Renames or moves a file or directory inside its partition. The new name must be free.
pub fn rename(from: &str, to: &str) -> Result<()> {
    let mut name = Shm::new(to.len())?;
    name.truncate(to.len());
    name.copy_from_slice(to.as_bytes());
    request(MSG_VFS_RENAME, from, Some(&name)).map(drop)
}

/// Logs in to an account: `/user` becomes its folder. `EACCES` for a wrong password.
pub fn log_in(name: &str, password: &str) -> Result<()> {
    with_password(name, password, 0)
}

/// Whether `password` belongs to the account, only for programs of the system. `EACCES` if not.
pub fn check_password(name: &str, password: &str) -> Result<()> {
    with_password(name, password, LOGIN_CHECK)
}

fn with_password(name: &str, password: &str, what: u64) -> Result<()> {
    if name.is_empty() {
        return Err(errno::EINVAL);
    }
    let memory = match password.len() {
        0 => None,
        len => {
            let mut memory = Shm::new(len)?;
            memory.truncate(len);
            memory.copy_from_slice(password.as_bytes());
            Some(memory)
        }
    };
    request_at(MSG_VFS_LOGIN, name, what, memory.as_ref()).map(drop)
}

/// Lets this program use `kernel_console` with the name and password of the head administrator
/// (see `MSG_VFS_CONSOLE`).
pub fn open_console(name: &str, password: &str) -> Result<()> {
    let memory = match password.len() {
        0 => None,
        len => {
            let mut memory = Shm::new(len)?;
            memory.truncate(len);
            memory.copy_from_slice(password.as_bytes());
            Some(memory)
        }
    };
    request(MSG_VFS_CONSOLE, name, memory.as_ref()).map(drop)
}

/// Changes the account `name` (see `MSG_VFS_ACCOUNT`): `change` is the number of the change with
/// its flags, `secret` the passwords.
pub fn change_account(name: &str, change: u64, secret: &[u8]) -> Result<()> {
    let memory = match secret.len() {
        0 => None,
        len => {
            let mut memory = Shm::new(len)?;
            memory.truncate(len);
            memory.copy_from_slice(secret);
            Some(memory)
        }
    };
    request_at(MSG_VFS_ACCOUNT, name, change, memory.as_ref()).map(drop)
}

/// Logs out: `/user` shows all folders again.
pub fn log_out() -> Result<()> {
    request(MSG_VFS_LOGIN, "", None).map(drop)
}

/// Leaves the computer to the login screen. The programs of the account go on.
pub fn lock() -> Result<()> {
    request_at(MSG_VFS_LOGIN, "", LOGIN_LOCK, None).map(drop)
}

/// Logs out all accounts.
pub fn log_out_all() -> Result<()> {
    request_at(MSG_VFS_LOGIN, "", LOGIN_ALL_OUT, None).map(drop)
}

/// The account that is logged in.
#[derive(Clone, Copy)]
pub struct Session {
    name: [u8; 16],
    len: usize,
    /// It may change the system.
    pub admin: bool,
    /// User number of the programs of the account (see `ProcessUser`).
    pub user: u32,
}

impl Session {
    pub fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.len]).unwrap_or("")
    }
}

/// The account that is logged in, if any.
pub fn session() -> Option<Session> {
    let file = read("/proc/session").ok()?;
    let text = core::str::from_utf8(&file).ok()?;
    let mut words = text.split_whitespace();
    let name = words.next()?;
    let kind = words.next()?;
    let mut session = Session {
        name: [0; 16],
        len: name.len().min(16),
        admin: kind == "admin",
        user: words.next().and_then(|user| user.parse().ok()).unwrap_or(0),
    };
    session.name[..session.len].copy_from_slice(&name.as_bytes()[..session.len]);
    Some(session)
}

/// The folder of the account that is logged in, or `/user` without one. `/user/<file>` means the
/// same as a file in it.
pub fn home() -> HomePath {
    let mut home = HomePath {
        bytes: *b"/user/................",
        len: 5,
    };
    if let Some(session) = session() {
        let name = session.name().as_bytes();
        home.bytes[6..6 + name.len()].copy_from_slice(name);
        home.len = 6 + name.len();
    }
    home
}

/// See [`home`].
#[derive(Clone, Copy)]
pub struct HomePath {
    bytes: [u8; 22],
    len: usize,
}

impl core::ops::Deref for HomePath {
    type Target = str;

    fn deref(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("/user")
    }
}

/// Saves everything on a removable disk, so that it can be unplugged.
/// Erases the partition `path` with a new file system of `kind` (`0x0C` FAT32, `0xDF` DeltaFS).
pub fn format(path: &str, kind: u8) -> Result<()> {
    request_at(MSG_VFS_FORMAT, path, kind.into(), None).map(drop)
}

/// Erases the whole removable disk with the partition `path`: a new partition table
/// (`delta_abi::FORMAT_MBR` or `FORMAT_GPT`) with one partition of `kind` over all of it.
pub fn format_disk(path: &str, table: u64, kind: u8) -> Result<()> {
    request_at(MSG_VFS_FORMAT, path, table | u64::from(kind), None).map(drop)
}

/// Like [`format`] and [`format_disk`] (`how` is the kind with a table or without), with a name.
/// `path` may also be `/dev/<server>/<number>`: a removable disk without a readable partition.
pub fn format_named(path: &str, how: u64, label: &str) -> Result<()> {
    let memory = text_memory(label)?;
    request_at(MSG_VFS_FORMAT, path, how, memory.as_ref()).map(drop)
}

/// Gives the partition `path` a new name, or none.
pub fn set_label(path: &str, label: &str) -> Result<()> {
    request(MSG_VFS_LABEL, path, text_memory(label)?.as_ref()).map(drop)
}

fn text_memory(text: &str) -> Result<Option<Shm>> {
    if text.is_empty() {
        return Ok(None);
    }
    let mut memory = Shm::new(text.len())?;
    memory[..text.len()].copy_from_slice(text.as_bytes());
    Ok(Some(memory))
}

pub fn eject(path: &str) -> Result<()> {
    request(MSG_VFS_EJECT, path, None).map(drop)
}

/// Calls `visit` for each mounted partition. Waits until the disks have been checked.
pub fn partitions(mut visit: impl FnMut(Partition)) -> Result<()> {
    const ENTRY: usize = size_of::<VfsPartitionStat>();
    let table = Shm::new(16 * ENTRY)?;
    let count = request(MSG_VFS_STATFS, "", Some(&table))?.size as usize;
    for entry in table.as_chunks::<ENTRY>().0.iter().take(count) {
        // SAFETY: plain data of the right size, copied without assuming its alignment.
        let stat = unsafe { entry.as_ptr().cast::<VfsPartitionStat>().read_unaligned() };
        visit(Partition {
            path: text(&stat.mount, stat.mount_len),
            kind: text(&stat.fs_type, stat.fs_len),
            total_bytes: stat.total_bytes,
            free_bytes: stat.free_bytes,
            writable: stat.writable != 0,
        });
    }
    Ok(())
}

/// Calls `visit` for each disk that has a usable partition.
pub fn disks(mut visit: impl FnMut(DiskInfo)) -> Result<()> {
    let text = read_part("/proc/disks", 0, 1024)?;
    for line in core::str::from_utf8(&text).unwrap_or("").lines() {
        let mut parts = line.splitn(4, ' ');
        let path = parts.next().unwrap_or("/");
        let mut size = || parts.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        let (total_bytes, free_bytes) = (size(), size());
        visit(DiskInfo {
            path,
            name: parts.next().unwrap_or(""),
            total_bytes,
            free_bytes,
        });
    }
    Ok(())
}

fn text(bytes: &[u8], len: u8) -> &str {
    let bytes = bytes.get(..len.into()).unwrap_or(bytes);
    core::str::from_utf8(bytes).unwrap_or("?")
}

fn request(tag: u64, path: &str, memory: Option<&Shm>) -> Result<VfsPacket> {
    request_at(tag, path, 0, memory)
}

fn request_at(tag: u64, path: &str, offset: u64, memory: Option<&Shm>) -> Result<VfsPacket> {
    let memory = memory.map(|memory| (memory, memory.len()));
    request_to(server_of(path), tag, path, offset, memory)
}

/// Network drives have a server of their own, so that a slow network stops no other files.
fn server_of(path: &str) -> &'static str {
    if is_network(path) { SVC_NETFS } else { SVC_VFS }
}

fn request_to(
    server: &str,
    tag: u64,
    path: &str,
    offset: u64,
    memory: Option<(&Shm, usize)>,
) -> Result<VfsPacket> {
    let long = path.len() > VFS_MAX_PATH;
    if long && (server != SVC_VFS || path.len() > VFS_LONG_PATH) {
        return Err(errno::EINVAL);
    }
    let vfs = service_lookup(server)?;
    let mut packet = VfsPacket::for_path(path.as_bytes());
    let long_path = if long { text_memory(path)? } else { None };
    if let Some(memory) = &long_path {
        memory.allow(vfs)?;
        packet.flags |= VFS_PATH_IN_MEMORY;
        packet.path_len = path.len() as u16;
        packet.path[..8].copy_from_slice(&(memory.id() as u64).to_le_bytes());
    }
    packet.offset = offset;
    if let Some((memory, len)) = memory {
        memory.allow(vfs)?;
        packet.shm_id = memory.id() as u64;
        // The number of entries for `MSG_VFS_STATFS`, otherwise bytes.
        packet.size = len as u32;
        if tag == MSG_VFS_STATFS {
            packet.size /= size_of::<VfsPartitionStat>() as u32;
        }
    }
    let reply = port_call(vfs, &pack_msg(tag, &packet))?;
    let reply: VfsPacket = unpack_msg(&reply).ok_or(errno::EIO)?;
    if reply.flags & VFS_WATCHED != 0 {
        WATCHED.store(true, Ordering::Relaxed);
    }
    match reply.status {
        0 => Ok(reply),
        error => Err(error as isize),
    }
}
