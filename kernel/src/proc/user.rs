//! Copies between kernel and program memory. Every page is checked first, so a bad pointer gives
//! an error instead of a fault. A page that is not in memory comes first, unless interrupts are off:
//! then it is an error too, because nothing can be waited for.

use core::mem::{MaybeUninit, size_of};

use delta_abi::{
    ControllerInfo, DmaPageInfo, IpcMessage, PciRequest, ScreenInfo, SdMmioInfo, SysCaps,
    UartMmioInfo, errno,
};
use hal_core::PAGE_SIZE;

use crate::arch;
use crate::arch::paging::Space;
use crate::mem::phys_to_virt;
use crate::swap;

/// Plain data exchanged with programs.
///
/// # Safety
///
/// Every bit pattern must be valid, and there must be no padding.
pub unsafe trait Plain: Copy {}

// SAFETY: integers and integer arrays only; `delta-abi` checks the layout at compile time.
unsafe impl Plain for IpcMessage {}
// SAFETY: as above.
unsafe impl Plain for SysCaps {}
// SAFETY: as above.
unsafe impl Plain for UartMmioInfo {}
// SAFETY: as above.
unsafe impl Plain for SdMmioInfo {}
// SAFETY: as above.
unsafe impl Plain for ScreenInfo {}
// SAFETY: as above.
unsafe impl Plain for DmaPageInfo {}
// SAFETY: as above.
unsafe impl Plain for ControllerInfo {}
// SAFETY: four u32 and two u64 fields, no padding, every bit pattern valid.
unsafe impl Plain for PciRequest {}
// SAFETY: an integer.
unsafe impl Plain for usize {}
// SAFETY: an integer.
unsafe impl Plain for u32 {}
// SAFETY: an array of integers has no padding, and every bit pattern is valid.
unsafe impl Plain for [u64; 8] {}
// SAFETY: an array of integers has no padding, and every bit pattern is valid.
unsafe impl Plain for [u64; 3] {}
// SAFETY: an array of integers has no padding, and every bit pattern is valid.
unsafe impl Plain for [u32; 2] {}
// SAFETY: an array of integers has no padding, and every bit pattern is valid.
unsafe impl Plain for [u8; 2] {}
// SAFETY: an array of integers has no padding, and every bit pattern is valid.
unsafe impl Plain for [u8; delta_abi::APP_NAME] {}
// SAFETY: an array of integers has no padding, and every bit pattern is valid.
unsafe impl Plain for [u32; 6] {}
// SAFETY: plain integers and bytes, with explicit padding.
unsafe impl Plain for delta_abi::ProcessInfo {}
// SAFETY: plain integers and bytes, with explicit padding (72 bytes, no gaps).
unsafe impl Plain for delta_abi::ProcessStatus {}
// SAFETY: an array of integers has no padding, and every bit pattern is valid.
unsafe impl Plain for [u32; 4] {}
// SAFETY: plain integers with explicit padding (40 bytes, no gaps).
unsafe impl Plain for delta_abi::PciDeviceInfo {}
// SAFETY: integers only, the padding is a field.
unsafe impl Plain for delta_abi::signal::Frame {}
// SAFETY: integers only, without gaps (24 bytes).
unsafe impl Plain for delta_abi::KernelRequest {}
// SAFETY: six addresses and lengths, every bit pattern is valid.
unsafe impl Plain for delta_abi::SpawnRequest {}

pub fn read(space: Space, from: usize, to: &mut [u8]) -> Result<(), isize> {
    let target = to.as_mut_ptr();
    each_page(space, from, to.len(), false, |page, done, len| {
        // SAFETY: `each_page` checked the source and keeps `done + len` within the buffer.
        unsafe { core::ptr::copy_nonoverlapping(page, target.add(done), len) };
    })
}

pub fn write(space: Space, to: usize, from: &[u8]) -> Result<(), isize> {
    each_page(space, to, from.len(), true, |page, done, len| {
        // SAFETY: `each_page` checked the target and keeps `done + len` within the buffer.
        unsafe { core::ptr::copy_nonoverlapping(from.as_ptr().add(done), page, len) };
    })
}

pub fn read_value<T: Plain>(space: Space, from: usize) -> Result<T, isize> {
    let mut value = MaybeUninit::<T>::zeroed();
    // SAFETY: the zeroed value is `size_of::<T>()` initialized bytes.
    let bytes =
        unsafe { core::slice::from_raw_parts_mut(value.as_mut_ptr().cast(), size_of::<T>()) };
    read(space, from, bytes)?;
    // SAFETY: `Plain` accepts every bit pattern.
    Ok(unsafe { value.assume_init() })
}

pub fn write_value<T: Plain>(space: Space, to: usize, value: &T) -> Result<(), isize> {
    // SAFETY: `Plain` types have no padding, so all bytes are initialized.
    let bytes = unsafe { core::slice::from_raw_parts((&raw const *value).cast(), size_of::<T>()) };
    write(space, to, bytes)
}

/// Calls `copy(kernel address, bytes done, length)` for each page in the range.
fn each_page(
    space: Space,
    start: usize,
    len: usize,
    write: bool,
    mut copy: impl FnMut(*mut u8, usize, usize),
) -> Result<(), isize> {
    let mut done = 0;
    while done < len {
        let va = start.checked_add(done).ok_or(errno::EFAULT)?;
        let chunk = (PAGE_SIZE - va % PAGE_SIZE).min(len - done);
        // The page could go to the swap file when this thread is not running, so nothing interrupts
        // it between the look and the copy.
        let flags = arch::save_flags_disable_irqs();
        let phys = space.translate(va, write);
        if let Some(phys) = phys {
            copy(phys_to_virt(phys.as_usize()) as *mut u8, done, chunk);
            done += chunk;
        }
        arch::restore_flags(flags);
        if phys.is_none() {
            if !arch::irqs_were_on(flags) {
                return Err(errno::EFAULT);
            }
            swap::bring(space, va, write).map_err(|_| errno::EFAULT)?;
        }
    }
    Ok(())
}
