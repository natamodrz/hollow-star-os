//! Physical/virtual address primitives and memory map types.

/// Standard 4 KiB page size on x86 and x86_64.
pub const PAGE_SIZE: usize = 4096;
/// Base-2 logarithm of [`PAGE_SIZE`].
pub const PAGE_SHIFT: usize = 12;

#[inline]
pub const fn align_down(addr: u64, align: u64) -> u64 {
    addr & !(align - 1)
}

#[inline]
pub const fn align_up(addr: u64, align: u64) -> u64 {
    (addr + align - 1) & !(align - 1)
}

/// Physical memory address (`u64` across both 32-bit PAE/non-PAE `x86` and `x86_64`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(transparent)]
pub struct PhysAddr(pub u64);

impl PhysAddr {
    #[inline]
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    #[inline]
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }

    #[inline]
    pub const fn from_frame_index(idx: usize) -> Self {
        Self((idx as u64) * (PAGE_SIZE as u64))
    }

    #[inline]
    pub const fn frame_index(self) -> usize {
        (self.0 / (PAGE_SIZE as u64)) as usize
    }

    #[inline]
    pub const fn align_down(self, align: u64) -> Self {
        Self(align_down(self.0, align))
    }

    #[inline]
    pub const fn align_up(self, align: u64) -> Self {
        Self(align_up(self.0, align))
    }
}

/// Virtual memory address (`usize` matching pointer width of `x86` or `x86_64`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(transparent)]
pub struct VirtAddr(pub usize);

impl VirtAddr {
    #[inline]
    pub const fn as_usize(self) -> usize {
        self.0
    }
}

/// Classification of physical memory regions reported by BIOS E820 / Multiboot / UEFI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryKind {
    UsableRam,
    Reserved,
    AcpiReclaimable,
    AcpiNvs,
    BadMemory,
    DeviceMmio,
    Framebuffer,
}

/// A single contiguous physical memory region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryRegion {
    pub base: PhysAddr,
    pub size: u64,
    pub kind: MemoryKind,
}

impl MemoryRegion {
    pub const EMPTY: Self = Self {
        base: PhysAddr(0),
        size: 0,
        kind: MemoryKind::Reserved,
    };

    #[inline]
    pub const fn end(&self) -> u64 {
        self.base.0.saturating_add(self.size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phys_addr_alignment() {
        let p = PhysAddr(0x10_1234);
        assert_eq!(p.align_down(PAGE_SIZE as u64), PhysAddr(0x10_1000));
        assert_eq!(p.align_up(PAGE_SIZE as u64), PhysAddr(0x10_2000));
    }
}
