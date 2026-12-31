//! Controllers for high speed. Most leave slower devices to other controllers beside them. Newer
//! ones serve all devices themselves, with a hub that translates for slower ones.

use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{Ordering, compiler_fence};

use libdelta::delta_abi::{DmaPageInfo, errno};
use libdelta::{Result, dma_page, sleep};

use crate::host::{
    ADDRESSES, DISK_MS, Endpoint, FRAME_ROOM, Host, MAX_PACKET, Place, Port, SLOTS, Speed, Token,
    wait,
};

/// Register that describes the controller.
const STRUCTURE: usize = 0x04;

// Registers that control it.
const COMMAND: usize = 0x00;
const STATUS: usize = 0x04;
const INTERRUPTS: usize = 0x08;
const FRAME: usize = 0x0C;
const UPPER_ADDRESS: usize = 0x10;
const FRAME_LIST: usize = 0x14;
const QUEUE_LIST: usize = 0x18;
const CONFIGURED: usize = 0x40;
const PORT: usize = 0x44;

const RUN: u32 = 1 << 0;
const RESET: u32 = 1 << 1;
const USE_LISTS: u32 = 1 << 4 | 1 << 5;
const HALTED: u32 = 1 << 12;
const LISTS_IN_USE: u32 = 1 << 14 | 1 << 15;

const CONNECTED: u32 = 1 << 0;
const CONNECTION_CHANGED: u32 = 1 << 1;
const ENABLED: u32 = 1 << 2;
const PORT_RESET: u32 = 1 << 8;
const PORT_POWER: u32 = 1 << 12;
/// The port belongs to a slower controller.
const SLOWER: u32 = 1 << 13;
/// Bits that are cleared when they are written back.
const PORT_CHANGES: u32 = 1 << 1 | 1 << 3 | 1 << 5;

// `page` has a queue and a transfer for each slot; `buffers` holds buffers for slots `< SLOTS`.
const QUEUE_BYTES: usize = 128;
const TRANSFERS: usize = ALL_SLOTS * QUEUE_BYTES;
const TRANSFER_BYTES: usize = 64;
const _: () = assert!(TRANSFERS + ALL_SLOTS * TRANSFER_BYTES <= PAGE);
const _: () = assert!(SLOTS * MAX_PACKET <= PAGE);
/// Slots for data from and to disks, and asynchronous Bulk IN/OUT network transfers.
const FROM_DISK: usize = SLOTS;
const TO_DISK: usize = SLOTS + 1;
const NET_RX: usize = SLOTS + 2;
const NET_TX: usize = SLOTS + 3;
const ALL_SLOTS: usize = SLOTS + 4;
const PAGE: usize = 4096;

// Parts of a queue.
const TARGET: usize = 4;
const TIMES: usize = 8;
const NEXT_TRANSFER: usize = 16;
const NO_OTHER: usize = 20;
const QUEUE_STATE: usize = 24;

const END: u32 = 1;
const QUEUE: u32 = 2;
const ACTIVE: u32 = 1 << 7;
const STOPPED: u32 = 1 << 6;
/// Each waiting transfer is tried once in this many frames.
const INTERVAL: usize = 8;

pub struct Ehci {
    registers: usize,
    page: DmaPageInfo,
    /// Interrupt & control buffers for slots `0..SLOTS`.
    buffers: DmaPageInfo,
    /// For disks and Bulk OUT transfers.
    data: DmaPageInfo,
    /// For asynchronous Bulk IN network receives.
    net_rx: DmaPageInfo,
    /// For asynchronous Bulk OUT network transmits.
    net_tx: DmaPageInfo,
    ports: u8,
    /// There are controllers for slower devices.
    has_slower: bool,
    speeds: [Speed; ADDRESSES],
    /// Hub and port that translate for slower devices, as queues need them.
    translators: [u32; ADDRESSES],
    /// How much each slot transfers.
    bytes: [usize; ALL_SLOTS],
}

impl Ehci {
    pub fn open(start: usize) -> Result<Self> {
        // SAFETY: the kernel mapped all registers of the controller.
        let (length, structure) = unsafe {
            let structure = read_volatile((start + STRUCTURE) as *const u32);
            (read_volatile(start as *const u32) & 0xFF, structure)
        };
        let host = Self {
            registers: start + length as usize,
            page: dma_page()?,
            buffers: dma_page()?,
            data: dma_page()?,
            net_rx: dma_page()?,
            net_tx: dma_page()?,
            ports: (structure & 0xF) as u8,
            has_slower: structure >> 12 & 0xF != 0,
            speeds: [Speed::High; ADDRESSES],
            translators: [0; ADDRESSES],
            bytes: [0; ALL_SLOTS],
        };
        host.write(COMMAND, host.read(COMMAND) & !RUN);
        wait(50, || host.read(STATUS) & HALTED != 0);
        host.write(COMMAND, RESET);
        if !wait(250, || host.read(COMMAND) & RESET == 0) {
            return Err(errno::EIO);
        }

        let frames = dma_page()?;
        for slot in 0..ALL_SLOTS {
            // Commands and disks have a list of their own, which is a circle.
            // Periodic interrupt slots beyond `INTERVAL` chain into `slot - INTERVAL`.
            let next = match slot {
                0 => host.phys(queue(FROM_DISK)) | QUEUE,
                FROM_DISK => host.phys(queue(TO_DISK)) | QUEUE,
                TO_DISK => host.phys(queue(NET_RX)) | QUEUE,
                NET_RX => host.phys(queue(NET_TX)) | QUEUE,
                NET_TX => host.phys(queue(0)) | QUEUE,
                slot if slot > INTERVAL && slot < SLOTS => {
                    host.phys(queue(slot - INTERVAL)) | QUEUE
                }
                _ => END,
            };
            host.set(queue(slot), next);
            host.set(queue(slot) + NEXT_TRANSFER, host.phys(transfer(slot)));
            host.set(queue(slot) + NO_OTHER, END);
            // The controller comes back to the same transfer, and waits until it is active again.
            host.set(transfer(slot), host.phys(transfer(slot)));
            host.set(transfer(slot) + 4, END);
            // Nothing happens before the first transfer.
            host.set(queue(slot) + QUEUE_STATE, STOPPED);
        }
        for i in 0..1024 {
            let base = i % INTERVAL + 1;
            let slot = if base + INTERVAL < SLOTS {
                base + INTERVAL
            } else {
                base
            };
            let place = (frames.user_va as *mut u32).wrapping_add(i);
            // SAFETY: inside the page of the frame list.
            unsafe { write_volatile(place, host.phys(queue(slot)) | QUEUE) };
        }
        host.write(INTERRUPTS, 0);
        host.write(UPPER_ADDRESS, 0);
        host.write(FRAME_LIST, frames.phys_addr as u32);
        host.write(QUEUE_LIST, host.phys(queue(0)));
        host.write(COMMAND, host.read(COMMAND) | RUN | USE_LISTS);
        wait(50, || host.read(STATUS) & HALTED == 0);
        host.write(CONFIGURED, 1);
        for port in 0..host.ports {
            host.set_port(port, PORT_POWER, 0);
        }
        Ok(host)
    }

    fn read(&self, offset: usize) -> u32 {
        // SAFETY: the kernel mapped all registers of the controller.
        unsafe { read_volatile((self.registers + offset) as *const u32) }
    }

    fn write(&self, offset: usize, value: u32) {
        // SAFETY: as above. The controller only gets addresses of its pages.
        unsafe { write_volatile((self.registers + offset) as *mut u32, value) };
    }

    fn set_port(&self, port: u8, set: u32, clear: u32) {
        let register = port_register(port);
        let keep = self.read(register) & !PORT_CHANGES & !clear;
        self.write(register, keep | set);
    }

    fn phys(&self, offset: usize) -> u32 {
        (self.page.phys_addr + offset) as u32
    }

    fn set(&self, offset: usize, value: u32) {
        // SAFETY: all offsets are inside the page.
        unsafe { write_volatile((self.page.user_va + offset) as *mut u32, value) };
    }

    fn get(&self, offset: usize) -> u32 {
        // SAFETY: as above.
        unsafe { read_volatile((self.page.user_va + offset) as *const u32) }
    }

    /// Calls `change` while the controller does not use the queues, and remembers nothing of them.
    fn change(&self, change: impl Fn()) {
        self.write(COMMAND, self.read(COMMAND) & !USE_LISTS);
        wait(20, || self.read(STATUS) & LISTS_IN_USE == 0);
        change();
        self.write(COMMAND, self.read(COMMAND) | USE_LISTS);
        wait(20, || self.read(STATUS) & LISTS_IN_USE == LISTS_IN_USE);
    }

    /// Tells the queue of a slot whom it talks to.
    fn set_target(&self, slot: usize, to: &Endpoint) {
        const TOGGLE_IN_TRANSFER: u32 = 1 << 14;
        const FIRST_IN_LIST: u32 = 1 << 15;
        const SLOW_COMMANDS: u32 = 1 << 27;
        const ONE_PER_TURN: u32 = 1 << 30;
        let (speed, packet) = match to.speed {
            Speed::Full => (0, to.packet),
            Speed::Low => (1, to.packet),
            // Commands always use this size.
            _ if to.number == 0 => (2, MAX_PACKET as u16),
            _ => (2, to.packet),
        };
        let mut target = u32::from(to.address) | u32::from(to.number) << 8 | speed << 12;
        target |= TOGGLE_IN_TRANSFER | u32::from(packet) << 16;
        let mut times = ONE_PER_TURN | self.translators[usize::from(to.address)];
        if slot == 0 {
            target |= FIRST_IN_LIST;
            if to.speed != Speed::High {
                target |= SLOW_COMMANDS;
            }
        } else if slot < SLOTS {
            // Parts of a frame for the question, and for the answer of a translator.
            times |= 0x01;
            if to.speed != Speed::High {
                times |= 0x1C << 8;
            }
        }
        let place = queue(slot);
        if (self.get(place + TARGET), self.get(place + TIMES)) != (target, times) {
            self.change(|| {
                self.set(place + TARGET, target);
                self.set(place + TIMES, times);
            });
        }
    }
}

fn queue(slot: usize) -> usize {
    slot * QUEUE_BYTES
}

fn transfer(slot: usize) -> usize {
    TRANSFERS + slot * TRANSFER_BYTES
}

fn port_register(port: u8) -> usize {
    PORT + usize::from(port) * 4
}

impl Host for Ehci {
    const NETWORK: bool = true;

    fn ports(&self) -> u8 {
        self.ports
    }

    fn port(&self, port: u8) -> Port {
        let state = self.read(port_register(port));
        if state & CONNECTION_CHANGED != 0 {
            self.set_port(port, CONNECTION_CHANGED, 0);
        }
        Port {
            connected: state & (CONNECTED | SLOWER) == CONNECTED,
            changed: state & CONNECTION_CHANGED != 0,
            // Only fast devices can be enabled.
            speed: if state & ENABLED != 0 {
                Speed::High
            } else {
                Speed::Full
            },
        }
    }

    fn reset(&self, port: u8) {
        self.set_port(port, PORT_RESET, ENABLED);
        sleep(60);
        self.set_port(port, 0, PORT_RESET);
        wait(10, || self.read(port_register(port)) & PORT_RESET == 0);
        // The port stays off if the device is too slow.
        if self.has_slower && self.read(port_register(port)) & ENABLED == 0 {
            self.set_port(port, SLOWER, 0);
        }
        sleep(20);
    }

    fn prepare(&mut self, address: u8, (hub, port): Place, speed: Speed) -> Result<()> {
        let parent = usize::from(hub);
        let translator = match (speed, self.speeds[parent]) {
            (Speed::High, _) => 0,
            (_, Speed::High) if hub != 0 => u32::from(hub) << 16 | u32::from(port) << 23,
            _ => self.translators[parent],
        };
        self.speeds[usize::from(address)] = speed;
        self.translators[usize::from(address)] = translator;
        // The device answers to address 0 first.
        self.translators[0] = translator;
        Ok(())
    }

    fn buffer(&self, slot: usize) -> *mut u8 {
        (self.buffers.user_va + slot * MAX_PACKET) as *mut u8
    }

    fn start(&mut self, slot: usize, to: &Endpoint, token: Token, toggle: bool, bytes: usize) {
        self.set_target(slot, to);
        let token = match token {
            Token::Out => 0,
            Token::In => 1,
            Token::Setup => 2,
        };
        let place = queue(slot);
        if self.get(place + QUEUE_STATE) & STOPPED != 0 {
            // After an error, the queue waits for this.
            self.set(place + NEXT_TRANSFER, self.phys(transfer(slot)));
            self.set(place + QUEUE_STATE, 0);
        }
        self.bytes[slot] = bytes;
        let place = transfer(slot);
        let buffer = if slot < SLOTS {
            (self.buffers.phys_addr + slot * MAX_PACKET) as u32
        } else if slot == NET_RX {
            self.net_rx.phys_addr as u32
        } else if slot == NET_TX {
            self.net_tx.phys_addr as u32
        } else {
            self.data.phys_addr as u32
        };
        self.set(place + 12, buffer);
        const THREE_TRIES: u32 = 3 << 10;
        let toggle = u32::from(toggle) << 31;
        let flags = token << 8 | THREE_TRIES | (bytes as u32) << 16 | toggle;
        self.set(place + 8, flags | ACTIVE);
    }

    fn transfer(
        &mut self,
        to: &Endpoint,
        token: Token,
        toggle: &mut bool,
        data: &mut [u8],
    ) -> Result<usize> {
        let slot = if token == Token::In {
            FROM_DISK
        } else {
            TO_DISK
        };
        if data.is_empty() {
            self.start(slot, to, token, *toggle, 0);
            let mut result = None;
            wait(DISK_MS, || {
                result = self.done(slot);
                result.is_some()
            });
            let Some(result) = result else {
                self.stop(slot);
                return Err(errno::EIO);
            };
            result?;
            *toggle = !*toggle;
            return Ok(0);
        }
        let buffer = self.data.user_va as *mut u8;
        let mut done = 0;
        for part in data.chunks_mut(PAGE) {
            if token == Token::Out {
                // SAFETY: parts are not longer than the page, which the controller does not use now.
                unsafe { buffer.copy_from_nonoverlapping(part.as_ptr(), part.len()) };
            }
            compiler_fence(Ordering::SeqCst);
            self.start(slot, to, token, *toggle, part.len());
            let mut result = None;
            wait(DISK_MS, || {
                result = self.done(slot);
                result.is_some()
            });
            let Some(result) = result else {
                self.stop(slot);
                return Err(errno::EIO);
            };
            compiler_fence(Ordering::SeqCst);
            let bytes = result?.min(part.len());
            if token == Token::In {
                // SAFETY: as above.
                unsafe { buffer.copy_to_nonoverlapping(part.as_mut_ptr(), bytes) };
            }
            let packets = bytes.div_ceil(to.packet.into()).max(1);
            *toggle ^= packets % 2 == 1;
            done += bytes;
            if bytes < part.len() {
                break;
            }
        }
        Ok(done)
    }

    fn listen(&mut self, from: &Endpoint, toggle: bool) -> Result<()> {
        self.start(NET_RX, from, Token::In, toggle, FRAME_ROOM);
        Ok(())
    }

    fn heard(&mut self, frame: &mut [u8; FRAME_ROOM]) -> Option<Result<usize>> {
        let result = self.done(NET_RX)?;
        compiler_fence(Ordering::SeqCst);
        match result {
            Ok(bytes) => {
                let bytes = bytes.min(FRAME_ROOM);
                // SAFETY: `net_rx` is a 4 KiB DMA page and the controller finished writing it.
                unsafe {
                    (self.net_rx.user_va as *const u8)
                        .copy_to_nonoverlapping(frame.as_mut_ptr(), bytes);
                }
                Some(Ok(bytes))
            }
            Err(code) => Some(Err(code)),
        }
    }

    fn stop_listening(&mut self) {
        self.stop(NET_RX);
    }

    fn start_send(&mut self, to: &Endpoint, toggle: bool, data: &[u8]) -> Result<()> {
        if data.len() > FRAME_ROOM {
            return Err(errno::EINVAL);
        }
        if !data.is_empty() {
            // SAFETY: `data.len() <= FRAME_ROOM == PAGE` and `net_tx` is idle while `NET_TX` is free.
            unsafe {
                (self.net_tx.user_va as *mut u8)
                    .copy_from_nonoverlapping(data.as_ptr(), data.len());
            }
            compiler_fence(Ordering::SeqCst);
        }
        self.start(NET_TX, to, Token::Out, toggle, data.len());
        Ok(())
    }

    fn sent(&mut self) -> Option<Result<usize>> {
        let result = self.done(NET_TX)?;
        compiler_fence(Ordering::SeqCst);
        Some(result)
    }

    fn stop_sending(&mut self) {
        self.stop(NET_TX);
    }

    fn done(&mut self, slot: usize) -> Option<Result<usize>> {
        // Also makes waiting programs wait for real time.
        self.read(FRAME);
        let state = self.get(transfer(slot) + 8);
        if state & ACTIVE != 0 {
            None
        } else if state & STOPPED != 0 {
            Some(Err(errno::EIO))
        } else {
            let missing = (state >> 16 & 0x7FFF) as usize;
            Some(Ok(self.bytes[slot].saturating_sub(missing)))
        }
    }

    fn stop(&mut self, slot: usize) {
        self.change(|| {
            // The queue has a copy of the transfer.
            self.set(transfer(slot) + 8, 0);
            self.set(queue(slot) + QUEUE_STATE, STOPPED);
        });
    }
}
