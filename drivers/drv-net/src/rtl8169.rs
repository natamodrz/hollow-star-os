//! Realtek RTL8101E/8102E/8168 (`r8169` family), common in netbooks. Like the e1000, the card
//! uses rings of descriptors; each one has an ownership bit.

use libdelta::{Result, sleep};

use crate::card::{Card, FRAME, Mmio, Page};

const ADDRESS: usize = 0x00;
const SEND_RING: usize = 0x20;
const COMMAND: usize = 0x37;
const SEND_POLL: usize = 0x38;
const INTERRUPT_MASK: usize = 0x3C;
const INTERRUPT_STATUS: usize = 0x3E;
const SEND_CONFIG: usize = 0x40;
const RECEIVE_CONFIG: usize = 0x44;
const LOCK: usize = 0x50;
const PHY_STATUS: usize = 0x6C;
const LONGEST_RECEIVED: usize = 0xDA;
const RECEIVE_RING: usize = 0xE4;

const RESET: u8 = 0x10;
const RECEIVE: u8 = 0x08;
const SEND: u8 = 0x04;
const UNLOCK: u8 = 0xC0;
const LINK: u8 = 1 << 1;
const OWN: u32 = 1 << 31;
const END_OF_RING: u32 = 1 << 30;
const FIRST: u32 = 1 << 29;
const LAST: u32 = 1 << 28;
const SEND_NORMAL: u8 = 0x40;

const RECEIVED: usize = 16;
const SENT: usize = 8;
const BUFFER: usize = 2048;

pub struct Rtl8169 {
    io: Mmio,
    mac: [u8; 6],
    receive_ring: Page,
    receive_buffers: [Page; RECEIVED / 2],
    next_received: usize,
    send_ring: Page,
    send_buffers: [Page; SENT / 2],
    next_sent: usize,
}

impl Rtl8169 {
    pub fn new(registers: usize) -> Result<Self> {
        let io = Mmio(registers);
        io.write8(COMMAND, RESET);
        for _ in 0..100 {
            if io.read8(COMMAND) & RESET == 0 {
                break;
            }
            sleep(1);
        }
        let mut card = Self {
            io,
            mac: core::array::from_fn(|i| io.read8(ADDRESS + i)),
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
        for i in 0..RECEIVED {
            card.give_back(i);
            let buffer = card.receive_buffers[i / 2].phys + (i % 2 * BUFFER) as u64;
            card.receive_ring.write32(16 * i + 8, buffer as u32);
            card.receive_ring
                .write32(16 * i + 12, (buffer >> 32) as u32);
        }
        for i in 0..SENT {
            card.send_ring.write32(16 * i, 0);
        }
        io.write8(LOCK, UNLOCK);
        io.write8(COMMAND, RECEIVE | SEND);
        io.write16(LONGEST_RECEIVED, FRAME as u16);
        // No gap limit, unlimited DMA bursts; frames to us, to many and to all.
        io.write32(SEND_CONFIG, 3 << 24 | 7 << 8);
        io.write32(RECEIVE_CONFIG, 7 << 13 | 7 << 8 | 0xE);
        let (send, receive) = (card.send_ring.phys, card.receive_ring.phys);
        io.write32(SEND_RING, send as u32);
        io.write32(SEND_RING + 4, (send >> 32) as u32);
        io.write32(RECEIVE_RING, receive as u32);
        io.write32(RECEIVE_RING + 4, (receive >> 32) as u32);
        io.write16(INTERRUPT_MASK, 0);
        io.write16(INTERRUPT_STATUS, 0xFFFF);
        io.write8(LOCK, 0);
        Ok(card)
    }

    fn give_back(&self, i: usize) {
        let end = if i == RECEIVED - 1 { END_OF_RING } else { 0 };
        self.receive_ring.write32(16 * i, OWN | end | BUFFER as u32);
        self.receive_ring.write32(16 * i + 4, 0);
    }
}

impl Card for Rtl8169 {
    fn mac(&self) -> [u8; 6] {
        self.mac
    }

    fn link(&mut self) -> bool {
        self.io.read8(PHY_STATUS) & LINK != 0
    }

    fn send(&mut self, frame: &[u8]) {
        let i = self.next_sent;
        for _ in 0..100_000 {
            if self.send_ring.read32(16 * i) & OWN == 0 {
                break;
            }
        }
        let length = frame.len().clamp(60, FRAME);
        let page = self.send_buffers[i / 2];
        let offset = i % 2 * BUFFER;
        page.copy_in(offset, &frame[..frame.len().min(FRAME)]);
        for pad in frame.len()..length {
            page.write8(offset + pad, 0);
        }
        let buffer = page.phys + offset as u64;
        self.send_ring.write32(16 * i + 8, buffer as u32);
        self.send_ring.write32(16 * i + 12, (buffer >> 32) as u32);
        self.send_ring.write32(16 * i + 4, 0);
        let end = if i == SENT - 1 { END_OF_RING } else { 0 };
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        self.send_ring
            .write32(16 * i, OWN | end | FIRST | LAST | length as u32);
        self.io.write8(SEND_POLL, SEND_NORMAL);
        self.next_sent = (i + 1) % SENT;
    }

    fn receive(&mut self, out: &mut [u8; FRAME]) -> Option<usize> {
        let i = self.next_received;
        let state = self.receive_ring.read32(16 * i);
        if state & OWN != 0 {
            return None;
        }
        // With the checksum of the frame.
        let length = ((state & 0x3FFF) as usize).saturating_sub(4).min(FRAME);
        self.receive_buffers[i / 2].copy_out(i % 2 * BUFFER, &mut out[..length]);
        self.give_back(i);
        self.next_received = (i + 1) % RECEIVED;
        self.io.write16(INTERRUPT_STATUS, 0xFFFF);
        Some(length)
    }
}
