//! 32-bit `x86` 2-level 4 KiB paging (`CR3 -> PD -> PT`) with `W^X` and higher-half physmap.

use core::arch::asm;

use hal_core::mem::align_up;
use hal_core::{MemoryKind, MemoryRegion, PAGE_SIZE, PhysAddr, VirtAddr};

use crate::arch::MmuConfig;
use crate::mem::{DIRECT_MAP_BYTES, HIGHER_HALF_OFFSET, KernelLayout, phys_to_virt, pmm};
use crate::sync::IrqSpinLock;

const PDE_PRESENT: u32 = 1 << 0;
const PDE_WRITABLE: u32 = 1 << 1;

const PTE_PRESENT: u32 = 1 << 0;
const PTE_WRITABLE: u32 = 1 << 1;

const PTE_WRITE_THROUGH: u32 = 1 << 3;
const PTE_CACHE_DISABLE: u32 = 1 << 4;

/// Direct-mapped physical window, present at both `0..N` and `0xC000_0000..`.
const DIRECT_MAP_LIMIT: u64 = DIRECT_MAP_BYTES;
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
        pte.add(window.used).write_volatile(
            frame | PTE_PRESENT | PTE_WRITABLE | PTE_WRITE_THROUGH | PTE_CACHE_DISABLE,
        );
    }
    let virt = DEVICE_WINDOW + window.used * PAGE_SIZE;
    window.used += 1;
    Some(virt)
}

pub fn init(regions: &[MemoryRegion], layout: &KernelLayout) -> Option<MmuConfig> {
    let mut max_usable = 16 * 1024 * 1024u64;
    for r in regions {
        if r.kind == MemoryKind::UsableRam {
            max_usable = max_usable.max(r.end());
        }
    }
    let map_bytes = align_up(max_usable, SPAN_4M).min(DIRECT_MAP_LIMIT);
    let num_tables = (map_bytes / SPAN_4M) as usize;

    let pd_phys = pmm::alloc_zeroed_frame_below(DIRECT_MAP_LIMIT)?;
    // SAFETY: `pd_phys` was zeroed and resides in low identity-mapped RAM.
    let pd = unsafe { core::slice::from_raw_parts_mut(pd_phys.as_usize() as *mut u32, 1024) };

    let mut pages_mapped_4k = 0usize;

    for pd_idx in 0..num_tables {
        let pt_phys = pmm::alloc_zeroed_frame_below(DIRECT_MAP_LIMIT)?;
        // SAFETY: `pt_phys` was zeroed and resides in low identity-mapped RAM.
        let pt = unsafe { core::slice::from_raw_parts_mut(pt_phys.as_usize() as *mut u32, 1024) };

        for (pt_idx, pte) in pt.iter_mut().enumerate() {
            let addr = (pd_idx * 1024 + pt_idx) * PAGE_SIZE;
            let flags = if (layout.text_start..layout.text_end).contains(&addr)
                || (layout.rodata_start..layout.rodata_end).contains(&addr)
            {
                // Enforce W^X read-only protection on `.text` and `.rodata` (CR0.WP = 1).
                PTE_PRESENT
            } else {
                PTE_PRESENT | PTE_WRITABLE
            };
            *pte = (addr as u32) | flags;
            pages_mapped_4k += 1;
        }

        let pde_val = (pt_phys.as_u64() as u32) | PDE_PRESENT | PDE_WRITABLE;
        // Identity mapping (`0x0000_0000 + phys`) and higher-half alias (`0xC000_0000 + phys`).
        pd[pd_idx] = pde_val;
        pd[HIGHER_HALF_PD_BASE + pd_idx] = pde_val;
    }

    let device_table = pmm::alloc_zeroed_frame_below(DIRECT_MAP_LIMIT)?;
    pd[DEVICE_WINDOW >> 22] = device_table.as_u64() as u32 | PDE_PRESENT | PDE_WRITABLE;
    DEVICES.lock().table_phys = device_table.as_usize();

    let cr3_val = pd_phys.as_u64() as u32;
    // SAFETY: Page Directory `pd_phys` identity-maps all running kernel code, stack, VGA, and BIOS.
    unsafe {
        asm!(
            "mov cr3, {cr3}",
            "mov {tmp}, cr0",
            "or {tmp}, 0x80010000", // CR0.PG (bit 31) | CR0.WP (bit 16)
            "mov cr0, {tmp}",
            cr3 = in(reg) cr3_val,
            tmp = out(reg) _,
            options(nostack, preserves_flags)
        );
    }

    Some(MmuConfig {
        root_phys: pd_phys,
        pages_mapped_4k,
        blocks_mapped_2m: 0,
        nx_enabled: false,
    })
}

pub fn translate(root: PhysAddr, va: VirtAddr) -> Option<PhysAddr> {
    let v = va.as_usize();
    let pd_idx = v >> 22;
    let pt_idx = (v >> 12) & 0x3FF;
    let offset = (v & 0xFFF) as u64;

    // SAFETY: `root` points to a valid 4 KiB Page Directory below `DIRECT_MAP_LIMIT`.
    let pd = unsafe { core::slice::from_raw_parts(root.as_usize() as *const u32, 1024) };
    let pde = pd[pd_idx];
    if (pde & PDE_PRESENT) == 0 {
        return None;
    }

    let pt_addr = (pde & !0xFFF) as usize;
    // SAFETY: `pt_addr` points to a valid 4 KiB Page Table below `DIRECT_MAP_LIMIT`.
    let pt = unsafe { core::slice::from_raw_parts(pt_addr as *const u32, 1024) };
    let pte = pt[pt_idx];
    if (pte & PTE_PRESENT) == 0 {
        return None;
    }

    Some(PhysAddr(u64::from(pte & !0xFFF) + offset))
}
