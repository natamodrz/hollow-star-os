//! 64-bit `x86_64` 4-level `PML4` paging with `W^X`, `NX`/`XD`, and higher-half physmap.

use core::arch::asm;

use hal_core::{MemoryKind, MemoryRegion, PAGE_SIZE, PhysAddr, VirtAddr};

use crate::arch::MmuConfig;
use crate::mem::{KernelLayout, phys_to_virt, pmm};

const PTE_PRESENT: u64 = 1 << 0;
const PTE_WRITABLE: u64 = 1 << 1;
const PTE_UNCACHED: u64 = (1 << 3) | (1 << 4); // write-through + cache disable
const PTE_HUGE: u64 = 1 << 7;
const PTE_NX: u64 = 1 << 63;

const PHYS_ADDR_MASK: u64 = 0x000F_FFFF_FFFF_F000;
const HUGE_2M_MASK: u64 = 0x000F_FFFF_FFE0_0000;
const PAGE_2M: u64 = 2 * 1024 * 1024;
const DIRECT_MAP_4G: u64 = 4 * 1024 * 1024 * 1024;

const IA32_EFER_MSR: u32 = 0xC000_0080;
const EFER_NXE: u64 = 1 << 11;

fn cpu_supports_nx() -> bool {
    let max_ext: u32;
    // SAFETY: Querying CPUID extended leaf max and feature EDX bit 20 (NX).
    unsafe {
        asm!(
            "mov {t}, rbx",
            "cpuid",
            "mov rbx, {t}",
            t = out(reg) _,
            inout("eax") 0x8000_0000u32 => max_ext,
            out("ecx") _,
            out("edx") _,
            options(nomem, nostack)
        );
    }
    if max_ext < 0x8000_0001 {
        return false;
    }
    let edx: u32;
    // SAFETY: Leaf `0x8000_0001` is supported (`max_ext >= 0x8000_0001`).
    unsafe {
        asm!(
            "mov {t}, rbx",
            "cpuid",
            "mov rbx, {t}",
            t = out(reg) _,
            inout("eax") 0x8000_0001u32 => _,
            out("ecx") _,
            out("edx") edx,
            options(nomem, nostack)
        );
    }
    (edx & (1 << 20)) != 0
}

fn enable_nxe() -> u64 {
    if !cpu_supports_nx() {
        return 0;
    }
    // SAFETY: CPUID confirmed `NX` support; setting `IA32_EFER.NXE` bit 11.
    unsafe {
        let mut lo: u32;
        let mut hi: u32;
        asm!(
            "rdmsr",
            in("ecx") IA32_EFER_MSR,
            out("eax") lo,
            out("edx") hi,
            options(nomem, nostack, preserves_flags)
        );
        let efer = (u64::from(hi) << 32) | u64::from(lo) | EFER_NXE;
        lo = efer as u32;
        hi = (efer >> 32) as u32;
        asm!(
            "wrmsr",
            in("ecx") IA32_EFER_MSR,
            in("eax") lo,
            in("edx") hi,
            options(nomem, nostack, preserves_flags)
        );
    }
    PTE_NX
}

/// Kernel address of device registers at `phys`. The physmap already covers the low 4 GiB and
/// maps everything without RAM as uncached.
pub fn map_device_page(phys: u64) -> Option<usize> {
    (phys < DIRECT_MAP_4G).then(|| phys_to_virt(phys as usize))
}

pub fn init(regions: &[MemoryRegion], layout: &KernelLayout) -> Option<MmuConfig> {
    let nx_bit = enable_nxe();
    let pml4_phys = pmm::alloc_zeroed_frame_below(DIRECT_MAP_4G)?;
    let pdpt_low_phys = pmm::alloc_zeroed_frame_below(DIRECT_MAP_4G)?;
    let pdpt_hh_phys = pmm::alloc_zeroed_frame_below(DIRECT_MAP_4G)?;

    // SAFETY: Page table frames were just zeroed in low identity-mapped RAM (`< 4 GiB`).
    let (pml4, pdpt_low, pdpt_hh) = unsafe {
        (
            core::slice::from_raw_parts_mut(pml4_phys.as_usize() as *mut u64, 512),
            core::slice::from_raw_parts_mut(pdpt_low_phys.as_usize() as *mut u64, 512),
            core::slice::from_raw_parts_mut(pdpt_hh_phys.as_usize() as *mut u64, 512),
        )
    };

    pml4[0] = pdpt_low_phys.as_u64() | PTE_PRESENT | PTE_WRITABLE;
    pml4[256] = pdpt_hh_phys.as_u64() | PTE_PRESENT | PTE_WRITABLE;

    let mut pages_mapped_4k = 0usize;
    let mut blocks_mapped_2m = 0usize;

    for gb in 0..4usize {
        let low_pd_phys = pmm::alloc_zeroed_frame_below(DIRECT_MAP_4G)?;
        let hh_pd_phys = pmm::alloc_zeroed_frame_below(DIRECT_MAP_4G)?;
        pdpt_low[gb] = low_pd_phys.as_u64() | PTE_PRESENT | PTE_WRITABLE;
        pdpt_hh[gb] = hh_pd_phys.as_u64() | PTE_PRESENT | PTE_WRITABLE;

        // SAFETY: `low_pd_phys` and `hh_pd_phys` are valid zeroed 4 KiB page directories.
        let (low_pd, hh_pd) = unsafe {
            (
                core::slice::from_raw_parts_mut(low_pd_phys.as_usize() as *mut u64, 512),
                core::slice::from_raw_parts_mut(hh_pd_phys.as_usize() as *mut u64, 512),
            )
        };

        for idx in 0..512usize {
            let phys_base = ((gb as u64) * 512 + idx as u64) * PAGE_2M;
            let phys_end = phys_base + PAGE_2M;

            let has_ram = regions.iter().any(|r| {
                r.kind == MemoryKind::UsableRam && r.base.as_u64() < phys_end && r.end() > phys_base
            });
            let cache = if has_ram { 0 } else { PTE_UNCACHED };

            // Higher-half direct physmap (`0xFFFF_8000_0000_0000 + phys`) mapped with 2 MiB NX blocks.
            hh_pd[idx] = phys_base | PTE_PRESENT | PTE_WRITABLE | PTE_HUGE | cache | nx_bit;
            blocks_mapped_2m += 1;

            let overlaps_kernel =
                phys_end > (layout.kernel_start as u64) && phys_base < (layout.kernel_end as u64);
            if overlaps_kernel {
                let pt_phys = pmm::alloc_zeroed_frame_below(DIRECT_MAP_4G)?;
                // SAFETY: `pt_phys` is a valid zeroed 4 KiB page table.
                let pt =
                    unsafe { core::slice::from_raw_parts_mut(pt_phys.as_usize() as *mut u64, 512) };
                for (pt_i, pte) in pt.iter_mut().enumerate() {
                    let paddr = (phys_base as usize) + pt_i * PAGE_SIZE;
                    let flags = if (layout.text_start..layout.text_end).contains(&paddr) {
                        PTE_PRESENT
                    } else if (layout.rodata_start..layout.rodata_end).contains(&paddr) {
                        PTE_PRESENT | nx_bit
                    } else {
                        PTE_PRESENT | PTE_WRITABLE | nx_bit
                    };
                    *pte = (paddr as u64) | flags;
                    pages_mapped_4k += 1;
                }
                low_pd[idx] = pt_phys.as_u64() | PTE_PRESENT | PTE_WRITABLE;
            } else {
                low_pd[idx] = phys_base | PTE_PRESENT | PTE_WRITABLE | PTE_HUGE | cache | nx_bit;
                blocks_mapped_2m += 1;
            }
        }
    }

    let cr3_val = pml4_phys.as_u64();
    // SAFETY: `pml4_phys` identity-maps all executing kernel code/stack/MMIO and higher-half physmap.
    unsafe {
        asm!(
            "mov cr3, {cr3}",
            cr3 = in(reg) cr3_val,
            options(nostack, preserves_flags)
        );
    }

    Some(MmuConfig {
        root_phys: pml4_phys,
        pages_mapped_4k,
        blocks_mapped_2m,
        nx_enabled: nx_bit != 0,
    })
}

pub fn translate(root: PhysAddr, va: VirtAddr) -> Option<PhysAddr> {
    let v = va.as_usize() as u64;
    let pml4_idx = ((v >> 39) & 0x1FF) as usize;
    let pdpt_idx = ((v >> 30) & 0x1FF) as usize;
    let pd_idx = ((v >> 21) & 0x1FF) as usize;
    let pt_idx = ((v >> 12) & 0x1FF) as usize;

    // SAFETY: `root` and child tables reside in `< 4 GiB` identity-mapped RAM.
    let pml4 = unsafe { core::slice::from_raw_parts(root.as_usize() as *const u64, 512) };
    let e4 = pml4[pml4_idx];
    if (e4 & PTE_PRESENT) == 0 {
        return None;
    }

    let pdpt =
        unsafe { core::slice::from_raw_parts((e4 & PHYS_ADDR_MASK) as usize as *const u64, 512) };
    let e3 = pdpt[pdpt_idx];
    if (e3 & PTE_PRESENT) == 0 {
        return None;
    }

    let pd =
        unsafe { core::slice::from_raw_parts((e3 & PHYS_ADDR_MASK) as usize as *const u64, 512) };
    let e2 = pd[pd_idx];
    if (e2 & PTE_PRESENT) == 0 {
        return None;
    }
    if (e2 & PTE_HUGE) != 0 {
        return Some(PhysAddr((e2 & HUGE_2M_MASK) + (v & 0x1F_FFFF)));
    }

    let pt =
        unsafe { core::slice::from_raw_parts((e2 & PHYS_ADDR_MASK) as usize as *const u64, 512) };
    let e1 = pt[pt_idx];
    if (e1 & PTE_PRESENT) == 0 {
        return None;
    }
    Some(PhysAddr((e1 & PHYS_ADDR_MASK) + (v & 0xFFF)))
}
