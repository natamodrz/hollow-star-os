//! Disk image that the bootloader put into memory. Changes are lost at the next start.

use libdelta::Result;
use libdelta::delta_abi::SdMmioInfo;

use crate::SECTOR;

pub struct Disk {
    data: &'static mut [u8],
    pub sectors: u64,
}

impl Disk {
    /// # Safety
    ///
    /// `info` must describe memory that nobody else uses.
    pub unsafe fn new(info: &SdMmioInfo) -> Self {
        let sectors = info.irq_num as usize;
        let start = info.virt_base as *mut u8;
        Self {
            // SAFETY: guaranteed by the caller.
            data: unsafe { core::slice::from_raw_parts_mut(start, sectors * SECTOR) },
            sectors: sectors as u64,
        }
    }

    /// The sectors must exist.
    pub fn read(&mut self, lba: u64, data: &mut [u8]) -> Result<()> {
        let start = lba as usize * SECTOR;
        data.copy_from_slice(&self.data[start..start + data.len()]);
        Ok(())
    }

    /// The sectors must exist.
    pub fn write(&mut self, lba: u64, data: &[u8]) -> Result<()> {
        let start = lba as usize * SECTOR;
        self.data[start..start + data.len()].copy_from_slice(data);
        Ok(())
    }
}
