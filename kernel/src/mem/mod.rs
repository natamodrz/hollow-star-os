//! Kernel physical/linker memory layout and 4 KiB PMM.

pub mod pmm;

#[cfg(target_arch = "x86")]
pub const HIGHER_HALF_OFFSET: usize = 0xC000_0000;
#[cfg(not(target_arch = "x86"))]
pub const HIGHER_HALF_OFFSET: usize = 0xFFFF_8000_0000_0000;

/// RAM reachable through the higher-half physmap.
#[cfg(target_arch = "x86")]
pub const DIRECT_MAP_BYTES: u64 = 768 * 1024 * 1024;
#[cfg(not(target_arch = "x86"))]
pub const DIRECT_MAP_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// Kernel address of physical memory below [`DIRECT_MAP_BYTES`].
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
        Self {
            kernel_start: (&raw const __kernel_start) as usize,
            text_start: (&raw const __text_start) as usize,
            text_end: (&raw const __text_end) as usize,
            rodata_start: (&raw const __rodata_start) as usize,
            rodata_end: (&raw const __rodata_end) as usize,
            rw_start: (&raw const __rw_start) as usize,
            bss_start: (&raw const __bss_start) as usize,
            bss_end: (&raw const __bss_end) as usize,
            stack_bottom: (&raw const __stack_bottom) as usize,
            stack_top: (&raw const __stack_top) as usize,
            kernel_end: (&raw const __kernel_end) as usize,
        }
    }
}
