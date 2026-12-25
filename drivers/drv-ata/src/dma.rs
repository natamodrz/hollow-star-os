//! Bus master DMA of IDE controllers: the controller moves the data itself, through a buffer of ours.

use core::arch::asm;
use core::ptr::{copy_nonoverlapping, write_volatile};
use core::sync::atomic::{Ordering, compiler_fence};

use libdelta::delta_abi::DmaPageInfo;
use libdelta::{Result, dma_page};

use crate::{MAX_SECTORS, SECTOR};

const PAGE: usize = 4096;
const BUFFER_PAGES: usize = (MAX_SECTORS * SECTOR).div_ceil(PAGE);

const COMMAND: u16 = 0;
const STATUS: u16 = 2;
const TABLE: u16 = 4;

const START: u8 = 1 << 0;
const TO_MEMORY: u8 = 1 << 3;
const FAILED: u8 = 1 << 1;
const INTERRUPT: u8 = 1 << 2;
/// Last entry of the table.
const LAST: u32 = 1 << 31;

/// One channel. Both of its disks use the same buffer, one after the other.
#[derive(Clone, Copy)]
pub struct Dma {
    port: u16,
    table: DmaPageInfo,
    buffer: [DmaPageInfo; BUFFER_PAGES],
}

impl Dma {
    /// `port` is the first of its registers.
    pub fn new(port: u16) -> Result<Self> {
        let mut buffer = [DmaPageInfo {
            phys_addr: 0,
            user_va: 0,
        }; BUFFER_PAGES];
        let table = dma_page()?;
        for page in &mut buffer {
            *page = dma_page()?;
        }
        Ok(Self {
            port,
            table,
            buffer,
        })
    }

    fn write(&self, register: u16, value: u8) {
        // SAFETY: the kernel granted these ports, and the table names only pages of our own.
        unsafe {
            asm!("out dx, al", in("dx") self.port + register, in("al") value, options(nostack))
        };
    }

    fn status(&self) -> u8 {
        let value;
        // SAFETY: as in `write`; reading does not change memory.
        unsafe {
            asm!("in al, dx", in("dx") self.port + STATUS, out("al") value, options(nostack))
        };
        value
    }

    /// Prepares a transfer of `bytes` bytes, before the disk gets its command.
    pub fn prepare(&self, bytes: usize, to_memory: bool) {
        let pages = bytes.div_ceil(PAGE);
        for (index, page) in self.buffer.iter().take(pages).enumerate() {
            let length = (bytes - index * PAGE).min(PAGE) as u32;
            let last = if index + 1 == pages { LAST } else { 0 };
            let entry = (self.table.user_va + index * 8) as *mut u32;
            // SAFETY: the table has room for 512 entries, and no transfer uses it now.
            unsafe {
                write_volatile(entry, page.phys_addr as u32);
                write_volatile(entry.add(1), length | last);
            }
        }
        // The table and the data must be in memory now.
        compiler_fence(Ordering::SeqCst);
        let table = self.table.phys_addr as u32;
        // SAFETY: as in `write`.
        unsafe {
            asm!("out dx, eax", in("dx") self.port + TABLE, in("eax") table, options(nostack))
        };
        self.write(COMMAND, if to_memory { TO_MEMORY } else { 0 });
        // Ones delete the events of the transfer before.
        self.write(STATUS, self.status() | FAILED | INTERRUPT);
    }

    pub fn start(&self, to_memory: bool) {
        self.write(COMMAND, START | if to_memory { TO_MEMORY } else { 0 });
    }

    /// Whether the disk has finished its command, or failed.
    pub fn finished(&self) -> bool {
        self.status() & (INTERRUPT | FAILED) != 0
    }

    /// Ends the transfer and returns whether it worked.
    pub fn stop(&self) -> bool {
        let status = self.status();
        self.write(COMMAND, 0);
        self.write(STATUS, status | FAILED | INTERRUPT);
        // The data is valid from now on.
        compiler_fence(Ordering::SeqCst);
        status & FAILED == 0
    }

    pub fn take(&self, data: &mut [u8]) {
        for (part, page) in data.chunks_mut(PAGE).zip(&self.buffer) {
            // SAFETY: the page is ours and no transfer is running.
            unsafe {
                copy_nonoverlapping(page.user_va as *const u8, part.as_mut_ptr(), part.len())
            };
        }
    }

    pub fn put(&self, data: &[u8]) {
        for (part, page) in data.chunks(PAGE).zip(&self.buffer) {
            // SAFETY: as in `take`.
            unsafe { copy_nonoverlapping(part.as_ptr(), page.user_va as *mut u8, part.len()) };
        }
    }
}
