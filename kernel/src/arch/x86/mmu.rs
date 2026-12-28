//! 32-bit `x86` 2-level 4 KiB paging. The kernel image is part of the physmap at `0xC000_0000`.

use core::arch::asm;

use hal_core::mem::align_up;
use hal_core::{MemoryKind, MemoryRegion, PAGE_SIZE};

use crate::arch::MmuConfig;
use crate::arch::paging::{PRESENT, Space, WRITABLE};
use crate::mem::{DIRECT_MAP_BYTES, HIGHER_HALF_OFFSET, KernelLayout, phys_to_virt, pmm};
use crate::sync::IrqSpinLock;

pub type Entry = u32;
pub const LEVELS: usize = 2;
pub const INDEX_BITS: usize = 10;
pub const ADDR_MASK: Entry = !0xFFF;

const UNCACHED: u32 = (1 << 3) | (1 << 4); // write-through + cache disable

const SPAN_4M: u64 = 4 * 1024 * 1024;
const HIGHER_HALF_PD_BASE: usize = HIGHER_HALF_OFFSET >> 22; // 768

/// 4 MiB of kernel addresses right above the physmap, for device registers.
const DEVICE_WINDOW: usize = HIGHER_HALF_OFFSET + DIRECT_MAP_BYTES as usize;

struct DeviceWindow {
    /// Physical address of the window's page table, `0` before [`init`].
    table_phys: usize,
    used: usize,
}

static DEVICES: IrqSpinLock<DeviceWindow> = IrqSpinLock::new(DeviceWindow {
    table_phys: 0,
    used: 0,
});

/// Maps one page of device registers, uncached. Device memory usually lies above the physmap.
pub fn map_device_page(phys: u64) -> Option<usize> {
    let frame = u32::try_from(phys).ok()? & !0xFFF;
    let mut window = DEVICES.lock();
    if window.table_phys == 0 || window.used == 1024 {
        return None;
    }
    let pte = phys_to_virt(window.table_phys) as *mut u32;
    // SAFETY: `init` installed this page table, and the lock gives exclusive access to it. The
    // entry was not present, so no TLB holds it.
    unsafe {
        pte.add(window.used)
            .write_volatile(frame | PRESENT | WRITABLE | UNCACHED);
    }
    let virt = DEVICE_WINDOW + window.used * PAGE_SIZE;
    window.used += 1;
    Some(virt)
}

/// Maps all memory that the kernel uses at kernel addresses, while the boot page tables are active.
/// They start with only 16 MiB, because more would hide firmware tables. Call after reading those.
pub fn extend_boot_tables() {
    const LARGE_PAGE: u32 = 1 << 7;
    unsafe extern "C" {
        static mut boot_tables: [u32; 1024];
    }
    let tables = (&raw mut boot_tables).cast::<u32>();
    for i in 0..(DIRECT_MAP_BYTES / SPAN_4M) as usize {
        let entry = (i as u32) << 22 | PRESENT | WRITABLE | LARGE_PAGE;
        // SAFETY: the index is below 1024. Only the boot CPU runs, and it uses just the kernel
        // part of this range, which does not change.
        unsafe { tables.add(HIGHER_HALF_PD_BASE + i).write_volatile(entry) };
    }
    // SAFETY: loading the same page directory again only drops old translations.
    unsafe {
        asm!("mov {0}, cr3", "mov cr3, {0}", out(reg) _, options(nostack, preserves_flags));
    }
}

pub fn init(regions: &[MemoryRegion], layout: &KernelLayout) -> Option<MmuConfig> {
    let mut max_usable = 16 * 1024 * 1024u64;
    for r in regions {
        if r.kind == MemoryKind::UsableRam {
            max_usable = max_usable.max(r.end());
        }
    }
    let map_bytes = align_up(max_usable, SPAN_4M).min(DIRECT_MAP_BYTES);
    let num_tables = (map_bytes / SPAN_4M) as usize;

    let pd_phys = pmm::alloc_zeroed_frame()?;
    // SAFETY: `pd_phys` is a fresh zeroed frame mapped by the boot page tables.
    let pd = unsafe { &mut *(phys_to_virt(pd_phys.as_usize()) as *mut [u32; 1024]) };

    let mut pages_mapped_4k = 0usize;

    for pd_idx in 0..num_tables {
        let pt_phys = pmm::alloc_zeroed_frame()?;
        // SAFETY: as above.
        let pt = unsafe { &mut *(phys_to_virt(pt_phys.as_usize()) as *mut [u32; 1024]) };

        for (pt_idx, pte) in pt.iter_mut().enumerate() {
            let addr = (pd_idx * 1024 + pt_idx) * PAGE_SIZE;
            let flags = if (layout.text_start..layout.text_end).contains(&addr)
                || (layout.rodata_start..layout.rodata_end).contains(&addr)
            {
                // Enforce W^X read-only protection on `.text` and `.rodata` (CR0.WP = 1).
                PRESENT
            } else {
                PRESENT | WRITABLE
            };
            *pte = (addr as u32) | flags;
            pages_mapped_4k += 1;
        }

        pd[HIGHER_HALF_PD_BASE + pd_idx] = pt_phys.as_u64() as u32 | PRESENT | WRITABLE;
    }

    let device_table = pmm::alloc_zeroed_frame()?;
    pd[DEVICE_WINDOW >> 22] = device_table.as_u64() as u32 | PRESENT | WRITABLE;
    DEVICES.lock().table_phys = device_table.as_usize();

    Space::set_kernel(pd_phys);
    // SAFETY: the new tables map the running code and stack where the boot tables did.
    unsafe { Space::kernel().activate() };

    Some(MmuConfig {
        root_phys: pd_phys,
        pages_mapped_4k,
        blocks_mapped_2m: 0,
        nx_enabled: false,
    })
}

/// Programs on 32-bit computers ask the kernel.
pub const CLOCK_ADDRESS: Option<usize> = None;

pub fn show_uptime(_ms: u64) {}

/// `x86` without PAE has no NX bit.
pub const fn no_execute() -> Entry {
    0
}

pub fn flush_page(va: usize) {
    // SAFETY: dropping a TLB entry has no other effect.
    unsafe { asm!("invlpg [{}]", in(reg) va, options(nostack, preserves_flags)) };
}

/// # Safety
///
/// `root` must be a page directory that maps the kernel.
pub unsafe fn load_root(root: usize) {
    // SAFETY: guaranteed by the caller.
    unsafe { asm!("mov cr3, {}", in(reg) root, options(nostack, preserves_flags)) };
}

/// Maps pixels for the panic handler, on the calling CPU only. Such memory is larger than the
/// device window, so this uses the 4 MiB pages after it. `slot`: which 16 MiB of them.
pub fn map_screen(phys: u64, bytes: usize, slot: usize) -> Option<usize> {
    const LARGE_PAGE: u32 = 1 << 7;
    const PAGES: usize = 4;
    let first = u32::try_from(phys).ok()? & !(SPAN_4M as u32 - 1);
    let inside = (phys - u64::from(first)) as usize;
    let count = (inside + bytes).div_ceil(SPAN_4M as usize);
    let index = (DEVICE_WINDOW >> 22) + 1 + slot * PAGES;
    if count > PAGES || Space::kernel().as_raw() == 0 {
        return None;
    }
    let directory = phys_to_virt(Space::kernel().as_raw()) as *mut u32;
    for i in 0..count {
        let page = first.checked_add((i * SPAN_4M as usize) as u32)?;
        // SAFETY: nothing else uses these entries of the kernel's page directory.
        unsafe {
            directory
                .add(index + i)
                .write_volatile(page | PRESENT | WRITABLE | LARGE_PAGE | UNCACHED);
        }
    }
    // SAFETY: all spaces share the kernel half, where the code and the stack are, and the panic
    // handler never returns to the space before.
    unsafe { Space::kernel().activate() };
    Some((index << 22) + inside)
}
