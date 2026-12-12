//! SATA disks and CD/DVD drives on AHCI controllers, transferred by the controller (DMA).

use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{Ordering, compiler_fence};

use libdelta::delta_abi::{DmaPageInfo, errno};
use libdelta::{Result, dma_page, uptime_ms};

use crate::cd::Packet;
use crate::irq::Irq;
use crate::{MAX_SECTORS, Name, SECTOR, capacity, name};

// Controller registers.
const CAPABILITIES: usize = 0x00;
const CONTROL: usize = 0x04;
const INTERRUPTS: usize = 0x08;
const PORTS: usize = 0x0C;
const CAPABILITIES_2: usize = 0x24;
const HANDOFF: usize = 0x28;

const ENABLE_INTERRUPTS: u32 = 1 << 1;
const ENABLE_AHCI: u32 = 1 << 31;
const OWNED_BY_BIOS: u32 = 1 << 0;
const OWNED_BY_OS: u32 = 1 << 1;

// Port registers.
const COMMAND_LIST: usize = 0x00;
const RECEIVED: usize = 0x08;
const PORT_INTERRUPTS: usize = 0x10;
const PORT_INTERRUPT_MASK: usize = 0x14;
const COMMAND: usize = 0x18;
const TASK: usize = 0x20;
const SIGNATURE: usize = 0x24;
const LINK: usize = 0x28;
const LINK_CONTROL: usize = 0x2C;
const LINK_ERRORS: usize = 0x30;
const ISSUED: usize = 0x38;

/// The controller can clear BSY and DRQ of a port (CAP.SCLO).
const CAN_OVERRIDE: u32 = 1 << 24;

const START: u32 = 1 << 0;
const OVERRIDE: u32 = 1 << 3;
const SPIN_UP: u32 = 1 << 1;
const POWER_ON: u32 = 1 << 2;
const RECEIVE: u32 = 1 << 4;
const RECEIVING: u32 = 1 << 14;
const RUNNING: u32 = 1 << 15;
/// Command finished, data arrived, or error.
const PORT_EVENTS: u32 = 0x7800_002F;
const PORT_ERRORS: u32 = 0x7800_0000;
const BUSY: u32 = 1 << 7 | 1 << 3;
const ERROR: u32 = 1 << 0;
const SATA_DISK: u32 = 0x101;
const SATA_CD: u32 = 0xEB14_0101;

const IDENTIFY: u8 = 0xEC;
const IDENTIFY_CD: u8 = 0xA1;
const PACKET: u8 = 0xA0;
const READ: u8 = 0x25;
const WRITE: u8 = 0x35;
const FLUSH: u8 = 0xEA;

const LINK_MS: u64 = 50;
/// After a reset; disks that spin up may take this long.
const LINK_UP_MS: u64 = 1000;
/// A disk the BIOS used is ready by then; otherwise its state is stale and the link is reset.
const SETTLED_MS: u64 = 500;
const READY_MS: u64 = 10_000;
const COMMAND_MS: u64 = 30_000;
/// After this, an error in the status belongs to the running command.
const STALE_MS: u64 = 100;

const PAGE: usize = 4096;
const BUFFER_PAGES: usize = MAX_SECTORS * SECTOR / PAGE;
// Contents of the control page.
const RECEIVED_OFFSET: usize = 0x400;
const TABLE_OFFSET: usize = 0x800;
const TABLE_PACKET: usize = TABLE_OFFSET + 0x40;
const TABLE_ENTRIES: usize = TABLE_OFFSET + 0x80;

/// Registers of the controller or of one port.
#[derive(Clone, Copy)]
struct Registers(usize);

impl Registers {
    fn read(self, offset: usize) -> u32 {
        // SAFETY: the kernel mapped all registers of the controller.
        unsafe { read_volatile((self.0 + offset) as *const u32) }
    }

    fn write(self, offset: usize, value: u32) {
        // SAFETY: as above. The controller only gets addresses of DMA pages.
        unsafe { write_volatile((self.0 + offset) as *mut u32, value) };
    }
}

pub struct Disk {
    controller: Registers,
    port: Registers,
    number: u32,
    irq: Irq,
    /// Command list, received data and one command table.
    control: DmaPageInfo,
    buffer: [DmaPageInfo; BUFFER_PAGES],
    pub sectors: u64,
    pub name: Name,
    /// A CD or DVD drive; `sectors` belongs to the disc in it.
    pub cd: bool,
}

impl Disk {
    fn set_control(&mut self, offset: usize, value: u32) {
        assert!(offset + 4 <= PAGE);
        // SAFETY: inside the control page, which only this disk uses.
        unsafe { write_volatile((self.control.user_va + offset) as *mut u32, value) };
    }

    /// Stops command processing.
    fn stop(&self) -> Result<()> {
        let port = self.port;
        port.write(COMMAND, port.read(COMMAND) & !START);
        self.irq.wait(LINK_MS * 10, || {
            (port.read(COMMAND) & RUNNING == 0).then_some(())
        })
    }

    /// Runs one command. `bytes` of data go through the buffer.
    fn run(&mut self, command: u8, lba: u64, bytes: usize, write: bool) -> Result<()> {
        let count = (bytes / SECTOR) as u32;
        // Register contents for the disk: type, flags, command, then the sector number.
        self.set_control(TABLE_OFFSET, 0x27 | 1 << 15 | u32::from(command) << 16);
        let device = 1 << 30;
        self.set_control(TABLE_OFFSET + 4, lba as u32 & 0xFF_FFFF | device);
        self.set_control(TABLE_OFFSET + 8, (lba >> 24) as u32 & 0xFF_FFFF);
        self.set_control(TABLE_OFFSET + 12, count);
        self.issue(bytes, write, false)
    }

    /// Sends the command in the table; `packet` says whether a SCSI command follows it.
    fn issue(&mut self, bytes: usize, write: bool, packet: bool) -> Result<()> {
        let pages = bytes.div_ceil(PAGE);
        for page in 0..pages {
            let entry = TABLE_ENTRIES + page * 16;
            let length = (bytes - page * PAGE).min(PAGE);
            self.set_control(entry, self.buffer[page].phys_addr as u32);
            self.set_control(entry + 12, length as u32 - 1);
        }
        let words = 5;
        let header = words | u32::from(packet) << 5 | u32::from(write) << 6;
        self.set_control(0, header | (pages as u32) << 16);
        self.set_control(4, 0);
        self.set_control(8, (self.control.phys_addr + TABLE_OFFSET) as u32);

        let (port, controller, bit) = (self.port, self.controller, 1 << self.number);
        // Data for the disk must be in memory now, and data from it is valid afterwards.
        compiler_fence(Ordering::SeqCst);
        port.write(ISSUED, 1);
        let issued = uptime_ms();
        let result = self.irq.wait(COMMAND_MS, || {
            let events = port.read(PORT_INTERRUPTS);
            port.write(PORT_INTERRUPTS, events);
            controller.write(INTERRUPTS, bit);
            // CD drives in QEMU report some errors only in the status, without an interrupt. The
            // status of the previous command may still be there for a moment.
            let late = uptime_ms() >= issued + STALE_MS;
            let failed = late && port.read(TASK) & (BUSY | ERROR) == ERROR;
            if events & PORT_ERRORS != 0 || failed && port.read(ISSUED) & 1 != 0 {
                Some(Err(errno::EIO))
            } else {
                (port.read(ISSUED) & 1 == 0).then_some(Ok(()))
            }
        });
        compiler_fence(Ordering::SeqCst);
        let result = result.and_then(|result| result);
        if result.is_err() {
            // Also cancels the command, so that the controller stops using the buffer.
            self.stop()?;
            port.write(LINK_ERRORS, u32::MAX);
            port.write(COMMAND, port.read(COMMAND) | START);
        }
        result
    }

    pub fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
        self.run(READ, lba, data.len(), false)?;
        self.take(data);
        Ok(())
    }

    fn take(&self, data: &mut [u8]) {
        for (part, page) in data.chunks_mut(PAGE).zip(&self.buffer) {
            // SAFETY: the controller has finished writing to these pages.
            part.copy_from_slice(unsafe {
                core::slice::from_raw_parts(page.user_va as *const u8, part.len())
            });
        }
    }

    pub fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        for (part, page) in data.chunks(PAGE).zip(&self.buffer) {
            // SAFETY: the controller does not use the buffer between commands.
            unsafe { core::slice::from_raw_parts_mut(page.user_va as *mut u8, part.len()) }
                .copy_from_slice(part);
        }
        self.run(WRITE, lba, data.len(), true)
    }

    pub fn flush(&mut self) -> Result<()> {
        self.run(FLUSH, 0, 0, false)
    }
}

impl Packet for Disk {
    fn packet(&mut self, command: &[u8; 12], data: &mut [u8]) -> Result<()> {
        // PACKET. Data of reads comes by DMA (feature bit 0), other answers by PIO, as Linux does
        // it: QEMU never finishes failed commands that wanted DMA. The controller moves both.
        let dma = u32::from(matches!(
            command[0],
            crate::cd::READ | crate::cd::READ_SOUND
        ));
        self.set_control(
            TABLE_OFFSET,
            0x27 | 1 << 15 | u32::from(PACKET) << 16 | dma << 24,
        );
        self.set_control(TABLE_OFFSET + 4, (data.len().min(0xFFFE) as u32) << 8);
        self.set_control(TABLE_OFFSET + 8, 0);
        self.set_control(TABLE_OFFSET + 12, 0);
        for (i, word) in command.as_chunks::<4>().0.iter().enumerate() {
            self.set_control(TABLE_PACKET + i * 4, u32::from_le_bytes(*word));
        }
        self.issue(data.len(), false, true)?;
        self.take(data);
        Ok(())
    }
}

/// Finds the disks of the controller whose registers are at `registers`.
pub fn probe(registers: usize, irq: Irq, found: &mut dyn FnMut(Disk)) -> Result<()> {
    let controller = Registers(registers);
    if controller.read(CAPABILITIES_2) & 1 != 0 {
        controller.write(HANDOFF, controller.read(HANDOFF) | OWNED_BY_OS);
        let _ = irq.wait(READY_MS, || {
            (controller.read(HANDOFF) & OWNED_BY_BIOS == 0).then_some(())
        });
    }
    controller.write(CONTROL, ENABLE_AHCI);

    // One command runs at a time, so all disks share the buffer.
    let mut buffer = [DmaPageInfo {
        phys_addr: 0,
        user_va: 0,
    }; BUFFER_PAGES];
    for page in &mut buffer {
        *page = dma_page()?;
    }
    for number in (0..32).filter(|n| controller.read(PORTS) & 1 << n != 0) {
        let mut disk = Disk {
            controller,
            port: Registers(registers + 0x100 + number as usize * 0x80),
            number,
            irq,
            control: dma_page()?,
            buffer,
            sectors: 0,
            name: [b' '; _],
            cd: false,
        };
        // Ports without a working SATA disk are skipped. The log helps with real computers.
        match start(&mut disk) {
            Ok(()) => found(disk),
            Err(code) => libdelta::println!(
                "[disk]   AHCI port {number}: no disk (error {code}, link {:#x}, signature {:#x}, \
                 state {:#x}, events {:#x}, link errors {:#x})",
                disk.port.read(LINK),
                disk.port.read(SIGNATURE),
                disk.port.read(TASK),
                disk.port.read(PORT_INTERRUPTS),
                disk.port.read(LINK_ERRORS)
            ),
        }
    }
    Ok(())
}

/// Resets the link (COMRESET, at least 1 ms) and waits until the disk is connected again.
fn reset_link(disk: &Disk) -> Result<()> {
    const RESET: u32 = 1;
    let port = disk.port;
    let control = port.read(LINK_CONTROL) & !0xF;
    port.write(LINK_CONTROL, control | RESET);
    let _ = disk.irq.wait(2, || None::<()>);
    port.write(LINK_CONTROL, control);
    disk.irq
        .wait(LINK_UP_MS, || (port.read(LINK) & 0xF == 3).then_some(()))?;
    port.write(LINK_ERRORS, u32::MAX);
    port.write(PORT_INTERRUPTS, u32::MAX);
    Ok(())
}

fn start(disk: &mut Disk) -> Result<()> {
    let port = disk.port;
    disk.stop()?;
    port.write(COMMAND, port.read(COMMAND) & !RECEIVE);
    disk.irq.wait(LINK_MS * 10, || {
        (port.read(COMMAND) & RECEIVING == 0).then_some(())
    })?;
    port.write(PORT_INTERRUPT_MASK, 0);
    port.write(COMMAND_LIST, disk.control.phys_addr as u32);
    port.write(COMMAND_LIST + 4, 0);
    port.write(RECEIVED, (disk.control.phys_addr + RECEIVED_OFFSET) as u32);
    port.write(RECEIVED + 4, 0);
    port.write(LINK_ERRORS, u32::MAX);
    port.write(PORT_INTERRUPTS, u32::MAX);
    port.write(COMMAND, port.read(COMMAND) | RECEIVE | SPIN_UP | POWER_ON);

    const CONNECTED: u32 = 3;
    let connected = || (port.read(LINK) & 0xF == CONNECTED).then_some(());
    let ready = || (port.read(TASK) & BUSY == 0).then_some(());
    if disk.irq.wait(LINK_MS, connected).is_err() {
        reset_link(disk)?;
    } else if disk.irq.wait(SETTLED_MS, ready).is_err() {
        // Some BIOSes (ICH7-M in AHCI mode) leave BSY or DRQ set after their last command. The
        // disk then answers nothing until the link is reset and it sends its state again.
        reset_link(disk)?;
    }
    if disk.irq.wait(READY_MS, ready).is_err() {
        if disk.controller.read(CAPABILITIES) & CAN_OVERRIDE == 0 {
            return Err(errno::EIO);
        }
        port.write(COMMAND, port.read(COMMAND) | OVERRIDE);
        disk.irq.wait(LINK_MS * 10, || {
            (port.read(COMMAND) & OVERRIDE == 0).then_some(())
        })?;
    }
    disk.cd = match port.read(SIGNATURE) {
        SATA_DISK => false,
        SATA_CD => true,
        _ => return Err(errno::ENODEV),
    };
    let identify = if disk.cd { IDENTIFY_CD } else { IDENTIFY };
    port.write(PORT_INTERRUPT_MASK, PORT_EVENTS);
    port.write(COMMAND, port.read(COMMAND) | START);
    disk.controller
        .write(CONTROL, ENABLE_AHCI | ENABLE_INTERRUPTS);

    let mut data = [0; SECTOR];
    if disk.run(identify, 0, SECTOR, false).is_err() {
        // Once more after a reset of the link, as for a disk that the BIOS left busy.
        disk.stop()?;
        reset_link(disk)?;
        disk.irq
            .wait(READY_MS, || (port.read(TASK) & BUSY == 0).then_some(()))?;
        port.write(COMMAND, port.read(COMMAND) | START);
        disk.run(identify, 0, SECTOR, false)?;
    }
    disk.take(&mut data);
    if disk.cd {
        disk.name = name(&data);
        disk.sectors = crate::cd::sectors(disk);
        return Ok(());
    }
    match capacity(&data) {
        (sectors, true) => {
            disk.sectors = sectors;
            disk.name = name(&data);
            Ok(())
        }
        _ => Err(errno::ENODEV),
    }
}
