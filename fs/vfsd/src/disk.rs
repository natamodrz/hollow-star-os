//! Disks of the disk server (`svc.blk`).

use core::cell::RefCell;

use libdelta::delta_abi::{
    MSG_SD_EJECT, MSG_SD_FLUSH, MSG_SD_INFO, MSG_SD_READ, MSG_SD_WRITE, SD_INFO_CARD, SD_INFO_DISC,
    SdIoPacket, pack_msg, unpack_msg,
};
use libdelta::{Shm, port_call, uptime_ms};
use vfs_core::disk::{Disk, Error, Result, SECTOR};

use crate::counters;

/// Size of the memory shared with the disk server.
pub const BUFFER: usize = 64 * 1024;

pub struct RemoteDisk<'a> {
    server: usize,
    number: usize,
    sectors: u64,
    name: [u8; 40],
    /// A CD or DVD drive, whose disc can change.
    pub disc: bool,
    /// A memory card.
    card: bool,
    buffer: &'a RefCell<Shm>,
}

impl<'a> RemoteDisk<'a> {
    pub fn open(server: usize, number: usize, buffer: &'a RefCell<Shm>) -> Result<Self> {
        let mut disk = Self {
            server,
            number,
            sectors: 0,
            name: [0; _],
            disc: false,
            card: false,
            buffer,
        };
        let info = disk.request(MSG_SD_INFO, 0, 0)?;
        disk.sectors = info.lba;
        disk.disc = info.shm_id & SD_INFO_DISC != 0;
        disk.card = info.shm_id & SD_INFO_CARD != 0;
        disk.name.copy_from_slice(&buffer.borrow()[..40]);
        Ok(disk)
    }

    /// Asks for the size again. Returns whether the disc changed.
    pub fn refresh(&mut self) -> bool {
        let sectors = self.request(MSG_SD_INFO, 0, 0).map_or(0, |info| info.lba);
        let changed = sectors != self.sectors;
        self.sectors = sectors;
        changed
    }

    /// Opens the drive.
    pub fn eject(&mut self) -> Result<()> {
        self.request(MSG_SD_EJECT, 0, 0)?;
        self.sectors = 0;
        Ok(())
    }

    /// The server, and its number there.
    pub fn place(&self) -> (usize, usize) {
        (self.server, self.number)
    }

    fn request(&self, tag: u64, lba: u64, sectors: usize) -> Result<SdIoPacket> {
        let packet = SdIoPacket {
            lba,
            shm_id: self.buffer.borrow().id() as u64,
            count: sectors as u32,
            status: self.number as i32,
        };
        let start = uptime_ms();
        let reply = port_call(self.server, &pack_msg(tag, &packet)).map_err(|_| Error::Io)?;
        if matches!(tag, MSG_SD_READ | MSG_SD_WRITE) {
            let (write, ms) = (tag == MSG_SD_WRITE, uptime_ms() - start);
            counters::disk(self.server, self.number, write, sectors, ms);
        }
        let reply = unpack_msg::<SdIoPacket>(&reply).ok_or(Error::Io)?;
        if reply.status == 0 {
            Ok(reply)
        } else {
            Err(Error::Io)
        }
    }
}

impl Disk for RemoteDisk<'_> {
    fn sectors(&self) -> u64 {
        self.sectors
    }

    fn is_disc(&self) -> bool {
        self.disc
    }

    fn is_card(&self) -> bool {
        self.card
    }

    fn name(&self) -> &str {
        let name = core::str::from_utf8(&self.name).unwrap_or("");
        name.trim_matches([' ', '\0'])
    }

    fn read(&mut self, mut lba: u64, data: &mut [u8]) -> Result<()> {
        for part in data.chunks_mut(BUFFER) {
            let sectors = part.len() / SECTOR;
            self.request(MSG_SD_READ, lba, sectors)?;
            part.copy_from_slice(&self.buffer.borrow()[..part.len()]);
            lba += sectors as u64;
        }
        Ok(())
    }

    fn write(&mut self, mut lba: u64, data: &[u8]) -> Result<()> {
        for part in data.chunks(BUFFER) {
            let sectors = part.len() / SECTOR;
            self.buffer.borrow_mut()[..part.len()].copy_from_slice(part);
            self.request(MSG_SD_WRITE, lba, sectors)?;
            lba += sectors as u64;
        }
        Ok(())
    }

    fn flush(&mut self) -> Result<()> {
        self.request(MSG_SD_FLUSH, 0, 0).map(drop)
    }
}
