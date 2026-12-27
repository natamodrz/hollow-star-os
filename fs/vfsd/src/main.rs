#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! File server (`svc.vfs`). Runs in Ring 3 and reaches disks only through `svc.blk`.

mod changes;
mod counters;
mod disk;
mod growing;
mod passwords;
mod programs;
mod usb;
mod watches;

use core::cell::RefCell;

use changes::Changes;
use disk::{BUFFER, RemoteDisk};
use growing::Growing;
use libdelta::delta_abi::{
    FORMAT_GPT, FORMAT_MBR, IpcMessage, LOGIN_ALL_OUT, LOGIN_CHECK, LOGIN_LOCK, MSG_VFS_ACCOUNT,
    MSG_VFS_ACK, MSG_VFS_BATCH, MSG_VFS_CHANGES, MSG_VFS_CONSOLE, MSG_VFS_CREATE, MSG_VFS_EJECT,
    MSG_VFS_FORMAT, MSG_VFS_LABEL, MSG_VFS_LINUX, MSG_VFS_LOGIN, MSG_VFS_MKDIR, MSG_VFS_MODIFY,
    MSG_VFS_READ_FILE, MSG_VFS_READDIR, MSG_VFS_REMOVE, MSG_VFS_RENAME, MSG_VFS_SHORTEN,
    MSG_VFS_STAT, MSG_VFS_STATFS, MSG_VFS_SYNC, MSG_VFS_WATCH, MSG_VFS_WRITE_AT,
    MSG_VFS_WRITE_FILE, SVC_BLK, SVC_SD, SVC_USB, SVC_VFS, VFS_LONG_PATH, VFS_PATH_IN_MEMORY,
    VFS_WATCHED, VFS_WRITE_SOON, VfsPacket, VfsPartitionStat, errno, kernel_console as ask,
    pack_msg, unpack_msg,
};
use libdelta::{
    Result, Shm, port_create, port_recv, port_recv_timeout, port_reply, service_lookup,
    service_register, uptime_ms, vm_allocate, wait_for_service,
};
use passwords::{Known, Passwords};
use usb::Usb;
use vfs_core::accounts::{self, Access, Caller, Change, Guard, PASSWORD_MAX, Refusal, Salt};
use vfs_core::deltafs::Waiting;
use vfs_core::disk::{CACHE_BYTES, Cached, Error, LARGE_BYTES, MOST_LARGE};
use vfs_core::proc::Reader;
use vfs_core::table::Table;
use vfs_core::watch::Watches;
use vfs_core::{MAX_DISKS, PARTITION_FAT32, Vfs, linux};

const PAGE: usize = 4096;
/// How often the drives are asked for their disc.
const DISC_CHECK_MS: u64 = 2000;
/// Programs that watch files are told again after so long if `svc.pipe` had no time.
const TELL_MS: usize = 10;
/// Changes in `/user` are written after so long without another request...
const IDLE_MS: usize = 200;
/// ...and at the latest after this time.
const LONGEST_WAIT_MS: u64 = 1000;

type Files<'a> = Vfs<Cached<'static, RemoteDisk<'a>>>;

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    serve().map_or(1, |()| 0)
}

fn serve() -> Result<()> {
    let port = port_create(16)?;
    // Early requests wait until all disks are known.
    service_register(SVC_VFS, port)?;

    let server = wait_for_service(SVC_BLK);
    let buffer = Shm::new(BUFFER)?;
    buffer.allow(server)?;
    let buffer_id = buffer.id() as u64;
    let buffer = RefCell::new(buffer);

    let mut disks = [const { None }; MAX_DISKS];
    for (number, slot) in disks.iter_mut().enumerate() {
        if let Ok(disk) = RemoteDisk::open(server, number, &buffer) {
            *slot = Some(Cached::new(disk, cache_memory()?));
        }
    }
    let mut files = Vfs::mount(disks);
    let main = match files.disk_of("user") {
        None => files.disk_of("system"),
        user => user,
    };
    if let (Some(disk), Some(memory)) = (main, large_memory()) {
        disk.keep_large(memory);
    }
    if let Ok(memory) = waiting_memory() {
        files.group_changes("user", memory);
    }
    files.read_accounts();
    files.set_kernel(&programs::System);
    start_linux(&mut files);
    let mut usb = Usb::new(&buffer)?;
    let mut changes = Changes::new();
    let mut watched = Watches::new();
    let mut growing = Growing::new();
    let mut guards = Guards::default();
    let mut passwords = Passwords::new(port);
    let mut next_disc_check = uptime_ms() + DISC_CHECK_MS;

    // When the first of the changes that wait was made.
    let mut waits_since = None;
    // The first error of the disk that nobody was told. `MSG_VFS_SYNC` returns it.
    let mut lost = Ok(());

    loop {
        if let Some((user, path)) = growing.take_old(uptime_ms()) {
            // Its program has ended without a word, or will just get new room.
            files.select(user);
            let _ = files.shorten(&path, u64::MAX);
            if files.is_waiting() {
                waits_since.get_or_insert(uptime_ms());
            }
        }
        let limit = match waits_since {
            Some(_) => Some(IDLE_MS),
            None => growing.wait_ms(uptime_ms()),
        };
        let limit = match watches::tell(&mut watched) {
            true => Some(limit.map_or(TELL_MS, |limit| limit.min(TELL_MS))),
            false => limit,
        };
        // Requests go on when the hash of their password is known.
        let (msg, mut known) = match (passwords.ready(), limit) {
            (Some(ready), _) => ready,
            (None, None) => (port_recv(port)?, Known::default()),
            (None, Some(limit)) => match port_recv_timeout(port, limit) {
                Err(errno::EAGAIN) => {
                    if limit > TELL_MS && waits_since.take().is_some() {
                        lost = lost.and(files.sync());
                    }
                    continue;
                }
                msg => (msg?, Known::default()),
            },
        };
        let now = uptime_ms();
        let reply = match unpack_msg::<VfsPacket>(&msg) {
            // Programs must not make us unmap our own memory.
            Some(mut packet) if packet.shm_id != buffer_id => {
                usb.check(&mut files);
                if now >= next_disc_check {
                    check_discs(&mut files);
                    next_disc_check = uptime_ms() + DISC_CHECK_MS;
                }
                // The kernel says whose program asks; ended ones are nobody.
                let user = libdelta::process_user(msg.sender_pid as usize).unwrap_or(u32::MAX);
                let caller = files.caller(user);
                if caller == Caller::System {
                    passwords.remind(&mut known);
                }
                files.select(user);
                files.set_reader(Reader {
                    pid: msg.sender_pid as u32,
                    user,
                });
                let before = counters::disk_bytes();
                let mut long = [0; VFS_LONG_PATH];
                let copy = packet;
                let path = path(&copy, buffer_id, &mut long);
                let allowed = permitted(&files, &caller, msg.tag, path);
                let plan = match path {
                    Ok(path) if allowed.is_ok() && is_change(msg.tag) => {
                        watches::plan(&watched, &mut files, msg.tag, &copy, path)
                    }
                    _ => watches::Plan::Nothing,
                };
                let result = match allowed {
                    Err(code) => Err(code),
                    Ok(()) if msg.tag == MSG_VFS_WATCH => path.and_then(|path| {
                        let who = (user, msg.sender_pid);
                        watches::answer(&mut watched, &mut files, &mut packet, path, who)
                    }),
                    Ok(()) if msg.tag == MSG_VFS_EJECT => {
                        path.and_then(|path| match files.drive_of(path) {
                            Some(drive) => eject_disc(&mut files, drive),
                            None => usb.eject(&mut files, path),
                        })
                    }
                    Ok(()) if msg.tag == MSG_VFS_SYNC => core::mem::replace(&mut lost, Ok(()))
                        .and(files.sync())
                        .map_err(Error::errno),
                    Ok(()) if msg.tag == MSG_VFS_CHANGES => {
                        changes.answer(&mut packet, msg.sender_pid);
                        Ok(())
                    }
                    Ok(()) if msg.tag == MSG_VFS_CONSOLE => {
                        let pid = msg.sender_pid as usize;
                        path.and_then(|name| {
                            let guard = &mut guards.console;
                            let known = &mut known;
                            open_console(&mut files, &mut packet, name, &caller, guard, known, pid)
                        })
                    }
                    Ok(()) if msg.tag == MSG_VFS_ACCOUNT => path.and_then(|name| {
                        let guard = &mut guards.change;
                        change_account(&mut files, &packet, name, &caller, guard, &mut known)
                    }),
                    Ok(()) if msg.tag == MSG_VFS_LOGIN => {
                        path.and_then(|name| log_in(&mut files, &mut packet, name, &mut known))
                    }
                    Ok(()) => path
                        .and_then(|path| handle(&mut files, msg.tag, &mut packet, path, &caller)),
                };
                // Nothing was done yet: the request comes again with the hash.
                let result = match known.wants() {
                    true => match passwords.compute(&msg, known, caller == Caller::System) {
                        Ok(()) => continue,
                        Err(code) => Err(code),
                    },
                    false => result,
                };
                let bytes = result.map_or(0, |()| packet.size.into());
                counters::request(msg.sender_pid, msg.tag, bytes, before);
                if let Ok(path) = path
                    && result.is_ok()
                    && is_change(msg.tag)
                {
                    match msg.tag {
                        MSG_VFS_MODIFY => growing.add(user, path, now),
                        _ => growing.forget(user, path),
                    }
                    changes.add(path.as_bytes(), msg.sender_pid);
                    watches::done(&mut watched, &mut files, msg.tag, &copy, path, &plan);
                    if msg.tag == MSG_VFS_RENAME
                        && let Ok(target) = Shm::open(packet.shm_id as usize)
                    {
                        let len = target.len().min(packet.size as usize);
                        changes.add(&target[..len], msg.sender_pid);
                    }
                }
                // Folders of new accounts are found from now on.
                let accounts = path.is_ok_and(|p| p.ends_with("accounts"));
                let changes = matches!(msg.tag, MSG_VFS_WRITE_FILE | MSG_VFS_RENAME);
                if changes && accounts && result.is_ok() {
                    files.read_accounts();
                }
                if let Ok(path) = path
                    && result.is_ok()
                    && matches!(
                        msg.tag,
                        MSG_VFS_STAT | MSG_VFS_READDIR | MSG_VFS_WRITE_FILE | MSG_VFS_CREATE
                    )
                    && watches::is_quiet(&watched, &files, path)
                {
                    packet.flags |= VFS_WATCHED;
                }
                packet.status = result.err().unwrap_or(0) as i32;
                pack_msg(MSG_VFS_ACK, &packet)
            }
            _ => IpcMessage::new(MSG_VFS_ACK),
        };
        // Before the answer, so that the counter is ready when the program looks at it again.
        watches::tell(&mut watched);
        let _ = port_reply(&msg, &reply);
        if !files.is_waiting() {
            waits_since = None;
        } else if now >= *waits_since.get_or_insert(now) + LONGEST_WAIT_MS {
            lost = lost.and(files.sync());
            waits_since = None;
        }
    }
}

/// Whether a request changes files or folders.
fn is_change(tag: u64) -> bool {
    matches!(
        tag,
        MSG_VFS_WRITE_FILE
            | MSG_VFS_CREATE
            | MSG_VFS_WRITE_AT
            | MSG_VFS_MODIFY
            | MSG_VFS_SHORTEN
            | MSG_VFS_MKDIR
            | MSG_VFS_BATCH
            | MSG_VFS_REMOVE
            | MSG_VFS_RENAME
    )
}

/// Allows programs made for Linux if an administrator has chosen that. Before 0.7.168 a package with
/// Debian brought them, and they always ran. Its files stay, but not as a package.
fn start_linux(files: &mut Files) {
    if files.stat(linux::OLD_PACKAGE).is_ok() {
        if files.stat(linux::SETTINGS).is_err() {
            let _ = files.write(linux::SETTINGS, linux::ON.as_bytes());
        }
        let _ = files.remove(linux::OLD_PACKAGE);
    }
    let mut text = [0; 1024];
    let len = files.read(linux::SETTINGS, 0, &mut text).unwrap_or(0);
    if core::str::from_utf8(&text[..len]).is_ok_and(linux::is_on) {
        // Computers with 32 bits cannot do it.
        let _ = libdelta::allow_linux(true);
    }
}

/// Text of `size` bytes, without the zeros behind it.
fn text(bytes: &[u8], size: usize) -> Result<&str> {
    let bytes = bytes.get(..size).ok_or(errno::EINVAL)?;
    let bytes = bytes.split(|b| *b == 0).next().unwrap_or(&[]);
    core::str::from_utf8(bytes).map_err(|_| errno::EINVAL)
}

/// The place of the removable disk `usb/<number>` or `sd/<number>`.
fn removable_place(files: &Files, name: &str) -> Option<usize> {
    let (driver, number) = name.split_once('/')?;
    let service = match driver {
        "usb" => SVC_USB,
        "sd" => SVC_SD,
        _ => return None,
    };
    let disk = (service_lookup(service).ok()?, number.parse().ok()?);
    (0..vfs_core::MAX_REMOVABLE).find(|place| {
        files
            .removable(*place)
            .is_some_and(|d| d.disk().place() == disk)
    })
}

/// Wrong passwords of programs: for the kernel console, and for a new password.
#[derive(Default)]
struct Guards {
    console: Guard,
    change: Guard,
}

/// The passwords of a request, which others could change meanwhile.
struct Secret {
    bytes: [u8; 2 * PASSWORD_MAX + 1],
    len: usize,
}

impl Secret {
    fn read(packet: &VfsPacket) -> Result<Self> {
        let len = packet.size as usize;
        let mut bytes = [0; 2 * PASSWORD_MAX + 1];
        let place = bytes.get_mut(..len).ok_or(errno::EINVAL)?;
        if len > 0 {
            let memory = Shm::open(packet.shm_id as usize)?;
            place.copy_from_slice(memory.get(..len).ok_or(errno::EINVAL)?);
        }
        Ok(Self { bytes, len })
    }

    fn text(&self) -> Result<&str> {
        core::str::from_utf8(&self.bytes[..self.len]).map_err(|_| errno::EINVAL)
    }
}

fn log_in(files: &mut Files, packet: &mut VfsPacket, name: &str, known: &mut Known) -> Result<()> {
    let secret = Secret::read(packet)?;
    let mut slow = |salt: &Salt, password: &str| known.hash(salt, password);
    match packet.offset {
        LOGIN_LOCK if name.is_empty() => files.lock(),
        LOGIN_ALL_OUT if name.is_empty() => files.log_out_all(),
        LOGIN_CHECK => {
            let answer = files.check_password(name, secret.text()?, &mut slow);
            return answer.map(drop).map_err(Error::errno);
        }
        _ => files
            .log_in(name, secret.text()?, &mut slow)
            .map_err(Error::errno)?,
    }
    packet.offset = files.session_user().into();
    Ok(())
}

fn change_account(
    files: &mut Files,
    packet: &VfsPacket,
    name: &str,
    caller: &Caller,
    guard: &mut Guard,
    known: &mut Known,
) -> Result<()> {
    let now = uptime_ms();
    let secret = Secret::read(packet)?;
    let change = Change::read(packet.offset, secret.text()?).ok_or(errno::EINVAL)?;
    // Only for the own account the old password counts. Others must not start the counting anew.
    let own = matches!(caller, Caller::Account(session) if session.name() == name);
    let guesses = own && matches!(change, Change::Password { .. });
    if guesses && guard.wait(now) > 0 {
        return Err(errno::EAGAIN);
    }
    let seed = *known.seed.get_or_insert_with(seed);
    let mut slow = |salt: &Salt, password: &str| known.hash(salt, password);
    let answer = files.change_account(name, change, seed, &mut slow);
    if guesses && matches!(answer, Ok(()) | Err(Error::Refused(Refusal::WrongPassword))) {
        guard.tried(now, answer.is_ok());
    }
    answer.map_err(Error::errno)
}

/// Lets the program `pid` use the kernel console if it knows the password of the head
/// administrator.
fn open_console(
    files: &mut Files,
    packet: &mut VfsPacket,
    name: &str,
    caller: &Caller,
    guard: &mut Guard,
    known: &mut Known,
    pid: usize,
) -> Result<()> {
    let now = uptime_ms();
    packet.offset = guard.wait(now);
    if packet.offset > 0 && !name.is_empty() {
        return Err(errno::EAGAIN);
    }
    let secret = Secret::read(packet)?;
    let mut slow = |salt: &Salt, password: &str| known.hash(salt, password);
    let system = *caller == Caller::System;
    let answer = files.check_console(system, name, secret.text()?, &mut slow);
    if !name.is_empty() && !known.wants() {
        guard.tried(now, answer.is_ok());
    }
    answer?;
    libdelta::kernel_console(ask::ALLOW, 0, pid as u64, 0).map(drop)
}

fn eject_disc(files: &mut Files, drive: usize) -> Result<()> {
    let disk = files.disk_mut(drive).ok_or(errno::ENOENT)?;
    disk.disk_mut().eject().map_err(Error::errno)?;
    files.change_disc(drive);
    Ok(())
}

/// Mounts discs that were put into a CD drive and forgets those taken out.
fn check_discs(files: &mut Files) {
    for index in 0..MAX_DISKS {
        let Some(disk) = files.disk_mut(index) else {
            continue;
        };
        if disk.disk().disc && disk.disk_mut().refresh() {
            files.change_disc(index);
        }
    }
}

/// Differs every time, for the salt of passwords: the counter of the processor and the time.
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

/// Memory to keep the files of programs and libraries that were read last, or `None` if the
/// computer has too little for it.
fn large_memory() -> Option<&'static mut [u8]> {
    const LEAST: usize = 2 * 1024 * 1024;
    let free = libdelta::sys_caps().ok()?.ram_free_bytes / 20;
    let bytes = usize::try_from(free).unwrap_or(usize::MAX).min(MOST_LARGE);
    if bytes < LEAST {
        return None;
    }
    let bytes = bytes - bytes % LARGE_BYTES;
    let start = vm_allocate(bytes / PAGE).ok()?;
    // SAFETY: as in `cache_memory`.
    Some(unsafe { core::slice::from_raw_parts_mut(start, bytes) })
}

/// Memory for changes that are not on the disk yet.
fn waiting_memory() -> Result<&'static mut Waiting> {
    let start = vm_allocate(size_of::<Waiting>().div_ceil(PAGE))?.cast::<Waiting>();
    const { assert!(align_of::<Waiting>() <= PAGE) };
    // SAFETY: fresh memory of at least this size at the start of a page, used nowhere else and never
    // freed. All of it is zero, which is `Waiting::EMPTY`: it has only numbers and one `false`.
    Ok(unsafe { &mut *start })
}

fn cache_memory() -> Result<&'static mut [u8]> {
    let start = vm_allocate(CACHE_BYTES.div_ceil(PAGE))?;
    // SAFETY: fresh zeroed memory of at least this size, used nowhere else and never freed.
    Ok(unsafe { core::slice::from_raw_parts_mut(start, CACHE_BYTES) })
}

/// The path of a request. A long one is copied to `long`, so that it cannot change any more.
/// `own` is the number of our own memory, which nobody may make us unmap.
fn path<'a>(packet: &'a VfsPacket, own: u64, long: &'a mut [u8; VFS_LONG_PATH]) -> Result<&'a str> {
    let len = usize::from(packet.path_len);
    let path = if packet.flags & VFS_PATH_IN_MEMORY != 0 {
        let number = u64::from_le_bytes(*packet.path.first_chunk().ok_or(errno::EINVAL)?);
        if number == own || number == packet.shm_id {
            return Err(errno::EINVAL);
        }
        let memory = Shm::open(number as usize)?;
        let to = long.get_mut(..len).ok_or(errno::EINVAL)?;
        to.copy_from_slice(memory.get(..len).ok_or(errno::EINVAL)?);
        Some(&*to)
    } else {
        packet.path.get(..len)
    };
    let path = path.and_then(|p| core::str::from_utf8(p).ok());
    path.ok_or(errno::EINVAL)
}

/// Whether `caller` may make the request: plain accounts do not change `/system` or look into
/// the folders of others, only the system logs in (see `vfs_core::accounts::allowed`).
fn permitted(files: &Files, caller: &Caller, tag: u64, path: Result<&str>) -> Result<()> {
    let access = match tag {
        MSG_VFS_STAT | MSG_VFS_READ_FILE | MSG_VFS_READDIR | MSG_VFS_STATFS => Access::Read,
        // Anyone can also pull it out.
        MSG_VFS_EJECT => Access::Read,
        MSG_VFS_FORMAT | MSG_VFS_LABEL => Access::Disk,
        MSG_VFS_SYNC => return Ok(()),
        MSG_VFS_LINUX => {
            return match caller {
                Caller::System => Ok(()),
                Caller::Account(session) if session.admin => Ok(()),
                _ => Err(errno::EPERM),
            };
        }
        // Except for new paths, only its own list.
        MSG_VFS_WATCH if *caller != Caller::Nobody && path == Ok("") => return Ok(()),
        MSG_VFS_WATCH => Access::Read,
        MSG_VFS_LOGIN | MSG_VFS_CHANGES if *caller == Caller::System => return Ok(()),
        MSG_VFS_ACCOUNT | MSG_VFS_CONSOLE if *caller != Caller::Nobody => return Ok(()),
        MSG_VFS_LOGIN | MSG_VFS_CHANGES | MSG_VFS_ACCOUNT | MSG_VFS_CONSOLE => {
            return Err(errno::EPERM);
        }
        _ => Access::Write,
    };
    let moves = matches!(tag, MSG_VFS_REMOVE | MSG_VFS_RENAME);
    if moves && *caller != Caller::System && accounts::is_home(files.names(), path?) {
        return Err(errno::EACCES);
    }
    match accounts::allowed(caller, files.names(), path?, access) {
        true => Ok(()),
        false => Err(errno::EACCES),
    }
}

fn handle(
    files: &mut Files,
    tag: u64,
    packet: &mut VfsPacket,
    path: &str,
    caller: &Caller,
) -> Result<()> {
    let memory = || Shm::open(packet.shm_id as usize);
    let size = packet.size as usize;

    match tag {
        MSG_VFS_LINUX => libdelta::allow_linux(packet.offset == 1)?,
        MSG_VFS_STAT => {
            let entry = files.stat(path).map_err(Error::errno)?;
            packet.size = u32::try_from(entry.size).unwrap_or(u32::MAX);
            packet.shm_id = entry.size;
            packet.is_dir = entry.is_dir.into();
            packet.offset = files.owner(path).into();
        }
        MSG_VFS_READ_FILE | MSG_VFS_READDIR => {
            let mut memory = memory()?;
            let len = size.min(memory.len());
            let out = &mut memory[..len];
            let len = if tag == MSG_VFS_READDIR {
                files.list(path, out)
            } else {
                files.read(path, packet.offset, out)
            };
            packet.size = len.map_err(Error::errno)? as u32;
        }
        MSG_VFS_WRITE_FILE => {
            let memory = memory()?;
            let data = memory.get(..size).ok_or(errno::EINVAL)?;
            files.write(path, data).map_err(Error::errno)?;
        }
        MSG_VFS_CREATE => files.create(path, packet.offset).map_err(Error::errno)?,
        MSG_VFS_WRITE_AT => {
            let memory = memory()?;
            let data = memory.get(..size).ok_or(errno::EINVAL)?;
            match packet.flags & VFS_WRITE_SOON {
                0 => files.write_at(path, packet.offset, data),
                _ => files.write_at_soon(path, packet.offset, data),
            }
            .map_err(Error::errno)?;
        }
        MSG_VFS_MODIFY => {
            let memory = memory()?;
            let data = memory.get(..size).ok_or(errno::EINVAL)?;
            files
                .modify(path, packet.offset, data)
                .map_err(Error::errno)?;
        }
        MSG_VFS_SHORTEN => files.shorten(path, packet.offset).map_err(Error::errno)?,
        MSG_VFS_LABEL => {
            let memory = if size > 0 { Some(memory()?) } else { None };
            let label = text(memory.as_deref().unwrap_or(&[]), size)?;
            files.set_label(path, label).map_err(Error::errno)?;
        }
        MSG_VFS_FORMAT => {
            let kind = packet.offset as u8;
            let memory = if size > 0 { Some(memory()?) } else { None };
            let label = match text(memory.as_deref().unwrap_or(&[]), size)? {
                "" if kind == PARTITION_FAT32 => "HOLLOW",
                "" => "DATA",
                label => label,
            };
            if let Some(place) = path.strip_prefix("/dev/") {
                let table = match packet.offset & !0xFF {
                    FORMAT_GPT => Table::Gpt,
                    _ => Table::Mbr,
                };
                let place = removable_place(files, place).ok_or(errno::ENOENT)?;
                return files
                    .format_place(place, table, kind, label, uptime_ms())
                    .map_err(Error::errno);
            }
            let table = match packet.offset & !0xFF {
                0 => None,
                FORMAT_MBR => Some(Table::Mbr),
                FORMAT_GPT => Some(Table::Gpt),
                _ => return Err(errno::EINVAL),
            };
            match table {
                None => files.format(path, kind, label),
                Some(table) => files.format_disk(path, table, kind, label, uptime_ms()),
            }
            .map_err(Error::errno)?
        }
        MSG_VFS_BATCH => {
            let memory = memory()?;
            let bytes = usize::try_from(packet.offset).map_err(|_| errno::EINVAL)?;
            let data = memory.get(..bytes).ok_or(errno::EINVAL)?;
            let names = *files.names();
            let allowed = |path: &str, removes: bool| {
                let home = *caller != Caller::System && accounts::is_home(&names, path);
                !(removes && home) && accounts::allowed(caller, &names, path, Access::Write)
            };
            files.batch(path, data, &allowed).map_err(Error::errno)?;
        }
        MSG_VFS_MKDIR => files.make_dir(path).map_err(Error::errno)?,
        MSG_VFS_REMOVE => files.remove(path).map_err(Error::errno)?,
        MSG_VFS_RENAME => {
            let memory = memory()?;
            let target = memory.get(..size).ok_or(errno::EINVAL)?;
            let target = core::str::from_utf8(target).map_err(|_| errno::EINVAL)?;
            if !accounts::allowed(caller, files.names(), target, Access::Write) {
                return Err(errno::EACCES);
            }
            files.rename(path, target).map_err(Error::errno)?;
        }
        MSG_VFS_STATFS => {
            let mut memory = memory()?;
            const ENTRY: usize = size_of::<VfsPartitionStat>();
            let mut places = memory.as_chunks_mut::<ENTRY>().0.iter_mut();
            let mut count = 0;
            files.statistics(|stat| {
                if let Some(place) = places.next().filter(|_| count < size) {
                    // SAFETY: the place has the size of the structure. Alignment is not assumed.
                    unsafe {
                        place
                            .as_mut_ptr()
                            .cast::<VfsPartitionStat>()
                            .write_unaligned(stat)
                    };
                    count += 1;
                }
            });
            packet.size = count as u32;
        }
        _ => return Err(errno::ENOSYS),
    }
    Ok(())
}
