#![no_std]
#![no_main]

//! The pager: writes pages of memory that the kernel gives it to the swap file `/user/.swap` and
//! reads them back. `/user/config/swap` holds the size of the file in MiB, `0` for none, maybe with the
//! size before that behind it (`swapon` in `apps/utilities/systools`). Without it an installed system gets a file as large as the memory of the computer, within limits, if the disk
//! has room for it.

use core::convert::Infallible;

use libdelta::delta_abi::{
    IpcMessage, MSG_VFS_READ_FILE, MSG_VFS_WRITE_AT, SVC_VFS, SWAP_PAGES, SWAP_READ,
    VFS_WRITE_SOON, VfsPacket, errno, pack_msg, unpack_msg,
};
use libdelta::{
    Result, Shm, fs, port_call, println, swap_next, swap_start, sys_caps, wait_for_service,
};

const FILE: &str = "/user/.swap";
const SIZE: &str = "/user/config/swap";
/// Only on disks where the system is installed, not on CDs.
const INSTALLED: &str = "/boot/hollow-star/installed";
const PAGE: usize = 4096;
const MIB: u64 = 1024 * 1024;
/// Limits of the size that nobody has chosen, in MiB.
const LEAST: u64 = 128;
const MOST: u64 = 512;
/// The largest size that the kernel accepts.
const LIMIT: u64 = 4096;

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    match keep_swap_file() {
        Ok(never) => match never {},
        Err(code) => {
            println!("[swap]   The pager ends: error {code}");
            1
        }
    }
}

fn keep_swap_file() -> Result<Infallible> {
    // All memory it needs, before memory is scarce.
    let server = wait_for_service(SVC_VFS);
    let mut buffer = Shm::new(SWAP_PAGES * PAGE)?;
    buffer.allow(server)?;
    loop {
        match start() {
            Ok(0) => {}
            Ok(mib) => println!("[swap]   {FILE}, {mib} MiB"),
            Err(code) => {
                println!("[swap]   No swap file: error {code}");
                let _ = fs::remove(FILE);
                swap_start(0)?;
            }
        }
        match work(server, &mut buffer) {
            // Somebody has written another size.
            Err(errno::EAGAIN) => {}
            other => return other,
        }
    }
}

/// Makes the file and tells the kernel. Returns its size in MiB, `0` for none.
fn start() -> Result<u64> {
    let mib = size();
    let bytes = mib * MIB;
    // Its contents do not matter after a start.
    if fs::stat(FILE).ok().map(|file| file.size as u64) != Some(bytes) {
        let _ = fs::remove(FILE);
        if mib > 0 {
            fs::create(FILE, bytes)?;
        }
    }
    swap_start((bytes / PAGE as u64) as usize)?;
    Ok(mib)
}

fn work(server: usize, buffer: &mut Shm) -> Result<Infallible> {
    let mut good = true;
    loop {
        let (kind, first, count) = swap_next(buffer, good)?;
        let result = transfer(server, buffer, kind, first, count);
        if let Err(code) = result {
            println!("[swap]   Page {first}: error {code}");
        }
        good = result.is_ok();
    }
}

/// The size of the file in MiB, `0` for none.
fn size() -> u64 {
    if let Ok(text) = fs::read(SIZE)
        && let Some(mib) = core::str::from_utf8(&text)
            .ok()
            .and_then(|text| text.split_whitespace().next()?.parse::<u64>().ok())
    {
        return mib.min(LIMIT);
    }
    if fs::stat(INSTALLED).is_err() {
        return 0;
    }
    let memory = sys_caps().map_or(0, |caps| caps.ram_total_bytes) / MIB;
    let wanted = memory.clamp(LEAST, MOST);
    let mut free = fs::stat(FILE).map_or(0, |file| file.size as u64 / MIB);
    let _ = fs::partitions(|partition| {
        if partition.path == "/user" {
            free += partition.free_bytes / MIB;
        }
    });
    // Most of the disk is for files.
    if free >= 3 * wanted { wanted } else { 0 }
}

fn transfer(server: usize, buffer: &Shm, kind: u32, first: u32, count: u32) -> Result<()> {
    let tag = match kind {
        SWAP_READ => MSG_VFS_READ_FILE,
        _ => MSG_VFS_WRITE_AT,
    };
    let mut packet = VfsPacket::for_path(FILE.as_bytes());
    packet.shm_id = buffer.id() as u64;
    packet.offset = u64::from(first) * PAGE as u64;
    packet.size = count * PAGE as u32;
    // Nobody needs the pages after a power failure.
    packet.flags = VFS_WRITE_SOON;
    let request: IpcMessage = pack_msg(tag, &packet);
    let reply = port_call(server, &request)?;
    let reply = unpack_msg::<VfsPacket>(&reply).ok_or(errno::EIO)?;
    match reply.status {
        0 if reply.size == packet.size => Ok(()),
        0 => Err(errno::EIO),
        code => Err(code as isize),
    }
}
