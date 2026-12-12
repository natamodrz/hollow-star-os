//! Realtek RTL8139: older PCs and QEMU's `rtl8139`. Received frames follow each other in one ring
//! of 8 KiB; frames to send go through four buffers in turn.

use libdelta::{Result, sleep};

use crate::card::{Card, FRAME, Page, Ports, pages_in_a_row};

const ADDRESS: u16 = 0x00;
const SEND_STATUS: u16 = 0x10;
const SEND_ADDRESS: u16 = 0x20;
const RING_START: u16 = 0x30;
const COMMAND: u16 = 0x37;
const READ_PLACE: u16 = 0x38;
const INTERRUPT_MASK: u16 = 0x3C;
const INTERRUPT_STATUS: u16 = 0x3E;
const SEND_CONFIG: u16 = 0x40;
const RECEIVE_CONFIG: u16 = 0x44;
const CONFIG1: u16 = 0x52;
const MEDIA_STATUS: u16 = 0x58;

const RESET: u8 = 0x10;
const RECEIVE: u8 = 0x08;
const SEND: u8 = 0x04;
const EMPTY: u8 = 0x01;
/// Frames to us, to many and to all.
const ACCEPT: u32 = 1 << 1 | 1 << 2 | 1 << 3;
/// Frames that begin before the end of the ring go on after it, not at its beginning.
const NO_WRAP: u32 = 1 << 7;
const LONGEST_DMA: u32 = 6 << 8;
const LINK_FAILED: u8 = 1 << 2;
const OWNED_BY_US: u32 = 1 << 13;
const RING: usize = 8192;

pub struct Rtl8139 {
    io: Ports,
    mac: [u8; 6],
    /// 8 KiB, 16 bytes and a whole frame, because frames do not wrap.
    ring: [Page; 3],
    place: usize,
    buffers: [Page; 4],
    next: usize,
}

impl Rtl8139 {
    pub fn new(base: u16) -> Result<Self> {
        let io = Ports(base);
        io.write8(CONFIG1, 0);
        io.write8(COMMAND, RESET);
        for _ in 0..100 {
            if io.read8(COMMAND) & RESET == 0 {
                break;
            }
            sleep(1);
        }
        let mac = core::array::from_fn(|i| io.read8(ADDRESS + i as u16));
        let ring = pages_in_a_row::<3>()?;
        let card = Self {
            io,
            mac,
            ring,
            place: 0,
            buffers: [Page::new()?, Page::new()?, Page::new()?, Page::new()?],
            next: 0,
        };
        io.write32(RING_START, ring[0].phys as u32);
        io.write16(INTERRUPT_MASK, 0);
        io.write8(COMMAND, RECEIVE | SEND);
        io.write32(RECEIVE_CONFIG, ACCEPT | NO_WRAP | LONGEST_DMA);
        io.write32(SEND_CONFIG, LONGEST_DMA);
        io.write16(READ_PLACE, 0u16.wrapping_sub(16));
        Ok(card)
    }

    fn ring_byte(&self, at: usize) -> u8 {
        let at = at % (3 * 4096);
        self.ring[at / 4096].read8(at % 4096)
    }
}

impl Card for Rtl8139 {
    fn mac(&self) -> [u8; 6] {
        self.mac
    }

    fn link(&mut self) -> bool {
        self.io.read8(MEDIA_STATUS) & LINK_FAILED == 0
    }

    fn send(&mut self, frame: &[u8]) {
        let i = self.next;
        let status = SEND_STATUS + 4 * i as u16;
        for _ in 0..100_000 {
            // Free while the card owns nothing of it: after reset, or when it has sent it.
            if self.io.read32(status) & OWNED_BY_US != 0 || self.io.read32(status) == 0 {
                break;
            }
        }
        let length = frame.len().clamp(60, FRAME);
        self.buffers[i].copy_in(0, &frame[..frame.len().min(FRAME)]);
        for pad in frame.len()..length {
            self.buffers[i].write8(pad, 0);
        }
        self.io
            .write32(SEND_ADDRESS + 4 * i as u16, self.buffers[i].phys as u32);
        // Clearing the ownership bit with the length starts sending.
        self.io.write32(status, length as u32);
        self.next = (i + 1) % 4;
    }

    fn receive(&mut self, out: &mut [u8; FRAME]) -> Option<usize> {
        if self.io.read8(COMMAND) & EMPTY != 0 {
            return None;
        }
        let at = self.place;
        let header = u16::from_le_bytes([self.ring_byte(at), self.ring_byte(at + 1)]);
        let size = u16::from_le_bytes([self.ring_byte(at + 2), self.ring_byte(at + 3)]) as usize;
        let good = header & 1 != 0 && (64..=FRAME + 4).contains(&size);
        let length = size.saturating_sub(4).min(FRAME);
        for (i, byte) in out[..length].iter_mut().enumerate() {
            *byte = self.ring_byte(at + 4 + i);
        }
        self.place = (at + size + 4 + 3) & !3;
        self.place %= RING;
        self.io
            .write16(READ_PLACE, (self.place as u16).wrapping_sub(16));
        self.io.write16(INTERRUPT_STATUS, 0xFFFF);
        if !good {
            // A broken ring starts again.
            self.io.write8(COMMAND, SEND);
            self.io.write8(COMMAND, RECEIVE | SEND);
            self.place = 0;
            self.io.write16(READ_PLACE, 0u16.wrapping_sub(16));
            return None;
        }
        Some(length)
    }
}
