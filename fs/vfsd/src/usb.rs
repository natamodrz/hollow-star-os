//! Disks that are plugged in or out while the system runs.

use core::cell::RefCell;

use libdelta::delta_abi::{MSG_SD_INFO, SVC_SD, SVC_USB, SdIoPacket, pack_msg, unpack_msg};
use libdelta::{Result, Shm, port_call, service_lookup, uptime_ms};
use vfs_core::MAX_REMOVABLE;
use vfs_core::disk::{Cached, Error};

use crate::disk::RemoteDisk;
use crate::{Files, cache_memory};

const CHECK_MS: u64 = 500;

pub struct Usb<'a> {
    buffer: &'a RefCell<Shm>,
    memory: [Option<&'static mut [u8]>; MAX_REMOVABLE],
    /// Disks that the user is about to unplug.
    ejected: [(usize, usize); MAX_REMOVABLE],
    next_check: u64,
}

impl<'a> Usb<'a> {
    /// Allocates all memory at once, because `init` compares free memory.
    pub fn new(buffer: &'a RefCell<Shm>) -> Result<Self> {
        let mut memory = [const { None }; MAX_REMOVABLE];
        for memory in &mut memory {
            *memory = Some(cache_memory()?);
        }
        Ok(Self {
            buffer,
            memory,
            ejected: [(0, 0); MAX_REMOVABLE],
            next_check: 0,
        })
    }

    /// Looks for changes. The driver never calls us, so it cannot wait for us meanwhile.
    pub fn check(&mut self, files: &mut Files<'a>) {
        if uptime_ms() < self.next_check {
            return;
        }
        self.next_check = uptime_ms() + CHECK_MS;
        // Disks of the USB driver, and memory cards of the driver for card readers.
        let mut present = [None; 2 * MAX_REMOVABLE];
        for (list, service) in present.chunks_mut(MAX_REMOVABLE).zip([SVC_USB, SVC_SD]) {
            if let Ok(server) = service_lookup(service) {
                for (i, disk) in list.iter_mut().enumerate() {
                    *disk = number(server, i).map(|number| (server, number));
                }
            }
        }
        for place in 0..MAX_REMOVABLE {
            let known = files.removable(place).map(|disk| disk.disk().place());
            if known.is_some_and(|known| !present.contains(&Some(known))) {
                self.detach(files, place);
            }
        }
        for disk in present.into_iter().flatten() {
            let known =
                |place| files.removable(place).map(|disk| disk.disk().place()) == Some(disk);
            if self.ejected.contains(&disk) || (0..MAX_REMOVABLE).any(known) {
                continue;
            }
            let (server, number) = disk;
            let free = |place: &usize| files.removable(*place).is_none();
            if let Some(place) = (0..MAX_REMOVABLE).find(free)
                && self.buffer.borrow().allow(server).is_ok()
                && let Ok(disk) = RemoteDisk::open(server, number, self.buffer)
                && let Some(memory) = self.memory[place].take()
            {
                files.attach(place, Cached::new(disk, memory));
            }
        }
    }

    fn detach(&mut self, files: &mut Files<'a>, place: usize) {
        if let Some(disk) = files.detach(place) {
            self.memory[place] = Some(disk.into_memory());
        }
    }

    /// Lets go of the disk with this folder until it is plugged in again.
    pub fn eject(&mut self, files: &mut Files<'a>, path: &str) -> Result<()> {
        let place = files.place_of(path).map_err(Error::errno)?;
        if let Some(disk) = files.removable(place) {
            self.ejected.rotate_right(1);
            self.ejected[0] = disk.disk().place();
        }
        self.detach(files, place);
        Ok(())
    }
}

/// Number of a disk in the driver's list.
fn number(server: usize, index: usize) -> Option<usize> {
    let request = SdIoPacket {
        lba: 0,
        shm_id: 0,
        count: 0,
        status: -1 - index as i32,
    };
    let reply = port_call(server, &pack_msg(MSG_SD_INFO, &request)).ok()?;
    let reply = unpack_msg::<SdIoPacket>(&reply)?;
    (reply.status == 0).then_some(reply.count as usize)
}
