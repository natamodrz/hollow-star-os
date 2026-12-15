//! IDE disks and CD/DVD drives, transferred by the CPU (PIO).

use core::arch::asm;

use libdelta::Result;
use libdelta::delta_abi::errno;

use crate::cd::Packet;
use crate::irq::Irq;
use crate::{Name, SECTOR, capacity, name};

const DATA: u16 = 0;
const COUNT: u16 = 2;
const LBA_LOW: u16 = 3;
const LBA_MID: u16 = 4;
const LBA_HIGH: u16 = 5;
const DRIVE: u16 = 6;
const STATUS: u16 = 7;
const COMMAND: u16 = 7;

const ERROR: u8 = 1 << 0;
const DATA_READY: u8 = 1 << 3;
const FAULT: u8 = 1 << 5;
const BUSY: u8 = 1 << 7;

const FEATURES: u16 = 1;

const IDENTIFY: u8 = 0xEC;
const IDENTIFY_CD: u8 = 0xA1;
const PACKET: u8 = 0xA0;
/// What a CD drive leaves in `LBA_MID` and `LBA_HIGH` after a reset or a rejected IDENTIFY.
const CD_SIGNATURE: (u8, u8) = (0x14, 0xEB);
/// Most bytes of one part of a packet's answer: whole blocks of a CD.
const PART_BYTES: u16 = 0xF800;
/// Commands for 28-bit and 48-bit sector numbers.
const READ: [u8; 2] = [0x20, 0x24];
const WRITE: [u8; 2] = [0x30, 0x34];
const FLUSH: [u8; 2] = [0xE7, 0xEA];

const PROBE_MS: u64 = 2_000;
/// A sleeping disk needs several seconds to spin up.
const COMMAND_MS: u64 = 30_000;

#[derive(Clone, Copy)]
struct Channel {
    command: u16,
    control: u16,
    irq: Irq,
}

impl Channel {
    fn read(&self, register: u16) -> u8 {
        let value;
        // SAFETY: the kernel granted these ports; reading them cannot affect memory.
        unsafe {
            asm!("in al, dx", in("dx") self.command + register, out("al") value, options(nostack))
        };
        value
    }

    fn write_port(&self, port: u16, value: u8) {
        // SAFETY: as in `read`.
        unsafe { asm!("out dx, al", in("dx") port, in("al") value, options(nostack)) };
    }

    fn write(&self, register: u16, value: u8) {
        self.write_port(self.command + register, value);
    }

    /// The status is valid 400 ns after a change, which four reads take.
    fn settle(&self) {
        for _ in 0..4 {
            self.read(STATUS);
        }
    }

    /// Waits until the disk is not busy and has set one of the `wanted` bits, if any. Returns its
    /// status. Reading that clears the interrupt.
    fn wait_for(&self, limit_ms: u64, wanted: u8) -> Result<u8> {
        self.settle();
        self.irq.wait(limit_ms, || {
            let status = self.read(STATUS);
            let finished = wanted == 0 || status & wanted != 0;
            (status & BUSY == 0 && finished).then_some(status)
        })
    }

    /// Waits for data or, with `wanted = 0`, for the end of a command.
    fn wait(&self, limit_ms: u64, wanted: u8) -> Result<()> {
        let errors = ERROR | FAULT;
        let stop = if wanted == 0 { 0 } else { wanted | errors };
        match self.wait_for(limit_ms, stop)? & errors {
            0 => Ok(()),
            _ => Err(errno::EIO),
        }
    }

    fn select(&self, value: u8) {
        self.write(DRIVE, value);
        self.settle();
    }

    /// Receives `bytes` bytes; those that do not fit into `data` are dropped.
    fn receive_part(&self, bytes: usize, data: &mut [u8]) {
        for i in 0..bytes.div_ceil(2) {
            let value: u16;
            // SAFETY: as in `read`.
            unsafe {
                asm!("in ax, dx", in("dx") self.command + DATA, out("ax") value, options(nostack))
            };
            for (j, byte) in value.to_le_bytes().into_iter().enumerate() {
                if let Some(place) = data.get_mut(i * 2 + j) {
                    *place = byte;
                }
            }
        }
    }

    fn receive(&self, sector: &mut [u8]) {
        for word in sector.as_chunks_mut::<2>().0 {
            let value: u16;
            // SAFETY: as in `read`.
            unsafe {
                asm!("in ax, dx", in("dx") self.command + DATA, out("ax") value, options(nostack))
            };
            *word = value.to_le_bytes();
        }
    }

    fn send(&self, sector: &[u8]) {
        for word in sector.as_chunks::<2>().0 {
            let value = u16::from_le_bytes(*word);
            // SAFETY: as in `read`.
            unsafe {
                asm!("out dx, ax", in("dx") self.command + DATA, in("ax") value, options(nostack))
            };
        }
    }
}

pub struct Disk {
    channel: Channel,
    second: bool,
    long: bool,
    pub sectors: u64,
    pub name: Name,
    /// A CD or DVD drive; `sectors` belongs to the disc in it.
    pub cd: bool,
}

impl Disk {
    /// Starts a command and waits until the disk accepts it.
    fn start(&self, commands: [u8; 2], lba: u64, count: usize) -> Result<()> {
        let channel = &self.channel;
        let drive = 0xE0 | u8::from(self.second) << 4;
        channel.select(drive);
        // The status may still report an error of the previous command.
        channel.wait_for(COMMAND_MS, 0)?;
        if self.long {
            // Upper halves first. Transfers are short, so that of the count is 0.
            channel.write(COUNT, 0);
            channel.write(LBA_LOW, (lba >> 24) as u8);
            channel.write(LBA_MID, (lba >> 32) as u8);
            channel.write(LBA_HIGH, (lba >> 40) as u8);
        } else {
            channel.write(DRIVE, drive | (lba >> 24) as u8 & 0xF);
        }
        channel.write(COUNT, count as u8);
        channel.write(LBA_LOW, lba as u8);
        channel.write(LBA_MID, (lba >> 8) as u8);
        channel.write(LBA_HIGH, (lba >> 16) as u8);
        channel.write(COMMAND, commands[usize::from(self.long)]);
        Ok(())
    }

    pub fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
        self.start(READ, lba, data.len() / SECTOR)?;
        for sector in data.as_chunks_mut::<SECTOR>().0 {
            self.channel.wait(COMMAND_MS, DATA_READY)?;
            self.channel.receive(sector);
        }
        Ok(())
    }

    pub fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        self.start(WRITE, lba, data.len() / SECTOR)?;
        for sector in data.as_chunks::<SECTOR>().0 {
            self.channel.wait(COMMAND_MS, DATA_READY)?;
            self.channel.send(sector);
        }
        self.channel.wait(COMMAND_MS, 0)
    }

    pub fn flush(&mut self) -> Result<()> {
        self.start(FLUSH, 0, 0)?;
        self.channel.wait(COMMAND_MS, 0)
    }
}

impl Packet for Disk {
    fn packet(&mut self, command: &[u8; 12], data: &mut [u8]) -> Result<()> {
        let channel = &self.channel;
        channel.select(0xA0 | u8::from(self.second) << 4);
        channel.wait_for(COMMAND_MS, 0)?;
        channel.write(FEATURES, 0);
        let [low, high] = PART_BYTES.to_le_bytes();
        channel.write(LBA_MID, low);
        channel.write(LBA_HIGH, high);
        channel.write(COMMAND, PACKET);
        channel.wait(COMMAND_MS, DATA_READY)?;
        channel.send(command);
        let mut done = 0;
        for _ in 0..512 {
            let status = channel.wait_for(COMMAND_MS, 0)?;
            if status & (ERROR | FAULT) != 0 {
                return Err(errno::EIO);
            }
            if status & DATA_READY == 0 {
                return Ok(());
            }
            let bytes =
                usize::from(channel.read(LBA_MID)) | usize::from(channel.read(LBA_HIGH)) << 8;
            if bytes == 0 {
                return Err(errno::EIO);
            }
            channel.receive_part(bytes, data.get_mut(done..).unwrap_or(&mut []));
            done += bytes;
        }
        Err(errno::EIO)
    }
}

/// Finds the disks of a channel. `ports` as in `SdMmioInfo::virt_base`.
pub fn probe(ports: usize, irq: Irq, found: &mut dyn FnMut(Disk)) {
    let channel = Channel {
        command: ports as u16,
        control: (ports >> 16) as u16,
        irq,
    };
    channel.write_port(channel.control, 0); // interrupts on
    for second in [false, true] {
        if let Some((sectors, long, name)) = identify(&channel, second) {
            found(Disk {
                channel,
                second,
                long,
                sectors,
                name,
                cd: false,
            });
        } else if let Some(name) = identify_cd(&channel, second) {
            let mut disk = Disk {
                channel,
                second,
                long: false,
                sectors: 0,
                name,
                cd: true,
            };
            disk.sectors = crate::cd::sectors(&mut disk);
            found(disk);
        }
    }
}

fn identify(channel: &Channel, second: bool) -> Option<(u64, bool, Name)> {
    const NO_CHANNEL: u8 = 0xFF;
    channel.select(0xA0 | u8::from(second) << 4);
    if matches!(channel.read(STATUS), 0 | NO_CHANNEL) {
        return None;
    }
    channel.wait_for(PROBE_MS, 0).ok()?;
    channel.write(COUNT, 0);
    channel.write(LBA_LOW, 0);
    channel.write(LBA_MID, 0);
    channel.write(LBA_HIGH, 0);
    channel.write(COMMAND, IDENTIFY);
    channel.settle();
    // CD drives reject the command, missing drives show no status.
    if channel.read(STATUS) == 0 {
        return None;
    }
    channel.wait(PROBE_MS, DATA_READY).ok()?;
    let mut data = [0; SECTOR];
    channel.receive(&mut data);
    let (sectors, long) = capacity(&data);
    (sectors > 0).then(|| (sectors, long, name(&data)))
}

/// Name of a CD drive. IDENTIFY, rejected by such drives, ran just before.
fn identify_cd(channel: &Channel, second: bool) -> Option<Name> {
    channel.select(0xA0 | u8::from(second) << 4);
    if (channel.read(LBA_MID), channel.read(LBA_HIGH)) != CD_SIGNATURE {
        return None;
    }
    channel.write(COMMAND, IDENTIFY_CD);
    channel.wait(PROBE_MS, DATA_READY).ok()?;
    let mut data = [0; SECTOR];
    channel.receive(&mut data);
    Some(name(&data))
}
