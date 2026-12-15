//! Atheros AR8131 and AR8132, the latter in many netbooks. Like the others, they use rings of
//! descriptors, but received frames are announced in a ring of their own.
//!
//! What the registers mean comes from the `alc` driver of FreeBSD (BSD-2-Clause, Copyright 2009
//! Pyun YongHyeon). The code is our own. AR8151 and AR8152 need more settings, which are not here.

use core::sync::atomic::{Ordering, fence};

use libdelta::{Result, println, sleep, uptime_ms};

use crate::card::{Card, FRAME, Mmio, Page};

const MAC_FROM_MEMORY: usize = 0x0218;
const BAD_FRAMES: usize = 0x010C;
const PCIE: usize = 0x1000;
const CLOCK_OPTIONS: usize = 0x12F0;
const POWER: usize = 0x12F8;
const LINK_STATE: usize = 0x12FC;
const MASTER: usize = 0x1400;
const PHY_CONTROL: usize = 0x140C;
const BUSY_PARTS: usize = 0x1410;
const MDIO: usize = 0x1414;
const MAC_CONTROL: usize = 0x1480;
const GAPS: usize = 0x1484;
const ADDRESS_LOW: usize = 0x1488;
const ADDRESS_HIGH: usize = 0x148C;
const MULTICAST: usize = 0x1490;
const HALF_DUPLEX: usize = 0x1498;
const LONGEST: usize = 0x149C;
const WAKE: usize = 0x14A0;
const SPREAD: usize = 0x14E0;
const RECEIVE_MEMORY: usize = 0x1524;
const LOAD: usize = 0x1534;
const RECEIVE_HIGH: usize = 0x1540;
const SEND_HIGH: usize = 0x1544;
const BUFFER_RING: usize = 0x1550;
const BUFFER_COUNT: usize = 0x1560;
const BUFFER_SIZE: usize = 0x1564;
const DONE_RING: usize = 0x1568;
const DONE_COUNT: usize = 0x1578;
const URGENT_RING: usize = 0x157C;
const SEND_RING: usize = 0x1580;
const SEND_COUNT: usize = 0x1584;
const SEND_QUEUE: usize = 0x1590;
const SPLIT_LIMIT: usize = 0x1594;
const RECEIVE_QUEUE: usize = 0x15A0;
const FREE_LIMIT: usize = 0x15A4;
const PAUSE_LIMIT: usize = 0x15A8;
const SPREAD_CPU: usize = 0x15B8;
const MEMORY_ACCESS: usize = 0x15C0;
const COUNTERS_HIGH: usize = 0x1548;
const COUNTERS: usize = 0x154C;
const SEND_COUNTER: usize = 0x1588;
const MODERATION: usize = 0x1408;
const COUNTER_TIMER: usize = 0x15C4;
const SEND_TIMER: usize = 0x15CC;
const BUFFERS_GIVEN: usize = 0x15E0;
const SEND_GIVEN: usize = 0x15F0;
const SEND_DONE: usize = 0x15F4;
const INTERRUPT_STATUS: usize = 0x1600;
const INTERRUPT_MASK: usize = 0x1604;
const INTERRUPT_TIMER: usize = 0x1608;
const HEADER_SPLIT: usize = 0x160C;
const CLOCKS: usize = 0x1814;

const RESET: u32 = 1;
const OUT_OF_BAND_OFF: u32 = 1 << 6;
/// Left over from saving power.
const CLOCK_OFF: u32 = 1 << 12;
/// For the register [`MODERATION`], and one of its own.
const TIMERS: u32 = 1 << 10 | 1 << 11 | 1 << 7;
/// The four parts that work on frames.
const FRAME_PARTS: u32 = 0xF;

const PHY_READ: u32 = 1 << 21;
const PHY_PREAMBLE: u32 = 1 << 22;
const PHY_START: u32 = 1 << 23;
const PHY_BUSY: u32 = 1 << 27;

/// Register of the PHY with the result of the talk about the speed.
const PHY_STATE: u32 = 0x11;
const PHY_CONTROL_2: u32 = 0x10;
/// The speed is known.
const PHY_RESOLVED: u32 = 1 << 11;
const PHY_SPEED: u32 = 3 << 14;
const PHY_GIGABIT: u32 = 2 << 14;
const PHY_FULL_DUPLEX: u32 = 1 << 13;

const MAC_SEND: u32 = 1 << 0;
const MAC_RECEIVE: u32 = 1 << 1;
const MAC_FULL_DUPLEX: u32 = 1 << 5;
/// Adds checksums, fills up short frames, with a preamble of 7 bytes, and receives frames to all.
const MAC_NORMAL: u32 = 1 << 6 | 1 << 7 | 7 << 10 | 1 << 26;
const MAC_SLOW: u32 = 1 << 20;
const MAC_GIGABIT: u32 = 2 << 20;

const SEND_QUEUE_ON: u32 = 1 << 5;
const RECEIVE_QUEUE_ON: u32 = 1 << 31;

const END_OF_PACKET: u32 = 1 << 31;
const VALID: u32 = 1 << 31;
/// The frame is damaged or was cut off.
const ERRORS: u32 = 0xF << 20 | 1 << 24 | 1 << 30;

/// As in the driver that these numbers come from.
const RING: usize = 256;
const SEND_BUFFERS: usize = 8;
const BUFFER: usize = 2048;

const LINK_CHECK_MS: u64 = 500;
/// After this time with a cable, and at the latest after three times as long.
const REPORT_MS: u64 = 10_000;

pub struct Atheros {
    io: Mmio,
    gigabit: bool,
    mac: [u8; 6],
    connected: bool,
    checked: u64,
    /// Free buffers for the card, and the frames that it has received.
    free_ring: Page,
    done_ring: Page,
    buffers: [Page; RING / 2],
    next_received: usize,
    send_ring: Page,
    send_buffers: [Page; SEND_BUFFERS / 2],
    next_sent: usize,
    /// The card gets a place for its counters, which nobody reads.
    counters: Page,
    /// Frames that were received, and when the state is written to the messages.
    received: u32,
    report: Option<u64>,
}

fn read_mac(io: Mmio) -> [u8; 6] {
    let [_, _, a, b] = io.read32(ADDRESS_HIGH).to_be_bytes();
    let [c, d, e, f] = io.read32(ADDRESS_LOW).to_be_bytes();
    [a, b, c, d, e, f]
}

impl Atheros {
    pub fn new(registers: usize, gigabit: bool) -> Result<Self> {
        let io = Mmio(registers);
        // The BIOS or the card itself has put it there.
        let mut card = Self {
            io,
            gigabit,
            mac: read_mac(io),
            connected: false,
            checked: 0,
            free_ring: Page::new()?,
            done_ring: Page::new()?,
            buffers: [Page::new()?; RING / 2],
            next_received: 0,
            send_ring: Page::new()?,
            send_buffers: [Page::new()?; SEND_BUFFERS / 2],
            next_sent: 0,
            counters: Page::new()?,
            received: 0,
            report: Some(uptime_ms() + REPORT_MS),
        };
        for page in card.buffers.iter_mut().chain(&mut card.send_buffers) {
            *page = Page::new()?;
        }
        card.wake();
        card.reset_phy();
        card.stop();
        io.write32(MASTER, io.read32(MASTER) | OUT_OF_BAND_OFF | RESET);
        card.wait(|| io.read32(MASTER) & RESET == 0);
        card.wait(|| io.read32(BUSY_PARTS) & FRAME_PARTS == 0);
        if matches!(card.mac, [0, 0, 0, 0, 0, 0] | [0xFF, ..]) {
            card.load_mac();
        }
        card.set_up_rings();
        card.set_up_queues();
        // Switches on the rest of the PHY, which also finds out which wires are crossed.
        card.write_phy(0x1D, 0x29);
        card.write_phy(0x1E, 0);
        let control = card.read_phy(PHY_CONTROL_2) & !(1 << 3);
        card.write_phy(PHY_CONTROL_2, control | 3 << 5 | 1 << 11 | 1 << 1);
        // Asks the other side for the speed again. Those for 100 Mbit/s would promise more.
        card.write_phy(4, 0x01E1);
        card.write_phy(9, if gigabit { 0x0200 } else { 0 });
        card.write_phy(0, 0x9200);
        Ok(card)
    }

    fn wait(&self, ready: impl Fn() -> bool) {
        for _ in 0..20 {
            if (0..100).any(|_| ready()) {
                return;
            }
            sleep(1);
        }
    }

    /// Undoes what the system before has done to save power, and keeps the card awake.
    fn wake(&self) {
        let io = self.io;
        let change = |register: usize, off: u32, on: u32| {
            io.write32(register, io.read32(register) & !off | on);
        };
        change(BAD_FRAMES, 1 << 4 | 1 << 13, 0);
        change(LINK_STATE, 1 << 12, 0);
        change(PCIE, 0, 1 << 2);
        change(MASTER, CLOCK_OFF, 0);
        // No L0s and L1, the states of PCI Express for saving power.
        let states = 0xF << 16 | 1 << 13 | 1 << 12 | 1 << 3 | 1 << 30 | 1 << 6;
        change(POWER, states, 1 << 7 | 1 << 5 | 1 << 4);
    }

    /// Lets the card read its address from its own memory again.
    fn load_mac(&mut self) {
        let io = self.io;
        io.write32(CLOCK_OPTIONS, io.read32(CLOCK_OPTIONS) | 2);
        sleep(1);
        io.write32(WAKE, 0);
        io.write32(MAC_FROM_MEMORY, io.read32(MAC_FROM_MEMORY) | 1 << 11);
        self.wait(|| io.read32(MAC_FROM_MEMORY) & 1 << 11 == 0);
        io.write32(CLOCK_OPTIONS, io.read32(CLOCK_OPTIONS) & !2);
        self.mac = read_mac(io);
        if matches!(self.mac, [0, 0, 0, 0, 0, 0] | [0xFF, ..]) {
            // One for own use, which no other card has.
            self.mac = [0x02, 0x48, 0x53, 0x4F, 0x53, 0x01];
        }
    }

    fn reset_phy(&self) {
        const ANALOG: u16 = 1 << 12;
        for value in [ANALOG, ANALOG | 1] {
            self.io.write16(PHY_CONTROL, value);
            self.io.read16(PHY_CONTROL);
            sleep(10);
        }
        // Settings of the analog part, through one register for the place and one for the value.
        for (place, value) in [
            (0x29, 0xB6DD),
            (0x12, 0x4C04),
            (0x05, 0x2C42),
            (0x36, 0xC02C),
            (0x04, 0x88BB),
            (0x00, 0x02E1),
        ] {
            self.write_phy(0x1D, place);
            self.write_phy(0x1E, value);
        }
        sleep(1);
        // It must not sleep without a cable.
        for place in [0x29, 0x0B] {
            self.write_phy(0x1D, place);
            let value = self.read_phy(0x1E);
            self.write_phy(0x1D, place);
            self.write_phy(0x1E, value & 0x7FFF);
        }
    }

    fn read_phy(&self, register: u32) -> u32 {
        let order = PHY_START | PHY_READ | PHY_PREAMBLE | register << 16;
        self.io.write32(MDIO, order);
        self.wait(|| self.io.read32(MDIO) & (PHY_START | PHY_BUSY) == 0);
        self.io.read32(MDIO) & 0xFFFF
    }

    fn write_phy(&self, register: u32, value: u32) {
        let order = PHY_START | PHY_PREAMBLE | register << 16 | value;
        self.io.write32(MDIO, order);
        self.wait(|| self.io.read32(MDIO) & (PHY_START | PHY_BUSY) == 0);
    }

    fn set_up_rings(&self) {
        let io = self.io;
        for i in 0..RING {
            let buffer = self.buffers[i / 2].phys + (i % 2 * BUFFER) as u64;
            self.free_ring.write32(8 * i, buffer as u32);
            self.free_ring.write32(8 * i + 4, (buffer >> 32) as u32);
            self.done_ring.write32(16 * i + 12, 0);
            self.send_ring.write32(16 * i + 4, 0);
        }
        io.write32(CLOCKS, 0);
        let [a, b, c, d, e, f] = self.mac;
        io.write32(ADDRESS_LOW, u32::from_be_bytes([c, d, e, f]));
        io.write32(ADDRESS_HIGH, u32::from_be_bytes([0, 0, a, b]));
        io.read32(WAKE);
        io.write32(WAKE, 0);
        // Pages for devices are all below 4 GiB, so the upper halves are the same.
        io.write32(SEND_HIGH, (self.send_ring.phys >> 32) as u32);
        io.write32(SEND_RING, self.send_ring.phys as u32);
        io.write32(URGENT_RING, 0);
        io.write32(SEND_COUNT, RING as u32);
        io.write32(RECEIVE_HIGH, (self.free_ring.phys >> 32) as u32);
        io.write32(BUFFER_RING, self.free_ring.phys as u32);
        io.write32(BUFFER_COUNT, RING as u32);
        io.write32(BUFFER_SIZE, FRAME as u32);
        io.write32(DONE_RING, self.done_ring.phys as u32);
        // Three more rings each that nobody uses.
        for i in 1..4 {
            io.write32(BUFFER_RING + 4 * i, 0);
            io.write32(DONE_RING + 4 * i, 0);
        }
        io.write32(DONE_COUNT, RING as u32);
        io.write32(SEND_COUNTER, self.counters.phys as u32 + 2048);
        io.write32(COUNTERS_HIGH, (self.counters.phys >> 32) as u32);
        io.write32(COUNTERS, self.counters.phys as u32);
        fence(Ordering::SeqCst);
        io.write32(LOAD, 1);
        // Times for interrupts, in steps of 2 microseconds. Received frames may wait for them, too.
        io.write32(MODERATION, 50 << 16 | 500);
        io.write32(MASTER, io.read32(MASTER) | TIMERS);
    }

    fn set_up_queues(&self) {
        let io = self.io;
        for register in [
            INTERRUPT_TIMER,
            SEND_TIMER,
            COUNTER_TIMER,
            HEADER_SPLIT,
            SPREAD,
            SPREAD_CPU,
            MULTICAST,
            MULTICAST + 4,
            INTERRUPT_MASK,
        ] {
            io.write32(register, 0);
        }
        io.write32(LONGEST, FRAME as u32);
        io.write32(GAPS, 0x6040_5060);
        io.write32(HALF_DUPLEX, 0x07A1_F037);
        io.write32(SPLIT_LIMIT, FRAME as u32 >> 3);
        // Reads and writes of 128 bytes at a time, which every chipset allows.
        io.write32(SEND_QUEUE, 128 << 16 | 0xD5);
        io.write32(FREE_LIMIT, 0x210);
        let memory = io.read32(RECEIVE_MEMORY) & 0xFFF;
        io.write32(PAUSE_LIMIT, (memory * 8 / 10) << 16 | (memory * 3 / 10));
        io.write32(RECEIVE_QUEUE, 8 << 20);
        io.write32(MEMORY_ACCESS, 0x0104_7C04);
        io.write32(MAC_CONTROL, MAC_NORMAL | MAC_FULL_DUPLEX | MAC_SLOW);
        io.write32(INTERRUPT_STATUS, u32::MAX);
        io.write32(INTERRUPT_STATUS, 0);
        io.write32(BUFFERS_GIVEN, RING as u32 - 1);
    }

    fn stop(&self) {
        let io = self.io;
        let off = |register: usize, bits: u32| io.write32(register, io.read32(register) & !bits);
        off(RECEIVE_QUEUE, RECEIVE_QUEUE_ON);
        off(SEND_QUEUE, SEND_QUEUE_ON);
        off(MAC_CONTROL, MAC_SEND | MAC_RECEIVE);
        self.wait(|| io.read32(BUSY_PARTS) & FRAME_PARTS == 0);
    }

    /// Starts with the speed that both sides have agreed on.
    fn start(&self) {
        let io = self.io;
        let state = self.read_phy(PHY_STATE);
        let gigabit = self.gigabit && state & PHY_SPEED == PHY_GIGABIT;
        let full = state & PHY_FULL_DUPLEX != 0;
        let speed = if gigabit { MAC_GIGABIT } else { MAC_SLOW };
        let duplex = if full { MAC_FULL_DUPLEX } else { 0 };
        let queue = io.read32(RECEIVE_QUEUE) | RECEIVE_QUEUE_ON;
        io.write32(RECEIVE_QUEUE, queue);
        io.write32(SEND_QUEUE, io.read32(SEND_QUEUE) | SEND_QUEUE_ON);
        let mac = MAC_NORMAL | speed | duplex | MAC_SEND | MAC_RECEIVE;
        io.write32(MAC_CONTROL, mac);
    }

    /// One line for finding problems on computers that are not here.
    fn tell(&self) {
        let io = self.io;
        let phy = [0, 1, 4, 5, PHY_CONTROL_2, PHY_STATE].map(|register| self.read_phy(register));
        println!(
            "[net]    Atheros PHY {phy:04x?}, received {}",
            self.received
        );
        let card = [
            MASTER,
            BUSY_PARTS,
            MAC_CONTROL,
            POWER,
            SEND_QUEUE,
            RECEIVE_QUEUE,
            MEMORY_ACCESS,
            SEND_GIVEN,
            SEND_DONE,
            BUFFERS_GIVEN,
            INTERRUPT_STATUS,
        ];
        println!("[net]    Atheros card {:x?}", card.map(|r| io.read32(r)));
    }

    fn check_link(&mut self) {
        let now = uptime_ms();
        if now < self.checked + LINK_CHECK_MS {
            return;
        }
        self.checked = now;
        // The first answer may be older. Bits: link, and that both sides agree.
        self.read_phy(1);
        let connected =
            self.read_phy(1) & 0x24 == 0x24 && self.read_phy(PHY_STATE) & PHY_RESOLVED != 0;
        if connected != self.connected {
            self.connected = connected;
            self.stop();
            if connected {
                self.start();
                self.report = self.report.map(|_| now + REPORT_MS);
            }
        }
        if self.report.is_some_and(|time| now >= time) {
            self.report = None;
            self.tell();
        }
    }
}

impl Card for Atheros {
    fn mac(&self) -> [u8; 6] {
        self.mac
    }

    fn link(&mut self) -> bool {
        self.check_link();
        self.connected
    }

    fn send(&mut self, frame: &[u8]) {
        if !self.connected {
            return;
        }
        let i = self.next_sent;
        // The card must have finished with this buffer.
        let waiting = |io: Mmio| (i + RING - (io.read32(SEND_DONE) >> 16) as usize) % RING;
        for _ in 0..100_000 {
            if waiting(self.io) < SEND_BUFFERS {
                break;
            }
        }
        let place = i % SEND_BUFFERS;
        let (page, offset) = (self.send_buffers[place / 2], place % 2 * BUFFER);
        let length = frame.len().min(FRAME);
        page.copy_in(offset, &frame[..length]);
        let buffer = page.phys + offset as u64;
        self.send_ring.write32(16 * i, length as u32);
        self.send_ring.write32(16 * i + 4, END_OF_PACKET);
        self.send_ring.write32(16 * i + 8, buffer as u32);
        self.send_ring.write32(16 * i + 12, (buffer >> 32) as u32);
        self.next_sent = (i + 1) % RING;
        fence(Ordering::SeqCst);
        self.io.write32(SEND_GIVEN, (self.next_sent as u32) << 16);
    }

    fn receive(&mut self, out: &mut [u8; FRAME]) -> Option<usize> {
        self.check_link();
        for _ in 0..RING {
            let i = self.next_received;
            let state = self.done_ring.read32(16 * i + 12);
            if state & VALID == 0 {
                return None;
            }
            let buffer = (self.done_ring.read32(16 * i) >> 20) as usize % RING;
            // With the checksum of the frame.
            let length = ((state & 0x3FFF) as usize).saturating_sub(4).min(FRAME);
            let good = state & ERRORS == 0;
            self.received += 1;
            if good {
                self.buffers[buffer / 2].copy_out(buffer % 2 * BUFFER, &mut out[..length]);
            }
            self.done_ring.write32(16 * i + 12, 0);
            fence(Ordering::SeqCst);
            // The buffers come back in the same order, one for each frame.
            self.io.write32(BUFFERS_GIVEN, i as u32);
            self.next_received = (i + 1) % RING;
            if good {
                return Some(length);
            }
        }
        None
    }
}
