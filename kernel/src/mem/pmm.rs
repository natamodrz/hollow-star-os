//! Bitmap-based 4 KiB physical frame allocator (PMM): up to 4 GiB of RAM on `x86`, 64 GiB on
//! `x86_64`.

use core::sync::atomic::{AtomicPtr, AtomicU8, AtomicUsize, Ordering};

use hal_core::mem::{align_down, align_up};
use hal_core::{MemoryKind, MemoryRegion, PAGE_SIZE, PhysAddr};

use crate::mem::{KernelLayout, direct_map_bytes, phys_to_virt};
use crate::sync::IrqSpinLock;

/// Maximum physical address tracked by the static bitmap (128 KiB on `x86`, 2 MiB on `x86_64`).
#[cfg(target_arch = "x86")]
pub const MAX_PHYS_BYTES: u64 = 4 * 1024 * 1024 * 1024;
#[cfg(not(target_arch = "x86"))]
pub const MAX_PHYS_BYTES: u64 = 64 * 1024 * 1024 * 1024;
/// Devices with 32-bit addresses (AC'97, RTL8139, UHCI, many AHCI and EHCI controllers) reach
/// only memory below this.
const DMA_LIMIT: u64 = 4 * 1024 * 1024 * 1024;
const MAX_FRAMES: usize = (MAX_PHYS_BYTES / PAGE_SIZE as u64) as usize;
const BITMAP_WORDS: usize = MAX_FRAMES / 64;

/// First 1 MiB reserved for legacy BIOS IVT, EBDA, VGA text/LFB windows, and SMP trampolines.
const LOW_BIOS_RESERVE_END: u64 = 0x0010_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PmmStats {
    pub total_ram_frames: usize,
    pub free_frames: usize,
    pub used_frames: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PmmError {
    UnalignedAddress,
    OutOfRange,
    DoubleFree,
}

struct BitmapAllocator {
    /// Bit `1` = frame allocated/reserved, bit `0` = frame free.
    used_bits: [u64; BITMAP_WORDS],
    /// All words before this one are full. The search for a free frame begins here.
    first_word: usize,
    total_ram_frames: usize,
    free_frames: usize,
    initialized: bool,
}

impl BitmapAllocator {
    const fn new() -> Self {
        Self {
            used_bits: [u64::MAX; BITMAP_WORDS],
            first_word: 0,
            total_ram_frames: 0,
            free_frames: 0,
            initialized: false,
        }
    }

    fn init(
        &mut self,
        regions: &[MemoryRegion],
        layout: &KernelLayout,
        ramdisk: Option<(u64, u64)>,
    ) {
        self.used_bits.fill(u64::MAX);
        self.total_ram_frames = 0;
        self.free_frames = 0;

        for region in regions {
            if region.kind != MemoryKind::UsableRam {
                continue;
            }
            let start = align_up(region.base.as_u64(), PAGE_SIZE as u64);
            let end = align_down(region.end(), PAGE_SIZE as u64).min(MAX_PHYS_BYTES);
            if end > start {
                self.mark_range_free(start, end);
            }
        }

        for region in regions {
            if region.kind != MemoryKind::UsableRam {
                self.mark_range_used(region.base.as_u64(), region.end());
            }
        }

        // Protect low BIOS/VGA/EBDA/SMP space (0..1 MiB) and kernel image (.boot/.text/.rodata/.data/.bss/.stack).
        self.mark_range_used(0, LOW_BIOS_RESERVE_END);
        self.mark_range_used(layout.kernel_start as u64, layout.kernel_end as u64);

        if let Some((start, size)) = ramdisk {
            self.mark_range_used(start, start + size);
        }

        self.initialized = true;
    }

    fn mark_range_free(&mut self, start: u64, end: u64) {
        let first = (align_up(start, PAGE_SIZE as u64) / PAGE_SIZE as u64) as usize;
        let last =
            ((align_down(end, PAGE_SIZE as u64) / PAGE_SIZE as u64) as usize).min(MAX_FRAMES);
        for frame in first..last {
            if self.is_used(frame) {
                self.clear_used(frame);
                self.total_ram_frames += 1;
                self.free_frames += 1;
            }
        }
    }

    fn mark_range_used(&mut self, start: u64, end: u64) {
        let first = (align_down(start, PAGE_SIZE as u64) / PAGE_SIZE as u64) as usize;
        let last = ((align_up(end, PAGE_SIZE as u64) / PAGE_SIZE as u64) as usize).min(MAX_FRAMES);
        for frame in first..last {
            if !self.is_used(frame) {
                self.set_used(frame);
                self.free_frames = self.free_frames.saturating_sub(1);
            }
        }
    }

    fn alloc_frame_below(&mut self, max_phys_exclusive: u64) -> Option<PhysAddr> {
        if !self.initialized || self.free_frames == 0 {
            return None;
        }
        let max_frames = ((max_phys_exclusive.min(MAX_PHYS_BYTES)) / PAGE_SIZE as u64) as usize;
        let max_words = max_frames.div_ceil(64).min(BITMAP_WORDS);
        for word_idx in self.first_word..max_words {
            let word = &mut self.used_bits[word_idx];
            if *word != u64::MAX {
                self.first_word = word_idx;
                let bit = (!*word).trailing_zeros() as usize;
                let frame_idx = word_idx * 64 + bit;
                if frame_idx >= max_frames {
                    return None;
                }
                *word |= 1u64 << bit;
                self.free_frames -= 1;
                return Some(PhysAddr::from_frame_index(frame_idx));
            }
        }
        None
    }

    /// First-fit search for `count` adjacent frames.
    fn alloc_contiguous_below(
        &mut self,
        count: usize,
        max_phys_exclusive: u64,
    ) -> Option<PhysAddr> {
        let max_frames = (max_phys_exclusive.min(MAX_PHYS_BYTES) / PAGE_SIZE as u64) as usize;
        let mut run = 0;
        for frame in self.first_word * 64..max_frames {
            run = if self.is_used(frame) { 0 } else { run + 1 };
            if run == count {
                let first = frame + 1 - count;
                (first..=frame).for_each(|f| self.set_used(f));
                self.free_frames -= count;
                return Some(PhysAddr::from_frame_index(first));
            }
        }
        None
    }

    /// Last free frame below `max_phys_exclusive`.
    fn alloc_highest_below(&mut self, max_phys_exclusive: u64) -> Option<PhysAddr> {
        let max_frames = (max_phys_exclusive.min(MAX_PHYS_BYTES) / PAGE_SIZE as u64) as usize;
        let frame = (0..max_frames).rev().find(|&f| !self.is_used(f))?;
        self.set_used(frame);
        self.free_frames -= 1;
        Some(PhysAddr::from_frame_index(frame))
    }

    fn free_frame(&mut self, phys: PhysAddr) -> Result<(), PmmError> {
        let raw = phys.as_u64();
        if !raw.is_multiple_of(PAGE_SIZE as u64) {
            return Err(PmmError::UnalignedAddress);
        }
        if raw >= MAX_PHYS_BYTES {
            return Err(PmmError::OutOfRange);
        }
        let frame = phys.frame_index();
        if !self.is_used(frame) {
            return Err(PmmError::DoubleFree);
        }
        self.clear_used(frame);
        self.free_frames += 1;
        Ok(())
    }

    fn stats(&self) -> PmmStats {
        PmmStats {
            total_ram_frames: self.total_ram_frames,
            free_frames: self.free_frames,
            used_frames: self.total_ram_frames.saturating_sub(self.free_frames),
        }
    }

    #[inline]
    fn is_used(&self, frame: usize) -> bool {
        (self.used_bits[frame / 64] & (1u64 << (frame % 64))) != 0
    }

    #[inline]
    fn set_used(&mut self, frame: usize) {
        self.used_bits[frame / 64] |= 1u64 << (frame % 64);
    }

    #[inline]
    fn clear_used(&mut self, frame: usize) {
        self.used_bits[frame / 64] &= !(1u64 << (frame % 64));
        self.first_word = self.first_word.min(frame / 64);
    }
}

static PMM: IrqSpinLock<BitmapAllocator> = IrqSpinLock::new(BitmapAllocator::new());

/// `ramdisk` is the start and the size of memory that stays reserved.
pub fn init(regions: &[MemoryRegion], layout: &KernelLayout, ramdisk: Option<(u64, u64)>) {
    PMM.lock().init(regions, layout, ramdisk);
    let ram = regions.iter().filter(|r| r.kind == MemoryKind::UsableRam);
    let end = ram.map(MemoryRegion::end).max().unwrap_or(0);
    init_owners((end.min(MAX_PHYS_BYTES) / PAGE_SIZE as u64) as usize);
}

/// How many address spaces besides the first one use a frame: one byte for each frame of the memory.
/// Without room for this list nothing is shared.
static OWNERS: AtomicPtr<AtomicU8> = AtomicPtr::new(core::ptr::null_mut());
static OWNERS_LEN: AtomicUsize = AtomicUsize::new(0);

fn init_owners(frames: usize) {
    let bytes = frames.next_multiple_of(PAGE_SIZE);
    let Some(start) = alloc_contiguous(bytes / PAGE_SIZE) else {
        return;
    };
    let list = phys_to_virt(start.as_usize()) as *mut AtomicU8;
    // SAFETY: the frames were just allocated and stay so for ever; zeroes are valid numbers.
    unsafe { core::ptr::write_bytes(list, 0, bytes) };
    OWNERS.store(list, Ordering::Relaxed);
    OWNERS_LEN.store(frames, Ordering::Release);
}

fn others(phys: PhysAddr) -> Option<&'static AtomicU8> {
    let frame = phys.frame_index();
    (frame < OWNERS_LEN.load(Ordering::Acquire)).then(|| {
        // SAFETY: the list has that many numbers and is never freed.
        unsafe { &*OWNERS.load(Ordering::Relaxed).add(frame) }
    })
}

/// One more address space uses a frame that the caller has, and each of them calls [`free_frame`]
/// later. Fails if there are too many; then a copy is needed.
pub fn share_frame(phys: PhysAddr) -> bool {
    others(phys).is_some_and(|count| {
        count
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1))
            .is_ok()
    })
}

/// Whether other address spaces use a frame that the caller has.
pub fn is_shared(phys: PhysAddr) -> bool {
    others(phys).is_some_and(|count| count.load(Ordering::Acquire) != 0)
}

/// Zero-initialized frame that the kernel can reach with `phys_to_virt`.
pub fn alloc_zeroed_frame() -> Option<PhysAddr> {
    alloc_zeroed_frame_below(direct_map_bytes())
}

/// Zero-initialized frame that every device can reach (below 4 GiB).
pub fn alloc_dma_frame() -> Option<PhysAddr> {
    alloc_zeroed_frame_below(direct_map_bytes().min(DMA_LIMIT))
}

fn alloc_frame_below(max_phys_exclusive: u64) -> Option<PhysAddr> {
    PMM.lock().alloc_frame_below(max_phys_exclusive)
}

/// As [`alloc_zeroed_frame`], but with whatever was there before. The caller writes all of it before
/// a program can see it.
pub fn alloc_frame() -> Option<PhysAddr> {
    alloc_frame_below(direct_map_bytes())
}

/// Allocates `count` physically adjacent frames that the kernel can reach with `phys_to_virt`.
pub fn alloc_contiguous(count: usize) -> Option<PhysAddr> {
    PMM.lock().alloc_contiguous_below(count, direct_map_bytes())
}

/// Allocates a zero-initialized 4 KiB frame within the direct-mapped physical window.
pub fn alloc_zeroed_frame_below(max_phys_exclusive: u64) -> Option<PhysAddr> {
    let frame = alloc_frame_below(max_phys_exclusive)?;
    let ptr = phys_to_virt(frame.as_usize()) as *mut u8;
    // SAFETY: `frame` was just exclusively allocated and callers keep to the mapped physmap.
    unsafe { core::ptr::write_bytes(ptr, 0, PAGE_SIZE) };
    Some(frame)
}

/// Writes and reads back the highest free frame through the physmap; returns its address, or
/// `None` when the memory did not keep what was written.
pub fn check_highest() -> Option<PhysAddr> {
    let frame = PMM.lock().alloc_highest_below(direct_map_bytes())?;
    let words = phys_to_virt(frame.as_usize()) as *mut u64;
    let pattern = |i: usize| (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ frame.as_u64();
    let count = PAGE_SIZE / size_of::<u64>();
    // SAFETY: the frame was just allocated for us and lies inside the physmap.
    let good = unsafe {
        (0..count).for_each(|i| words.add(i).write_volatile(pattern(i)));
        (0..count).all(|i| words.add(i).read_volatile() == pattern(i))
    };
    free_frame(frame).expect("frame was just allocated");
    good.then_some(frame)
}

/// The frame is free when nobody else uses it ([`share_frame`]).
pub fn free_frame(phys: PhysAddr) -> Result<(), PmmError> {
    let shared = others(phys).is_some_and(|count| {
        count
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
            .is_ok()
    });
    if shared {
        return Ok(());
    }
    PMM.lock().free_frame(phys)
}

/// Frees frames from [`alloc_contiguous`].
pub fn free_contiguous(first: PhysAddr, count: usize) {
    for i in 0..count {
        free_frame(PhysAddr(first.as_u64() + (i * PAGE_SIZE) as u64)).expect("frames in use");
    }
}

pub fn stats() -> PmmStats {
    PMM.lock().stats()
}
