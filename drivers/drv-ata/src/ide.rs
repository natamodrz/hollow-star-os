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
/// The same with several sectors for each wait, after [`SET_MULTIPLE`].
const READ_MULTIPLE: [u8; 2] = [0xC4, 0x29];
const WRITE_MULTIPLE: [u8; 2] = [0xC5, 0x39];
const SET_MULTIPLE: u8 = 0xC6;
/// Most sectors for each wait.
const MAX_BLOCK: u8 = 16;
const FLUSH: [u8; 2] = [0xE7, 0xEA];

const PROBE_MS: u64 = 2_000;
/// A sleeping disk needs several seconds to spin up.
const COMMAND_MS: u64 = 30_000;

/// The register from which `outsw` reads.
#[cfg(target_arch = "x86")]
macro_rules! source {
    () => {
        "esi"
    };
}
#[cfg(target_arch = "x86_64")]
macro_rules! source {
    () => {
        "rsi"
    };
}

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
        let bytes = bytes.next_multiple_of(2);
        let fits = bytes.min(data.len()) & !1;
        self.receive(&mut data[..fits]);
        for at in (fits..bytes).step_by(2) {
            let mut word = [0; 2];
            self.receive(&mut word);
            // The half of a word may still fit.
            if let Some(place) = data.get_mut(at) {
                *place = word[0];
            }
        }
    }

    /// Fills `data`, whose length is even. One instruction moves all of it: a virtual machine
    /// stops for each instruction with a port, so one for each word took seconds for a megabyte.
    fn receive(&self, data: &mut [u8]) {
        // SAFETY: as in `read`; the instruction writes `data.len() / 2` words, all inside `data`.
        unsafe {
            asm!(
                "rep insw",
                in("dx") self.command + DATA,
                inout("ecx") data.len() / 2 => _,
                inout("edi") data.as_mut_ptr() => _,
                options(nostack, preserves_flags)
            )
        };
    }

    /// Sends `data`, whose length is even, like [`Self::receive`].
    fn send(&self, data: &[u8]) {
        // SAFETY: as in `read`; the instruction reads `data.len() / 2` words, all inside `data`.
        // The compiler keeps `esi` for itself on `x86`, so it gets its value back.
        unsafe {
            asm!(
                concat!("xchg {data}, ", source!()),
                "rep outsw",
                concat!("mov ", source!(), ", {data}"),
                data = inout(reg) data.as_ptr() => _,
                in("dx") self.command + DATA,
                inout("ecx") data.len() / 2 => _,
                options(nostack, preserves_flags, readonly)
            )
        };
    }
}

pub struct Disk {
    channel: Channel,
    second: bool,
    long: bool,
    /// Sectors for each wait with [`READ_MULTIPLE`], or 1 without it.
    block: u8,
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
        // A disk that forgot its block, or with a damaged sector, gets a second try sector by
        // sector.
        if self.block > 1
            && self
                .read_blocks(READ_MULTIPLE, self.block, lba, data)
                .is_ok()
        {
            return Ok(());
        }
        self.read_blocks(READ, 1, lba, data)
    }

    fn read_blocks(&self, commands: [u8; 2], block: u8, lba: u64, data: &mut [u8]) -> Result<()> {
        self.start(commands, lba, data.len() / SECTOR)?;
        for part in data.chunks_mut(usize::from(block) * SECTOR) {
            self.channel.wait(COMMAND_MS, DATA_READY)?;
            self.channel.receive(part);
        }
        Ok(())
    }

    pub fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        if self.block > 1
            && self
                .write_blocks(WRITE_MULTIPLE, self.block, lba, data)
                .is_ok()
        {
            return Ok(());
        }
        self.write_blocks(WRITE, 1, lba, data)
    }

    fn write_blocks(&self, commands: [u8; 2], block: u8, lba: u64, data: &[u8]) -> Result<()> {
        self.start(commands, lba, data.len() / SECTOR)?;
        for part in data.chunks(usize::from(block) * SECTOR) {
            self.channel.wait(COMMAND_MS, DATA_READY)?;
            self.channel.send(part);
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
        if let Some((sectors, long, most, name)) = identify(&channel, second) {
            found(Disk {
                channel,
                second,
                long,
                block: set_block(&channel, second, most),
                sectors,
                name,
                cd: false,
            });
        } else if let Some(name) = identify_cd(&channel, second) {
            let mut disk = Disk {
                channel,
                second,
                long: false,
                block: 1,
                sectors: 0,
                name,
                cd: true,
            };
            disk.sectors = crate::cd::sectors(&mut disk);
            found(disk);
        }
    }
}

/// Sets how many sectors the disk hands over for each wait: at most `most`, which it reported.
/// Returns 1 if it cannot do more.
fn set_block(channel: &Channel, second: bool, most: u8) -> u8 {
    if most < 2 {
        return 1;
    }
    // Powers of two are always allowed.
    let block = 1 << most.min(MAX_BLOCK).ilog2();
    channel.select(0xA0 | u8::from(second) << 4);
    channel.write(COUNT, block);
    channel.write(COMMAND, SET_MULTIPLE);
    match channel.wait(PROBE_MS, 0) {
        Ok(()) => block,
        Err(_) => 1,
    }
}

/// Sectors, whether their numbers have 48 bits, most sectors for each wait, and name.
fn identify(channel: &Channel, second: bool) -> Option<(u64, bool, u8, Name)> {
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
    // The low byte of word 47.
    (sectors > 0).then(|| (sectors, long, data[94], name(&data)))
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
