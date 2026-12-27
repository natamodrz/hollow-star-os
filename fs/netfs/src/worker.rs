//! The thread of one drive.

use core::fmt::{self, Write};
use core::sync::atomic::Ordering;

use libdelta::delta_abi::{
    IpcMessage, MSG_NETFS_CONNECT, MSG_VFS_CREATE, MSG_VFS_EJECT, MSG_VFS_MKDIR, MSG_VFS_MODIFY,
    MSG_VFS_READ_FILE, MSG_VFS_READDIR, MSG_VFS_REMOVE, MSG_VFS_RENAME, MSG_VFS_SHORTEN,
    MSG_VFS_STAT, MSG_VFS_STATFS, MSG_VFS_WRITE_AT, MSG_VFS_WRITE_FILE, NET_FOLDER, NETFS_FTP,
    NETFS_SMB, VfsPacket, VfsPartitionStat, errno, unpack_msg, vm_prot,
};
use libdelta::{Result, Shm, thread_create, thread_exit, vm_allocate, vm_protect};
use netdrive::ftp::{self, Ftp};
use netdrive::smb::{self, Smb};
use netdrive::text::Text;
use netdrive::{Address, Drive};

use crate::mailbox::{CLOSED, CLOSING, Mailbox, OPEN};
use crate::net::Internet;
use crate::news::{Growing, News};
use crate::{CHANGES, MAILBOXES, answer};

const PAGE: usize = 4096;
const STACK_PAGES: usize = 24;
/// For the packets or lists of a drive.
const MEMORY: usize = if smb::BUFFER > ftp::LIST {
    smb::BUFFER
} else {
    ftp::LIST
};

/// Starts the thread of a mailbox, which ends only if there is nothing to wake it with.
pub fn start(index: usize) -> Result<()> {
    let stack = vm_allocate(STACK_PAGES)?;
    // SAFETY: nothing uses the new pages yet. A thread that needs more than the others is stopped
    // here and does not write over other memory.
    unsafe { vm_protect(stack, 1, vm_prot::RO) }?;
    let top = stack as usize + STACK_PAGES * PAGE;
    // SAFETY: `top` is the end of a new stack of its own; `run` never returns.
    unsafe { thread_create(run, top, index) }?;
    MAILBOXES[index].wait_for_thread()
}

extern "C" fn run(index: usize) -> ! {
    let mailbox = &MAILBOXES[index];
    if !mailbox.prepare() {
        thread_exit(1);
    }
    let memory = loop {
        if let Ok(start) = vm_allocate(MEMORY.div_ceil(PAGE)) {
            // SAFETY: fresh zeroed memory of at least this size, used only here and never freed.
            break unsafe { core::slice::from_raw_parts_mut(start, MEMORY) };
        }
        // The caller learns that there is no room.
        let msg = mailbox.receive();
        refuse(&msg, errno::ENOMEM);
        mailbox.set_state(CLOSED);
        mailbox.done();
    };
    loop {
        let msg = mailbox.receive();
        // The first request for a new drive; others came too late for the last one.
        match unpack_msg::<VfsPacket>(&msg) {
            Some(packet) if msg.tag == MSG_NETFS_CONNECT => {
                let result = address(&packet).and_then(|address| match packet.offset {
                    NETFS_FTP => serve(
                        mailbox,
                        &msg,
                        &mut Ftp::new(Internet::new(), address, memory),
                    ),
                    NETFS_SMB => serve(
                        mailbox,
                        &msg,
                        &mut Smb::new(Internet::new(), address, memory),
                    ),
                    _ => Err(errno::EINVAL),
                });
                memory.fill(0);
                // Before the answer, so that the caller can try again at once.
                mailbox.set_state(CLOSED);
                if let Err(code) = result {
                    refuse(&msg, code);
                }
            }
            _ => refuse(&msg, errno::ENOENT),
        }
        mailbox.done();
    }
}

fn refuse(msg: &IpcMessage, code: isize) {
    let packet = unpack_msg(msg).unwrap_or(VfsPacket::for_path(b""));
    answer(msg, packet, Err(code));
}

/// Reads and clears the address, user and password of a new drive.
fn address(packet: &VfsPacket) -> Result<Address> {
    let mut memory = Shm::open(packet.shm_id as usize)?;
    let len = memory.len().min(packet.size as usize);
    let port = match packet.offset {
        NETFS_FTP => ftp::PORT,
        _ => smb::PORT,
    };
    let text = core::str::from_utf8(&memory[..len]).map_err(|_| errno::EINVAL);
    let address = text.and_then(|text| {
        let mut parts = text.split('\0');
        let mut address = Address::parse(parts.next().unwrap_or(""), port)?;
        let (user, password) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        if !user.is_empty() {
            address.user = Text::new(user)?;
        }
        if !password.is_empty() {
            address.password = Text::new(password)?;
        }
        Ok(address)
    });
    memory[..len].fill(0);
    address
}

/// Connects, and answers requests until the drive is ejected. An error means that it could not be
/// connected.
fn serve(mailbox: &Mailbox, first: &IpcMessage, drive: &mut dyn Drive) -> Result<()> {
    drive.open()?;
    let mut path = Text::<64>::new(NET_FOLDER)?;
    path.add("/")?;
    path.add(&mailbox.name())?;
    mailbox.set_state(OPEN);
    CHANGES.fetch_add(1, Ordering::Relaxed);
    answer(first, VfsPacket::for_path(path.as_bytes()), Ok(()));
    let root = path.len();
    let mut growing = Growing::default();
    loop {
        // The request before has its answer, but the drive stays in use.
        let msg = mailbox.receive();
        if let Some(mut packet) = unpack_msg::<VfsPacket>(&msg)
            && msg.tag != MSG_VFS_EJECT
        {
            let asked = packet;
            let news = News::new(drive, msg.tag, msg.sender_pid, &asked);
            let result = handle(drive, root, msg.tag, &mut packet);
            if let Some(news) = news.filter(|_| result.is_ok()) {
                news.tell(msg.tag, &asked, &mut packet, &mut growing);
            }
            if result.is_ok() && is_change(msg.tag) {
                CHANGES.fetch_add(1, Ordering::Relaxed);
            }
            answer(&msg, packet, result);
        }
        mailbox.done();
        if msg.tag == MSG_VFS_EJECT {
            debug_assert!(mailbox.state() == CLOSING);
            drive.close();
            CHANGES.fetch_add(1, Ordering::Relaxed);
            let packet = unpack_msg(&msg).unwrap_or(VfsPacket::for_path(b""));
            answer(&msg, packet, Ok(()));
            return Ok(());
        }
    }
}

/// Whether a request changes which files there are.
fn is_change(tag: u64) -> bool {
    matches!(
        tag,
        MSG_VFS_WRITE_FILE
            | MSG_VFS_CREATE
            | MSG_VFS_SHORTEN
            | MSG_VFS_MKDIR
            | MSG_VFS_REMOVE
            | MSG_VFS_RENAME
    )
}

/// The part of a path behind the folder of the drive, which is `root` bytes long.
fn inside(path: &[u8], root: usize) -> Result<&str> {
    let path = path.get(root..).ok_or(errno::EINVAL)?;
    let path = core::str::from_utf8(path).map_err(|_| errno::EINVAL)?;
    let path = path.trim_matches('/');
    // The server would leave the folder of the drive.
    if path.split('/').any(|name| matches!(name, "." | "..")) {
        return Err(errno::EINVAL);
    }
    Ok(path)
}

fn handle(drive: &mut dyn Drive, root: usize, tag: u64, packet: &mut VfsPacket) -> Result<()> {
    let copy = *packet;
    let path = inside(copy.path_bytes(), root)?;
    let memory = || Shm::open(copy.shm_id as usize);
    let size = copy.size as usize;
    // The drive itself stays as it is.
    let changes = is_change(tag) || matches!(tag, MSG_VFS_WRITE_AT | MSG_VFS_MODIFY);
    if path.is_empty() && changes && tag != MSG_VFS_MKDIR {
        return Err(errno::EACCES);
    }
    match tag {
        MSG_VFS_STAT => {
            let entry = drive.stat(path)?;
            packet.size = u32::try_from(entry.size).unwrap_or(u32::MAX);
            packet.shm_id = entry.size;
            packet.is_dir = entry.is_dir.into();
        }
        MSG_VFS_READ_FILE => {
            let mut memory = memory()?;
            let len = size.min(memory.len());
            packet.size = drive.read(path, packet.offset, &mut memory[..len])? as u32;
        }
        MSG_VFS_READDIR => {
            let mut memory = memory()?;
            let len = size.min(memory.len());
            let mut lines = Lines {
                out: &mut memory[..len],
                len: 0,
            };
            drive.list(path, &mut |name, entry| {
                let start = lines.len;
                // As `svc.vfs` writes them.
                let written = match entry.is_dir {
                    _ if name.chars().any(|c| c.is_control() || c == '/') => Ok(()),
                    true => writeln!(lines, "[DIR]  {name}/"),
                    false => writeln!(lines, "[FILE] {name} ({} B)", entry.size),
                };
                // No half lines when it is full.
                if written.is_err() {
                    lines.len = start;
                }
            })?;
            packet.size = lines.len as u32;
        }
        MSG_VFS_WRITE_FILE => {
            let memory = memory()?;
            drive.write(path, memory.get(..size).ok_or(errno::EINVAL)?)?;
        }
        MSG_VFS_CREATE => drive.create(path, packet.offset)?,
        MSG_VFS_WRITE_AT => {
            let memory = memory()?;
            let data = memory.get(..size).ok_or(errno::EINVAL)?;
            drive.write_at(path, packet.offset, data)?;
        }
        MSG_VFS_MODIFY => {
            let memory = memory()?;
            let data = memory.get(..size).ok_or(errno::EINVAL)?;
            drive.modify(path, packet.offset, data)?;
        }
        MSG_VFS_SHORTEN => drive.shorten(path, packet.offset)?,
        MSG_VFS_MKDIR => drive.make_dir(path)?,
        MSG_VFS_REMOVE => drive.remove(path)?,
        MSG_VFS_RENAME => {
            let memory = memory()?;
            let target = memory.get(..size).ok_or(errno::EINVAL)?;
            // Only inside the drive.
            let same = target.get(..root) == copy.path_bytes().get(..root);
            if !same || target.get(root) != Some(&b'/') {
                return Err(errno::EINVAL);
            }
            match inside(target, root)? {
                "" => return Err(errno::EINVAL),
                target => drive.rename(path, target)?,
            }
        }
        MSG_VFS_STATFS => {
            let mut memory = memory()?;
            let place = memory.get_mut(..size_of::<VfsPartitionStat>());
            let place = place.ok_or(errno::EINVAL)?;
            let (total_bytes, free_bytes) = drive.space()?;
            let stat = VfsPartitionStat {
                total_bytes,
                free_bytes,
                mount_len: 0,
                fs_len: 0,
                writable: 1,
                expandable: 0,
                mount: [0; 16],
                fs_type: [0; 12],
            };
            // SAFETY: the place has the size of the structure. Alignment is not assumed.
            unsafe {
                let place = place.as_mut_ptr().cast::<VfsPartitionStat>();
                place.write_unaligned(stat);
            }
            packet.size = 1;
        }
        _ => return Err(errno::ENOSYS),
    }
    Ok(())
}

/// Text in memory of the caller.
struct Lines<'a> {
    out: &'a mut [u8],
    len: usize,
}

impl fmt::Write for Lines<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len + text.len();
        let place = self.out.get_mut(self.len..end).ok_or(fmt::Error)?;
        place.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}
