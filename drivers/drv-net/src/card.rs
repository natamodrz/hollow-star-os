//! What every network card offers, and access to registers and memory for the card.

use core::arch::asm;
use core::ptr::{read_volatile, write_volatile};

use libdelta::delta_abi::DmaPageInfo;
use libdelta::{Result, dma_page};

/// Largest Ethernet frame without its checksum, rounded up.
pub const FRAME: usize = 1536;

pub trait Card {
    fn mac(&self) -> [u8; 6];
    /// Whether a cable connects the card to something.
    fn link(&mut self) -> bool;
    /// Sends a frame of at most [`FRAME`] bytes, without its checksum.
    fn send(&mut self, frame: &[u8]);
    /// Copies the next received frame into `out` and returns its length.
    fn receive(&mut self, out: &mut [u8; FRAME]) -> Option<usize>;
    /// Reports the currently active card kind (`NET_*`) for status UI.
    fn active_kind(&mut self, default: u32) -> u32 {
        default
    }
}

/// Registers in memory.
#[derive(Clone, Copy)]
pub struct Mmio(pub usize);

impl Mmio {
    pub fn read32(self, register: usize) -> u32 {
        // SAFETY: the kernel mapped the registers of our card at this address.
        unsafe { read_volatile((self.0 + register) as *const u32) }
    }

    pub fn write32(self, register: usize, value: u32) {
        // SAFETY: as in `read32`.
        unsafe { write_volatile((self.0 + register) as *mut u32, value) }
    }

    pub fn read16(self, register: usize) -> u16 {
        // SAFETY: as in `read32`.
        unsafe { read_volatile((self.0 + register) as *const u16) }
    }

    pub fn write16(self, register: usize, value: u16) {
        // SAFETY: as in `read32`.
        unsafe { write_volatile((self.0 + register) as *mut u16, value) }
    }

    pub fn read8(self, register: usize) -> u8 {
        // SAFETY: as in `read32`.
        unsafe { read_volatile((self.0 + register) as *const u8) }
    }

    pub fn write8(self, register: usize, value: u8) {
        // SAFETY: as in `read32`.
        unsafe { write_volatile((self.0 + register) as *mut u8, value) }
    }
}

/// Registers at I/O ports.
#[derive(Clone, Copy)]
pub struct Ports(pub u16);

impl Ports {
    pub fn read8(self, register: u16) -> u8 {
        let value: u8;
        // SAFETY: the kernel granted these ports; reading them cannot affect memory.
        unsafe { asm!("in al, dx", in("dx") self.0 + register, out("al") value, options(nostack)) };
        value
    }

    pub fn write8(self, register: u16, value: u8) {
        // SAFETY: as in `read8`. The card only writes to memory we gave it.
        unsafe { asm!("out dx, al", in("dx") self.0 + register, in("al") value, options(nostack)) };
    }

    pub fn write16(self, register: u16, value: u16) {
        // SAFETY: as in `write8`.
        unsafe { asm!("out dx, ax", in("dx") self.0 + register, in("ax") value, options(nostack)) };
    }

    pub fn read32(self, register: u16) -> u32 {
        let value: u32;
        // SAFETY: as in `read8`.
        unsafe {
            asm!("in eax, dx", in("dx") self.0 + register, out("eax") value, options(nostack))
        };
        value
    }

    pub fn write32(self, register: u16, value: u32) {
        // SAFETY: as in `write8`.
        unsafe {
            asm!("out dx, eax", in("dx") self.0 + register, in("eax") value, options(nostack))
        };
    }
}

/// A page that the card can read and write.
#[derive(Clone, Copy)]
pub struct Page {
    pub phys: u64,
    pub at: *mut u8,
}

impl Page {
    pub fn new() -> Result<Self> {
        let DmaPageInfo { phys_addr, user_va } = dma_page()?;
        Ok(Self {
            phys: phys_addr as u64,
            at: user_va as *mut u8,
        })
    }

    pub fn read32(&self, offset: usize) -> u32 {
        // SAFETY: inside our page; the card may change it at any time, hence volatile.
        unsafe { read_volatile(self.at.add(offset).cast::<u32>()) }
    }

    pub fn write32(&self, offset: usize, value: u32) {
        // SAFETY: as in `read32`.
        unsafe { write_volatile(self.at.add(offset).cast::<u32>(), value) }
    }

    pub fn read8(&self, offset: usize) -> u8 {
        // SAFETY: as in `read32`.
        unsafe { read_volatile(self.at.add(offset)) }
    }

    pub fn write8(&self, offset: usize, value: u8) {
        // SAFETY: as in `read32`.
        unsafe { write_volatile(self.at.add(offset), value) }
    }

    pub fn copy_in(&self, offset: usize, data: &[u8]) {
        for (i, byte) in data.iter().enumerate() {
            self.write8(offset + i, *byte);
        }
    }

    pub fn copy_out(&self, offset: usize, out: &mut [u8]) {
        for (i, byte) in out.iter_mut().enumerate() {
            *byte = self.read8(offset + i);
        }
    }
}

/// Pages that follow each other in physical memory. The kernel gives single pages, which are
/// usually in order, so this asks until enough are.
pub fn pages_in_a_row<const N: usize>() -> Result<[Page; N]> {
    const TRIES: usize = 64;
    let mut row = [Page::new()?; N];
    let mut count = 1;
    for _ in 0..TRIES {
        if count == N {
            return Ok(row);
        }
        let page = Page::new()?;
        if page.phys == row[count - 1].phys + 4096 {
            row[count] = page;
            count += 1;
        } else {
            row[0] = page;
            count = 1;
        }
    }
    if count == N {
        Ok(row)
    } else {
        Err(libdelta::delta_abi::errno::ENOMEM)
    }
}
