//! Intel PRO/1000 (`e1000`): QEMU's usual card and many PCs. The card reads and writes rings of
//! descriptors in memory; the driver only moves the tail pointers.

use libdelta::{Result, sleep};

use crate::card::{Card, FRAME, Mmio, Page};

const CONTROL: usize = 0x0000;
const STATUS: usize = 0x0008;
const EEPROM_READ: usize = 0x0014;
const INTERRUPT_MASK_CLEAR: usize = 0x00D8;
const RECEIVE_CONTROL: usize = 0x0100;
const SEND_CONTROL: usize = 0x0400;
const SEND_GAP: usize = 0x0410;
const RECEIVE_RING: usize = 0x2800;
const SEND_RING: usize = 0x3800;
// Offsets from a ring's registers.
const LOW: usize = 0x00;
const HIGH: usize = 0x04;
const LENGTH: usize = 0x08;
const HEAD: usize = 0x10;
const TAIL: usize = 0x18;
const MULTICAST: usize = 0x5200;
const ADDRESS_LOW: usize = 0x5400;
const ADDRESS_HIGH: usize = 0x5404;

const RESET: u32 = 1 << 26;
const SET_LINK_UP: u32 = 1 << 6;
const AUTO_SPEED: u32 = 1 << 5;
const LINK_UP: u32 = 1 << 1;
const ENABLE: u32 = 1 << 1;
const BROADCAST: u32 = 1 << 15;
const STRIP_CHECKSUM: u32 = 1 << 26;
const PAD_SHORT: u32 = 1 << 3;
/// Descriptor done.
const DONE: u8 = 1;
const END_OF_PACKET: u8 = 1;
const ADD_CHECKSUM: u8 = 2;
const REPORT_STATUS: u8 = 8;

const RECEIVED: usize = 32;
const SENT: usize = 8;
/// Two buffers of 2048 bytes per page.
const BUFFER: usize = 2048;

pub struct E1000 {
    io: Mmio,
    mac: [u8; 6],
    receive_ring: Page,
    receive_buffers: [Page; RECEIVED / 2],
    next_received: usize,
    send_ring: Page,
    send_buffers: [Page; SENT / 2],
    next_sent: usize,
}

impl E1000 {
    pub fn new(registers: usize) -> Result<Self> {
        let io = Mmio(registers);
        io.write32(CONTROL, io.read32(CONTROL) | RESET);
        sleep(20);
        io.write32(INTERRUPT_MASK_CLEAR, u32::MAX);
        io.write32(CONTROL, io.read32(CONTROL) | SET_LINK_UP | AUTO_SPEED);
        let mut card = Self {
            io,
            mac: [0; 6],
            receive_ring: Page::new()?,
            receive_buffers: [Page::new()?; RECEIVED / 2],
            next_received: 0,
            send_ring: Page::new()?,
            send_buffers: [Page::new()?; SENT / 2],
            next_sent: 0,
        };
        for page in card
            .receive_buffers
            .iter_mut()
            .chain(&mut card.send_buffers)
        {
            *page = Page::new()?;
        }
        card.mac = card.read_mac();
        for i in 0..128 {
            io.write32(MULTICAST + 4 * i, 0);
        }
        // The card keeps the address it was told.
        let [a, b, c, d, e, f] = card.mac;
        io.write32(ADDRESS_LOW, u32::from_le_bytes([a, b, c, d]));
        io.write32(ADDRESS_HIGH, u32::from_le_bytes([e, f, 0, 0]) | 1 << 31);

        for i in 0..RECEIVED {
            let buffer = card.buffer(&card.receive_buffers, i);
            card.receive_ring.write32(16 * i, buffer as u32);
            card.receive_ring.write32(16 * i + 4, (buffer >> 32) as u32);
            card.receive_ring.write32(16 * i + 8, 0);
            card.receive_ring.write32(16 * i + 12, 0);
        }
        let ring = card.receive_ring.phys;
        io.write32(RECEIVE_RING + LOW, ring as u32);
        io.write32(RECEIVE_RING + HIGH, (ring >> 32) as u32);
        io.write32(RECEIVE_RING + LENGTH, (RECEIVED * 16) as u32);
        io.write32(RECEIVE_RING + HEAD, 0);
        io.write32(RECEIVE_RING + TAIL, (RECEIVED - 1) as u32);
        io.write32(RECEIVE_CONTROL, ENABLE | BROADCAST | STRIP_CHECKSUM);

        for i in 0..SENT {
            card.send_ring.write32(16 * i, 0);
            card.send_ring.write32(16 * i + 4, 0);
            card.send_ring.write32(16 * i + 8, 0);
            // Free from the start.
            card.send_ring.write32(16 * i + 12, u32::from(DONE));
        }
        let ring = card.send_ring.phys;
        io.write32(SEND_RING + LOW, ring as u32);
        io.write32(SEND_RING + HIGH, (ring >> 32) as u32);
        io.write32(SEND_RING + LENGTH, (SENT * 16) as u32);
        io.write32(SEND_RING + HEAD, 0);
        io.write32(SEND_RING + TAIL, 0);
        io.write32(SEND_GAP, 10 | 8 << 10 | 6 << 20);
        io.write32(SEND_CONTROL, ENABLE | PAD_SHORT | 0x10 << 4 | 0x40 << 12);
        Ok(card)
    }

    fn buffer(&self, pages: &[Page], i: usize) -> u64 {
        pages[i / 2].phys + (i % 2 * BUFFER) as u64
    }

    fn read_mac(&self) -> [u8; 6] {
        let low = self.io.read32(ADDRESS_LOW).to_le_bytes();
        let high = self.io.read32(ADDRESS_HIGH);
        if high & 1 << 31 != 0 {
            let high = high.to_le_bytes();
            return [low[0], low[1], low[2], low[3], high[0], high[1]];
        }
        // From the EEPROM, three words.
        let mut mac = [0; 6];
        for word in 0..3 {
            self.io.write32(EEPROM_READ, 1 | (word as u32) << 8);
            let mut value = 0;
            for _ in 0..10_000 {
                value = self.io.read32(EEPROM_READ);
                if value & 1 << 4 != 0 {
                    break;
                }
            }
            let [a, b] = ((value >> 16) as u16).to_le_bytes();
            mac[2 * word] = a;
            mac[2 * word + 1] = b;
        }
        mac
    }
}

impl Card for E1000 {
    fn mac(&self) -> [u8; 6] {
        self.mac
    }

    fn link(&mut self) -> bool {
        self.io.read32(STATUS) & LINK_UP != 0
    }

    fn send(&mut self, frame: &[u8]) {
        let i = self.next_sent;
        let descriptor = 16 * i;
        // Waits for the card to finish with this descriptor.
        for _ in 0..100_000 {
            if self.send_ring.read8(descriptor + 12) & DONE != 0 {
                break;
            }
        }
        let page = self.send_buffers[i / 2];
        let offset = i % 2 * BUFFER;
        let length = frame.len().min(FRAME);
        page.copy_in(offset, &frame[..length]);
        let buffer = self.buffer(&self.send_buffers, i);
        self.send_ring.write32(descriptor, buffer as u32);
        self.send_ring
            .write32(descriptor + 4, (buffer >> 32) as u32);
        let command = END_OF_PACKET | ADD_CHECKSUM | REPORT_STATUS;
        self.send_ring
            .write32(descriptor + 8, length as u32 | u32::from(command) << 24);
        self.send_ring.write32(descriptor + 12, 0);
        self.next_sent = (i + 1) % SENT;
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        self.io.write32(SEND_RING + TAIL, self.next_sent as u32);
    }

    fn receive(&mut self, out: &mut [u8; FRAME]) -> Option<usize> {
        let i = self.next_received;
        let descriptor = 16 * i;
        if self.receive_ring.read8(descriptor + 12) & DONE == 0 {
            return None;
        }
        let length = (self.receive_ring.read32(descriptor + 8) & 0xFFFF) as usize;
        let length = length.min(FRAME);
        self.receive_buffers[i / 2].copy_out(i % 2 * BUFFER, &mut out[..length]);
        self.receive_ring.write32(descriptor + 12, 0);
        self.next_received = (i + 1) % RECEIVED;
        self.io.write32(RECEIVE_RING + TAIL, i as u32);
        Some(length)
    }
}
