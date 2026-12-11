//! Kernel physical/linker memory layout and 4 KiB PMM.

pub mod pmm;

#[cfg(target_arch = "x86")]
pub const HIGHER_HALF_OFFSET: usize = 0xC000_0000;
#[cfg(not(target_arch = "x86"))]
pub const HIGHER_HALF_OFFSET: usize = 0xFFFF_8000_0000_0000;

/// Distance between the kernel image's addresses and where it is loaded. Must match `build.rs`.
#[cfg(target_arch = "x86")]
const KERNEL_BASE: usize = HIGHER_HALF_OFFSET;
#[cfg(not(target_arch = "x86"))]
const KERNEL_BASE: usize = 0xFFFF_FFFF_8000_0000;

/// RAM reachable through the higher-half physmap.
#[cfg(target_arch = "x86")]
pub const DIRECT_MAP_BYTES: u64 = 768 * 1024 * 1024;

/// What the boot page tables of `x86_64` map; `arch::x86_64::mmu` widens it to all RAM.
#[cfg(not(target_arch = "x86"))]
static DIRECT_MAP: core::sync::atomic::AtomicU64 =
    core::sync::atomic::AtomicU64::new(4 * 1024 * 1024 * 1024);

/// Physical memory below this address is reachable with [`phys_to_virt`].
#[cfg(target_arch = "x86")]
pub fn direct_map_bytes() -> u64 {
    DIRECT_MAP_BYTES
}

/// Physical memory below this address is reachable with [`phys_to_virt`].
#[cfg(not(target_arch = "x86"))]
pub fn direct_map_bytes() -> u64 {
    DIRECT_MAP.load(core::sync::atomic::Ordering::Relaxed)
}

/// Called once the physmap covers `bytes`.
#[cfg(not(target_arch = "x86"))]
pub fn set_direct_map_bytes(bytes: u64) {
    DIRECT_MAP.store(bytes, core::sync::atomic::Ordering::Relaxed);
}

/// Kernel address of physical memory below [`direct_map_bytes`].
pub const fn phys_to_virt(phys: usize) -> usize {
    HIGHER_HALF_OFFSET + phys
}

unsafe extern "C" {
    static __kernel_start: u8;
    static __text_start: u8;
    static __text_end: u8;
    static __rodata_start: u8;
    static __rodata_end: u8;
    static __rw_start: u8;
    static __bss_start: u8;
    static __bss_end: u8;
    static __stack_bottom: u8;
    static __stack_top: u8;
    static __kernel_end: u8;
}

/// Physical addresses of the kernel image.
#[derive(Debug, Clone, Copy)]
pub struct KernelLayout {
    pub kernel_start: usize,
    pub text_start: usize,
    pub text_end: usize,
    pub rodata_start: usize,
    pub rodata_end: usize,
    pub rw_start: usize,
    pub bss_start: usize,
    pub bss_end: usize,
    pub stack_bottom: usize,
    pub stack_top: usize,
    pub kernel_end: usize,
}

impl KernelLayout {
    pub fn from_linker() -> Self {
        let phys = |symbol: *const u8| symbol as usize - KERNEL_BASE;
        Self {
            kernel_start: phys(&raw const __kernel_start),
            text_start: phys(&raw const __text_start),
            text_end: phys(&raw const __text_end),
            rodata_start: phys(&raw const __rodata_start),
            rodata_end: phys(&raw const __rodata_end),
            rw_start: phys(&raw const __rw_start),
            bss_start: phys(&raw const __bss_start),
            bss_end: phys(&raw const __bss_end),
            stack_bottom: phys(&raw const __stack_bottom),
            stack_top: phys(&raw const __stack_top),
            kernel_end: phys(&raw const __kernel_end),
        }
    }
}
