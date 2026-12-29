#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! Disk server (`svc.blk`) for IDE and AHCI controllers (disks and CD/DVD drives) and for a disk
//! image in memory. Runs in Ring 3 and can reach only the registers of its own controllers.

mod ahci;
mod cd;
mod dma;
mod ide;
mod irq;
mod nvme;
mod ram;

use libdelta::delta_abi::{
    DISK_AHCI, DISK_NVME, DISK_RAM, IpcMessage, MSG_SD_ACK, MSG_SD_EJECT, MSG_SD_FLUSH,
    MSG_SD_INFO, MSG_SD_READ, MSG_SD_WRITE, SD_INFO_DISC, SVC_BLK, SdIoPacket, errno, pack_msg,
    unpack_msg,
};
use libdelta::{
    Result, Shm, disk_controller, may_use_sectors, port_create, port_recv, port_reply, println,
    service_register,
};

use cd::Contents;

const SECTOR: usize = 512;
/// Longest transfer of one command.
const MAX_SECTORS: usize = 128;
const MAX_DISKS: usize = 8;
/// Name that a disk reports, filled up with spaces.
type Name = [u8; 40];

#[allow(
    clippy::large_enum_variant,
    reason = "there are only a few and no heap"
)]
enum Disk {
    Ide(ide::Disk),
    Ahci(ahci::Disk),
    Nvme(nvme::Disk),
    Ram(ram::Disk),
}

impl Disk {
    fn sectors(&self) -> u64 {
        match self {
            Self::Ide(disk) => disk.sectors,
            Self::Ahci(disk) => disk.sectors,
            Self::Nvme(disk) => disk.sectors,
            Self::Ram(disk) => disk.sectors,
        }
    }

    /// The CD or DVD drive, if it is one.
    fn cd(&mut self) -> Option<&mut dyn cd::Packet> {
        match self {
            Self::Ide(disk) if disk.cd => Some(disk),
            Self::Ahci(disk) if disk.cd => Some(disk),
            _ => None,
        }
    }

    /// Looks again at the disc of a CD drive.
    fn refresh(&mut self, contents: &mut Contents) {
        let Some(drive) = self.cd() else {
            return;
        };
        contents.refresh(drive);
        self.set_sectors(contents.sectors());
    }

    fn set_sectors(&mut self, sectors: u64) {
        match self {
            Self::Ide(disk) => disk.sectors = sectors,
            Self::Ahci(disk) => disk.sectors = sectors,
            Self::Nvme(_) | Self::Ram(_) => {}
        }
    }

    fn name(&self) -> &Name {
        match self {
            Self::Ide(disk) => &disk.name,
            Self::Ahci(disk) => &disk.name,
            Self::Nvme(disk) => &disk.name,
            Self::Ram(_) => b"RAM disk                                ",
        }
    }

    /// `data` is at most [`MAX_SECTORS`] long.
    fn read(&mut self, contents: &mut Contents, lba: u64, data: &mut [u8]) -> Result<()> {
        if let Some(drive) = self.cd() {
            return contents.read(drive, lba, data);
        }
        match self {
            Self::Ide(disk) => disk.read(lba, data),
            Self::Ahci(disk) => disk.read(lba, data),
            Self::Nvme(disk) => disk.read(lba, data),
            Self::Ram(disk) => disk.read(lba, data),
        }
    }

    /// `data` is at most [`MAX_SECTORS`] long.
    fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        if self.cd().is_some() {
            return Err(errno::EPERM);
        }
        match self {
            Self::Ide(disk) => disk.write(lba, data),
            Self::Ahci(disk) => disk.write(lba, data),
            Self::Nvme(disk) => disk.write(lba, data),
            Self::Ram(disk) => disk.write(lba, data),
        }
    }

    fn flush(&mut self) -> Result<()> {
        if self.cd().is_some() {
            return Ok(());
        }
        match self {
            Self::Ide(disk) => disk.flush(),
            Self::Ahci(disk) => disk.flush(),
            Self::Nvme(disk) => disk.flush(),
            Self::Ram(_) => Ok(()),
        }
    }
}

struct Disks {
    disks: [Option<Disk>; MAX_DISKS],
    /// What is in those that are CD drives.
    discs: [Contents; MAX_DISKS],
}

impl Disks {
    fn add(&mut self, mut disk: Disk) {
        let name = match disk {
            Disk::Ide(_) => "IDE",
            Disk::Ahci(_) => "SATA",
            Disk::Nvme(_) => "NVMe",
            Disk::Ram(_) => "memory",
        };
        let mib = disk.sectors() / 2048;
        if let Some(number) = self.disks.iter().position(Option::is_none) {
            if disk.cd().is_some() {
                // A drive that just woke up may answer only now.
                disk.refresh(&mut self.discs[number]);
                let mib = disk.sectors() / 2048;
                let empty = if disk.sectors() == 0 {
                    disk.cd().map(cd::why_empty)
                } else {
                    None
                };
                let model = core::str::from_utf8(disk.name()).unwrap_or("").trim();
                match empty {
                    Some(why) => {
                        println!("[disk]   Disk {number}: CD/DVD ({name}, {model}), {why}")
                    }
                    None => println!(
                        "[disk]   Disk {number}: CD/DVD ({name}, {model}), disc of {mib} MiB"
                    ),
                }
            } else {
                println!("[disk]   Disk {number}: {name}, {mib} MiB");
            }
            self.disks[number] = Some(disk);
        }
    }

    fn handle(&mut self, tag: u64, request: &mut SdIoPacket) -> Result<()> {
        let number = request.status as usize;
        let disk = self.disks.get_mut(number);
        let disk = disk.and_then(Option::as_mut).ok_or(errno::ENODEV)?;
        let contents = &mut self.discs[number];
        match tag {
            MSG_SD_EJECT => {
                let opened = cd::eject(disk.cd().ok_or(errno::EINVAL)?);
                // The other disks of this driver must not wait while the tray moves: the drive
                // is asked again only by the next look of the file server.
                contents.forget();
                disk.set_sectors(0);
                opened?;
            }
            MSG_SD_INFO => {
                disk.refresh(contents);
                request.lba = disk.sectors();
                // Sector size and flags in the places that Deck uses.
                request.count = 512;
                // The name is for those who bring memory for it.
                if request.shm_id != 0
                    && let Ok(mut memory) = Shm::open(request.shm_id as usize)
                    && let Some(place) = memory.first_chunk_mut()
                {
                    *place = *disk.name();
                }
                request.shm_id = if disk.cd().is_some() { SD_INFO_DISC } else { 0 };
            }
            MSG_SD_FLUSH => disk.flush()?,
            MSG_SD_READ | MSG_SD_WRITE => {
                let end = request.lba.checked_add(request.count.into());
                if end.is_none_or(|end| end > disk.sectors()) {
                    return Err(errno::EINVAL);
                }
                let mut memory = Shm::open(request.shm_id as usize)?;
                let bytes = request.count as usize * SECTOR;
                let data = memory.get_mut(..bytes).ok_or(errno::EINVAL)?;
                for (i, part) in data.chunks_mut(MAX_SECTORS * SECTOR).enumerate() {
                    let lba = request.lba + (i * MAX_SECTORS) as u64;
                    if tag == MSG_SD_READ {
                        disk.read(contents, lba, part)?;
                    } else {
                        disk.write(lba, part)?;
                    }
                }
            }
            _ => return Err(errno::ENOSYS),
        }
        Ok(())
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    serve().map_or(1, |()| 0)
}

fn serve() -> Result<()> {
    let port = port_create(16)?;
    // Early requests wait until all disks are known.
    service_register(SVC_BLK, port)?;

    let mut disks = Disks {
        disks: [const { None }; MAX_DISKS],
        discs: [const { Contents::EMPTY }; MAX_DISKS],
    };
    let mut index = 0;
    while let Ok(controller) = disk_controller(index) {
        index += 1;
        if controller.kind == DISK_RAM {
            // SAFETY: the kernel mapped this memory for us alone.
            disks.add(Disk::Ram(unsafe { ram::Disk::new(&controller) }));
            continue;
        }
        if controller.kind == DISK_NVME {
            let result = nvme::probe(controller.virt_base, &mut |disk| {
                disks.add(Disk::Nvme(disk));
            });
            if let Err(code) = result {
                println!("[disk]   NVMe controller failed: error {code}");
            }
            continue;
        }
        let irq = irq::Irq::new(controller.irq_num)?;
        if controller.kind == DISK_AHCI {
            let result = ahci::probe(controller.virt_base, irq, &mut |disk| {
                disks.add(Disk::Ahci(disk));
            });
            if let Err(code) = result {
                println!("[disk]   SATA controller failed: error {code}");
            }
        } else {
            let dma = (controller.kind >> 16) as u16;
            ide::probe(controller.virt_base, dma, irq, &mut |disk| {
                disks.add(Disk::Ide(disk));
            });
        }
    }

    loop {
        let msg = port_recv(port)?;
        let reply = match unpack_msg::<SdIoPacket>(&msg) {
            Some(mut packet) => {
                let allowed = msg.tag == MSG_SD_INFO || may_use_sectors(msg.sender_pid);
                let result = match allowed {
                    true => disks.handle(msg.tag, &mut packet),
                    false => Err(errno::EPERM),
                };
                packet.status = result.err().unwrap_or(0) as i32;
                pack_msg(MSG_SD_ACK, &packet)
            }
            None => IpcMessage::new(MSG_SD_ACK),
        };
        let _ = port_reply(&msg, &reply);
    }
}

/// Name of the disk in the answer to an IDENTIFY command, where each pair of letters is swapped.
fn name(identify: &[u8]) -> Name {
    core::array::from_fn(|i| match identify[54 + (i ^ 1)] {
        letter @ b' '..=b'~' => letter,
        _ => b' ',
    })
}

/// Number of sectors from the answer to an IDENTIFY command, and whether the disk supports
/// 48-bit sector numbers.
fn capacity(identify: &[u8]) -> (u64, bool) {
    let word = |i: usize| u64::from(u16::from_le_bytes([identify[i * 2], identify[i * 2 + 1]]));
    let long = word(83) & 1 << 10 != 0;
    if long {
        let sectors = (0..4).map(|i| word(100 + i) << (16 * i)).sum();
        (sectors, true)
    } else {
        (word(60) | word(61) << 16, false)
    }
}
