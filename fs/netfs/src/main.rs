#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! Server of network drives (`svc.netfs`): folders of FTP and Windows file servers as `/net/<name>`.
//!
//! It answers the same requests as `svc.vfs`. The main thread only looks up whose drive a request is
//! for; every drive has a thread of its own, so that a slow server holds up nothing but its drive.

mod mailbox;
mod net;
mod news;
mod worker;

use core::fmt::Write;
use core::sync::atomic::{AtomicU32, Ordering};

use libdelta::delta_abi::{
    IpcMessage, MSG_NETFS_CONNECT, MSG_VFS_ACK, MSG_VFS_EJECT, MSG_VFS_READDIR, MSG_VFS_STAT,
    NET_FOLDER, NETFS_NAME, SVC_NETFS, VfsPacket, errno, pack_msg, unpack_msg,
};
use libdelta::{
    Result, Shm, fs, port_create, port_recv_timeout, port_reply, process_user, service_register,
};
use mailbox::{CLOSED, Mailbox, OPEN};
use netdrive::text::Text;

/// Most drives at a time, of all accounts.
const DRIVES: usize = 6;
/// How often drives of accounts that have logged out are looked for.
const CHECK_MS: usize = 5000;

static MAILBOXES: [Mailbox; DRIVES] = [const { Mailbox::new() }; DRIVES];
/// Grows with every change, so that windows know when to look again.
static CHANGES: AtomicU32 = AtomicU32::new(1);

type Name = Text<NETFS_NAME>;

/// Whose a drive is.
#[derive(Clone, Copy, Default)]
struct Drive {
    user: u32,
    name: Name,
    /// Its thread is running, also after the drive was closed.
    started: bool,
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    serve().map_or(1, |()| 0)
}

fn serve() -> Result<()> {
    let port = port_create(16)?;
    service_register(SVC_NETFS, port)?;
    let mut drives = [Drive::default(); DRIVES];
    loop {
        let msg = match port_recv_timeout(port, CHECK_MS) {
            Err(errno::EAGAIN | errno::EINTR) => {
                close_foreign(&drives);
                continue;
            }
            msg => msg?,
        };
        let Some(mut packet) = unpack_msg::<VfsPacket>(&msg) else {
            let _ = port_reply(&msg, &IpcMessage::new(MSG_VFS_ACK));
            continue;
        };
        // `None`: the thread of the drive answers.
        if let Some(result) = handle(&mut drives, &msg, &mut packet) {
            answer(&msg, packet, result);
        }
    }
}

fn answer(msg: &IpcMessage, mut packet: VfsPacket, result: Result<()>) {
    packet.status = result.err().unwrap_or(0) as i32;
    let _ = port_reply(msg, &pack_msg(MSG_VFS_ACK, &packet));
}

/// The account that a program works for. Those of the system work for the one that uses the computer.
fn user_of(pid: u64) -> Result<u32> {
    match process_user(pid as usize) {
        Ok(0) => Ok(fs::session().map_or(0, |session| session.user)),
        Ok(user) => Ok(user),
        Err(_) => Err(errno::EPERM),
    }
}

fn handle(
    drives: &mut [Drive; DRIVES],
    msg: &IpcMessage,
    packet: &mut VfsPacket,
) -> Option<Result<()>> {
    let user = match user_of(msg.sender_pid) {
        Ok(user) => user,
        Err(code) => return Some(Err(code)),
    };
    let copy = *packet;
    let Ok(path) = core::str::from_utf8(copy.path_bytes()) else {
        return Some(Err(errno::EINVAL));
    };
    if msg.tag == MSG_NETFS_CONNECT {
        return connect(drives, msg, user, path).err().map(Err);
    }
    let Some(rest) = path.strip_prefix(NET_FOLDER) else {
        return Some(Err(errno::EINVAL));
    };
    let name = rest.trim_matches('/').split('/').next().unwrap_or("");
    if name.is_empty() {
        return Some(match msg.tag {
            MSG_VFS_STAT => {
                packet.size = CHANGES.load(Ordering::Relaxed);
                packet.shm_id = packet.size.into();
                packet.is_dir = 1;
                Ok(())
            }
            MSG_VFS_READDIR => list(drives, user, packet),
            _ => Err(errno::EACCES),
        });
    }
    let own = |(i, drive): (usize, &Drive)| {
        MAILBOXES[i].state() == OPEN && drive.user == user && *drive.name == *name
    };
    let Some(index) = drives.iter().enumerate().position(own) else {
        return Some(Err(errno::ENOENT));
    };
    if msg.tag == MSG_VFS_EJECT {
        // Nothing new gets in; the thread answers when it has finished what came before.
        MAILBOXES[index].close();
    }
    MAILBOXES[index].send(msg).err().map(Err)
}

/// Writes the names of the drives, one in each line.
fn list(drives: &[Drive; DRIVES], user: u32, packet: &mut VfsPacket) -> Result<()> {
    let mut text = Text::<{ DRIVES * (NETFS_NAME + 10) }>::default();
    for (drive, mailbox) in drives.iter().zip(&MAILBOXES) {
        if mailbox.state() == OPEN && drive.user == user {
            let _ = writeln!(text, "[DIR]  {}/", &*drive.name);
        }
    }
    let mut memory = Shm::open(packet.shm_id as usize)?;
    let len = text.len().min(memory.len()).min(packet.size as usize);
    memory[..len].copy_from_slice(&text.as_bytes()[..len]);
    packet.size = len as u32;
    Ok(())
}

/// Lets a free thread connect a new drive.
fn connect(drives: &mut [Drive; DRIVES], msg: &IpcMessage, user: u32, wish: &str) -> Result<()> {
    let free = |mailbox: &Mailbox| mailbox.state() == CLOSED && mailbox.is_empty();
    let index = MAILBOXES.iter().position(free).ok_or(errno::ENOMEM)?;
    let name = free_name(drives, user, wish)?;
    if !drives[index].started {
        worker::start(index)?;
        drives[index].started = true;
    }
    (drives[index].user, drives[index].name) = (user, name);
    MAILBOXES[index].open(&name);
    MAILBOXES[index].send(msg)
}

/// `wish`, or something like it that no drive of the account has.
fn free_name(drives: &[Drive; DRIVES], user: u32, wish: &str) -> Result<Name> {
    let plain = |c: char| !c.is_control() && !matches!(c, '/' | '\\' | '|');
    if wish.is_empty() || wish.starts_with('.') || !wish.chars().all(plain) {
        return Err(errno::EINVAL);
    }
    for number in 1..=DRIVES + 1 {
        let mut ending = Text::<4>::default();
        if number > 1 {
            let _ = write!(ending, " {number}");
        }
        let mut end = wish.len().min(NETFS_NAME - ending.len());
        while !wish.is_char_boundary(end) {
            end -= 1;
        }
        let mut name = Name::new(wish[..end].trim_end())?;
        name.add(&ending)?;
        let taken = |(drive, mailbox): (&Drive, &Mailbox)| {
            mailbox.state() != CLOSED && drive.user == user && *drive.name == *name
        };
        if !drives.iter().zip(&MAILBOXES).any(taken) {
            return Ok(name);
        }
    }
    Err(errno::ENOMEM)
}

/// Closes the drives of accounts that have logged out.
fn close_foreign(drives: &[Drive; DRIVES]) {
    if MAILBOXES.iter().all(|mailbox| mailbox.state() != OPEN) {
        return;
    }
    let Ok(users) = fs::read_part("/proc/users", 0, 256) else {
        return;
    };
    let users = core::str::from_utf8(&users).unwrap_or("");
    for (drive, mailbox) in drives.iter().zip(&MAILBOXES) {
        let here = |line: &str| line.parse() == Ok(drive.user);
        if mailbox.state() == OPEN && drive.user != 0 && !users.lines().any(here) {
            mailbox.close();
            // Nobody waits for an answer to this one.
            let _ = mailbox.send(&IpcMessage::new(MSG_VFS_EJECT));
        }
    }
}
