//! 64-bit `x86_64` 4-level paging: physmap in the middle of the address space, kernel image in the
//! last 2 GiB.

use core::arch::asm;
use core::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use hal_core::{MemoryKind, MemoryRegion, PAGE_SIZE, PhysAddr};

use crate::arch::MmuConfig;
use crate::arch::paging::{PRESENT, Space, USER, WRITABLE};
use crate::mem::{KernelLayout, phys_to_virt, pmm};

pub type Entry = u64;
pub const LEVELS: usize = 4;
pub const INDEX_BITS: usize = 9;
pub const ADDR_MASK: Entry = 0x000F_FFFF_FFFF_F000;

const PTE_UNCACHED: u64 = (1 << 3) | (1 << 4); // write-through + cache disable
const PTE_HUGE: u64 = 1 << 7;
const PTE_NX: u64 = 1 << 63;

const PAGE_2M: u64 = 2 * 1024 * 1024;
const PAGE_1G: u64 = 1024 * 1024 * 1024;
const DIRECT_MAP_4G: u64 = 4 * 1024 * 1024 * 1024;

const IA32_EFER_MSR: u32 = 0xC000_0080;
const EFER_NXE: u64 = 1 << 11;

/// Top-level entry of the kernel half with nothing but the page of [`CLOCK_ADDRESS`].
const CLOCK_ENTRY: usize = 510;
/// Where every program can read the uptime in milliseconds, but not change it.
pub const CLOCK_ADDRESS: Option<usize> = Some(0xFFFF << 48 | CLOCK_ENTRY << 39);
/// The same page for the kernel, `0` before [`init`].
static CLOCK_PAGE: AtomicUsize = AtomicUsize::new(0);

/// `PTE_NX`, or `0` on CPUs without it.
static NO_EXECUTE: AtomicU64 = AtomicU64::new(0);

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

/// Kernel address of device registers at `phys`. The physmap already covers the low 4 GiB (and
/// all RAM above) and maps everything without RAM as uncached.
pub fn map_device_page(phys: u64) -> Option<usize> {
    (phys < crate::mem::direct_map_bytes()).then(|| phys_to_virt(phys as usize))
}

pub fn init(regions: &[MemoryRegion], layout: &KernelLayout) -> Option<MmuConfig> {
    let nx = enable_nxe();
    NO_EXECUTE.store(nx, Ordering::Relaxed);
    let new_table = || {
        let frame = pmm::alloc_zeroed_frame()?;
        // SAFETY: a fresh zeroed frame, mapped by the boot page tables.
        Some((frame, unsafe {
            &mut *(phys_to_virt(frame.as_usize()) as *mut [u64; 512])
        }))
    };
    let link = |frame: PhysAddr| frame.as_u64() | PRESENT | WRITABLE;

    // The physmap covers at least the low 4 GiB (devices) and all RAM the allocator can track.
    let top = regions
        .iter()
        .filter(|r| r.kind == MemoryKind::UsableRam)
        .map(|r| r.end())
        .max()
        .unwrap_or(0)
        .min(pmm::MAX_PHYS_BYTES);
    let gigabytes = top.div_ceil(PAGE_1G).max(DIRECT_MAP_4G / PAGE_1G) as usize;

    let (root, pml4) = new_table()?;
    let (pdpt_phys, pdpt) = new_table()?;
    pml4[256] = link(pdpt_phys);
    for (gb, pdpt_entry) in pdpt.iter_mut().take(gigabytes).enumerate() {
        let (pd_phys, pd) = new_table()?;
        *pdpt_entry = link(pd_phys);
        for (i, entry) in pd.iter_mut().enumerate() {
            let start = (gb * 512 + i) as u64 * PAGE_2M;
            let has_ram = regions.iter().any(|r| {
                r.kind == MemoryKind::UsableRam
                    && r.base.as_u64() < start + PAGE_2M
                    && r.end() > start
            });
            let cache = if has_ram { 0 } else { PTE_UNCACHED };
            *entry = start | PRESENT | WRITABLE | PTE_HUGE | cache | nx;
        }
    }

    let (pdpt_phys, pdpt) = new_table()?;
    let (pd_phys, pd) = new_table()?;
    pml4[511] = link(pdpt_phys);
    pdpt[510] = link(pd_phys);
    let mut pages_mapped_4k = 0;
    for phys in (layout.kernel_start..layout.kernel_end).step_by(PAGE_SIZE) {
        let entry = &mut pd[phys >> 21];
        if *entry == 0 {
            *entry = link(new_table()?.0);
        }
        let flags = if (layout.text_start..layout.text_end).contains(&phys) {
            0
        } else if (layout.rodata_start..layout.rodata_end).contains(&phys) {
            nx
        } else {
            WRITABLE | nx
        };
        let table = phys_to_virt((*entry & ADDR_MASK) as usize) as *mut u64;
        // SAFETY: `table` was allocated above and the index is below 512.
        unsafe { *table.add((phys >> 12) & 511) = phys as u64 | PRESENT | flags };
        pages_mapped_4k += 1;
    }

    let (clock, _) = new_table()?;
    let mut entry = clock.as_u64() | PRESENT | USER | nx;
    for _ in 1..LEVELS {
        let (phys, table) = new_table()?;
        table[0] = entry;
        entry = phys.as_u64() | PRESENT | USER;
    }
    pml4[CLOCK_ENTRY] = entry;

    Space::set_kernel(root);
    // SAFETY: the new tables map the running code and stack where the boot tables did.
    unsafe { Space::kernel().activate() };
    crate::mem::set_direct_map_bytes(gigabytes as u64 * PAGE_1G);
    CLOCK_PAGE.store(phys_to_virt(clock.as_usize()), Ordering::Release);

    Some(MmuConfig {
        root_phys: root,
        pages_mapped_4k,
        blocks_mapped_2m: gigabytes * 512,
        nx_enabled: nx != 0,
    })
}

/// Called with every tick, for [`CLOCK_ADDRESS`].
pub fn show_uptime(ms: u64) {
    let page = CLOCK_PAGE.load(Ordering::Acquire) as *const AtomicU64;
    // SAFETY: `init` has set it to a zeroed frame in the physmap that is never freed. Programs only
    // read it.
    if let Some(uptime) = unsafe { page.as_ref() } {
        uptime.store(ms, Ordering::Release);
    }
}

pub fn no_execute() -> Entry {
    NO_EXECUTE.load(Ordering::Relaxed)
}

pub fn flush_page(va: usize) {
    // SAFETY: dropping a TLB entry has no other effect.
    unsafe { asm!("invlpg [{}]", in(reg) va, options(nostack, preserves_flags)) };
}

/// # Safety
///
/// `root` must be a PML4 that maps the kernel.
pub unsafe fn load_root(root: usize) {
    // SAFETY: guaranteed by the caller.
    unsafe { asm!("mov cr3, {}", in(reg) root, options(nostack, preserves_flags)) };
}

/// Maps pixels for the panic handler. The physmap covers them already.
pub fn map_screen(phys: u64, bytes: usize, _slot: usize) -> Option<usize> {
    let end = phys.checked_add(bytes as u64)?;
    (end <= crate::mem::direct_map_bytes()).then(|| phys_to_virt(phys as usize))
}
