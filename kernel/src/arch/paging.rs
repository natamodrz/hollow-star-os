//! Address spaces. Every space shares the kernel half; the lower half belongs to one process.
//!
//! Threads of one process share a space, and the swap file takes pages from others, so [`TABLES`]
//! guards every change. Switching to another space flushes the TLB. A mapping that is taken away
//! is only invalidated on the calling CPU.
//!
//! An entry that is not present but not `0` either is a promise: the page is zeroed memory that
//! comes with the first access ([`EMPTY`]), or it is in the swap file ([`SWAPPED`]).

use core::arch::asm;
use core::ops::Range;
use core::sync::atomic::{AtomicUsize, Ordering};

use hal_core::{PAGE_SIZE, PhysAddr};

use super::imp::mmu::{ADDR_MASK, Entry, INDEX_BITS, LEVELS, flush_page, load_root, no_execute};
use crate::mem::{phys_to_virt, pmm};
use crate::swap;
use crate::sync::IrqSpinLock;

pub const PRESENT: Entry = 1 << 0;
pub const WRITABLE: Entry = 1 << 1;
const USER: Entry = 1 << 2;
/// Normally write-through. [`init_memory_types`] turns it into write-combining.
const WRITE_COMBINING: Entry = 1 << 3;
/// Write-through and cache disable.
const UNCACHED: Entry = 1 << 3 | 1 << 4;
/// Ignored by the CPU: the frame is shared, so it must outlive this address space.
const SHARED: Entry = 1 << 9;

/// Set by the CPU when a page is used.
const ACCESSED: Entry = 1 << 5;

// Entries without `PRESENT`, which the CPU does not read. The access rights are in the bits of
// `ALLOWS`, and the place in the swap file is where the address of the frame would be.
const EMPTY: Entry = 1 << 10;
const SWAPPED: Entry = 1 << 11;
const ALLOWS: Entry = 3 << 3;
const ALLOWS_WRITE: Entry = 1 << 3;
const ALLOWS_EXECUTE: Entry = 2 << 3;

/// Held while tables of any user half change. Inside it only the frame allocator and the swap file
/// are locked.
static TABLES: IrqSpinLock<()> = IrqSpinLock::new(());

/// End of the addresses a process may use.
pub const USER_END: usize = 0x8000_0000;

const ENTRIES: usize = 1 << INDEX_BITS;
/// First top-level entry of the kernel half.
const KERNEL_HALF: usize =
    crate::mem::HIGHER_HALF_OFFSET >> (12 + (LEVELS - 1) * INDEX_BITS) & (ENTRIES - 1);

static KERNEL_SPACE: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    ReadWrite,
    Execute,
    /// Registers: writable and never cached.
    Device,
    /// Writable pixels: the CPU collects writes instead of caching them.
    Screen,
}

impl Access {
    fn bits(self) -> Entry {
        match self {
            Self::ReadOnly => no_execute(),
            Self::ReadWrite => WRITABLE | no_execute(),
            Self::Execute => 0,
            Self::Device => WRITABLE | UNCACHED | no_execute(),
            Self::Screen => WRITABLE | WRITE_COMBINING | no_execute(),
        }
    }
}

/// What stands in for a page that is not in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Missing(Entry);

impl Missing {
    fn empty(access: Access) -> Self {
        Self(EMPTY | Self::allows(access))
    }

    fn allows(access: Access) -> Entry {
        match access {
            Access::ReadWrite | Access::Device | Access::Screen => ALLOWS_WRITE,
            Access::Execute => ALLOWS_EXECUTE,
            Access::ReadOnly => 0,
        }
    }

    fn of(entry: Entry) -> Option<Self> {
        (entry & PRESENT == 0 && entry & (EMPTY | SWAPPED) != 0).then_some(Self(entry))
    }

    fn access(self) -> Access {
        match self.0 & ALLOWS {
            ALLOWS_WRITE => Access::ReadWrite,
            ALLOWS_EXECUTE => Access::Execute,
            _ => Access::ReadOnly,
        }
    }

    /// Its place in the swap file, or `None` for zeroed memory.
    pub fn place(self) -> Option<usize> {
        (self.0 & SWAPPED != 0).then_some((self.0 >> 12) as usize)
    }

    /// Whether the program may use the page this way.
    pub fn permits(self, write: bool) -> bool {
        !write || self.access() == Access::ReadWrite
    }
}

/// Prepares the calling CPU for [`Access::Screen`]. CPUs without this feature only draw slower.
pub fn init_memory_types() {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::__cpuid;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::__cpuid;

    const HAS_PAT: u32 = 1 << 16;
    const PAT: u32 = 0x277;
    if __cpuid(1).edx & HAS_PAT != 0 {
        // SAFETY: the CPU has this register. Only the type of entry 1 changes, from write-through
        // to write-combining, and no page uses it yet.
        unsafe {
            asm!("wrmsr", in("ecx") PAT, in("eax") 0x0007_0106, in("edx") 0x0007_0406,
                 options(nostack, preserves_flags));
        }
    }
}

/// End of the physical addresses that the processor and the page tables know.
pub fn physical_end() -> u64 {
    #[cfg(target_arch = "x86")]
    {
        1 << 32
    }
    #[cfg(target_arch = "x86_64")]
    {
        use core::arch::x86_64::__cpuid;
        const SIZES: u32 = 0x8000_0008;
        let bits = match __cpuid(0x8000_0000).eax >= SIZES {
            true => __cpuid(SIZES).eax & 0xFF,
            false => 36,
        };
        1 << bits.clamp(32, 52)
    }
}

/// Root page table of an address space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space(usize);

impl Space {
    /// The space without user memory, used by kernel threads.
    pub fn kernel() -> Self {
        Self(KERNEL_SPACE.load(Ordering::Acquire))
    }

    /// Called once by `init_mmu`, when all top-level entries of the kernel half are final.
    pub fn set_kernel(root: PhysAddr) {
        KERNEL_SPACE.store(root.as_usize(), Ordering::Release);
    }

    pub const fn from_raw(root: usize) -> Self {
        Self(root)
    }

    pub const fn as_raw(self) -> usize {
        self.0
    }

    /// Space with an empty user half.
    pub fn new() -> Option<Self> {
        let root = pmm::alloc_zeroed_frame()?.as_usize();
        // SAFETY: both are page tables of `ENTRIES` entries, and the new one is not shared yet.
        unsafe {
            core::ptr::copy_nonoverlapping(
                table(Self::kernel().0).add(KERNEL_HALF),
                table(root).add(KERNEL_HALF),
                ENTRIES - KERNEL_HALF,
            );
        }
        Some(Self(root))
    }

    /// Makes the calling CPU use this space.
    ///
    /// # Safety
    ///
    /// The space must stay alive while any CPU uses it, and interrupts must be disabled if the
    /// current thread does not own it.
    pub unsafe fn activate(self) {
        // SAFETY: all spaces share the kernel half; the caller keeps the tables alive.
        unsafe { load_root(self.0) };
    }

    /// Maps `frame` at `va`. Fails if memory ran out or the page is already mapped.
    /// [`Self::destroy`] frees the frame unless it is `shared`.
    pub fn map(self, va: usize, frame: PhysAddr, access: Access, shared: bool) -> Option<()> {
        let shared = if shared { SHARED } else { 0 };
        self.map_bits(va, frame, USER | shared | access.bits())
    }

    /// Like [`Self::map`], with the bits of the entry besides the address and `PRESENT`.
    fn map_bits(self, va: usize, frame: PhysAddr, bits: Entry) -> Option<()> {
        let _guard = TABLES.lock();
        self.put(va, frame.as_u64() as Entry | PRESENT | bits)
    }

    /// Writes an unused entry, with new tables above it if needed. The caller holds [`TABLES`].
    fn put(self, va: usize, new: Entry) -> Option<()> {
        let mut current = self.0;
        for level in (1..LEVELS).rev() {
            // SAFETY: `current` is a page table of this space.
            let entry = unsafe { table(current).add(index(va, level)) };
            // SAFETY: `entry` lies inside that table.
            unsafe {
                if *entry & PRESENT == 0 {
                    let next = pmm::alloc_zeroed_frame()?;
                    *entry = next.as_u64() as Entry | PRESENT | WRITABLE | USER;
                }
                current = (*entry & ADDR_MASK) as usize;
            }
        }
        // SAFETY: `current` is the last-level table covering `va`.
        let entry = unsafe { &mut *table(current).add(index(va, 0)) };
        if *entry != 0 {
            return None;
        }
        *entry = new;
        Some(())
    }

    /// Promises `pages` pages of zeroed memory in a free part of `area` and returns its start. The
    /// frames come with the first access, see [`Self::fill`].
    pub fn reserve(self, area: Range<usize>, pages: usize, access: Access) -> Option<usize> {
        let _guard = TABLES.lock();
        let start = self.find_free(area.start, area.end, pages)?;
        self.promise(start, pages, access).map(|()| start)
    }

    /// As [`Self::reserve`], at a certain address. Fails if a page there is in use.
    pub fn reserve_at(self, start: usize, pages: usize, access: Access) -> Option<()> {
        let _guard = TABLES.lock();
        self.promise(start, pages, access)
    }

    /// The caller holds [`TABLES`].
    fn promise(self, start: usize, pages: usize, access: Access) -> Option<()> {
        let empty = Missing::empty(access).0;
        let address = |page: usize| start + page * PAGE_SIZE;
        let done = (0..pages).take_while(|page| self.put(address(*page), empty).is_some());
        let done = done.count();
        if done == pages {
            return Some(());
        }
        for page in 0..done {
            if let Ok(entry) = self.entry(address(page)) {
                // SAFETY: `entry` points into the last-level table, and the lock is held.
                unsafe { *entry = 0 };
            }
        }
        None
    }

    /// What stands in for the page at `va`, if it is not in memory.
    pub fn missing(self, va: usize) -> Option<Missing> {
        if va >= USER_END {
            return None;
        }
        // SAFETY: as in `unmap`.
        Missing::of(unsafe { *self.entry(va).ok()? })
    }

    /// Puts `frame` where `missing` was. Fails if something else is there by now.
    pub fn fill(self, va: usize, missing: Missing, frame: PhysAddr) -> Option<()> {
        let _guard = TABLES.lock();
        // SAFETY: as in `unmap`, and the lock is held.
        let entry = unsafe { &mut *self.entry(va).ok()? };
        if *entry != missing.0 {
            return None;
        }
        let bits = PRESENT | USER | ACCESSED | missing.access().bits();
        *entry = frame.as_u64() as Entry | bits;
        Some(())
    }

    /// Takes frames of pages that were not used lately, from `*from` on, and points their entries
    /// to places in the swap file, beginning with `place`. Looks at `most_looks` pages and moves
    /// `from`. Returns how many frames are in `out`.
    ///
    /// Pages that were used only lose their mark, so the next round finds those that were not used
    /// again. `keep` stays in memory.
    ///
    /// # Safety
    ///
    /// No CPU may use the space meanwhile.
    pub unsafe fn take_unused(
        self,
        from: &mut usize,
        most_looks: usize,
        keep: usize,
        place: usize,
        out: &mut [PhysAddr],
    ) -> usize {
        let _guard = TABLES.lock();
        let (mut taken, mut looks) = (0, 0);
        while *from < USER_END && looks < most_looks && taken < out.len() {
            looks += 1;
            let va = *from;
            let entry = match self.entry(va) {
                Ok(entry) => entry,
                Err(span) => {
                    *from = (va | (span - 1)) + 1;
                    continue;
                }
            };
            *from = va + PAGE_SIZE;
            // SAFETY: `entry` points into the last-level table covering `va`; the lock is held.
            let entry = unsafe { &mut *entry };
            if *entry & PRESENT == 0 || *entry & SHARED != 0 || va == keep {
                continue;
            }
            if *entry & ACCESSED != 0 {
                *entry &= !ACCESSED;
                continue;
            }
            let access = match *entry {
                entry if entry & WRITABLE != 0 => Access::ReadWrite,
                entry if entry & no_execute() != 0 => Access::ReadOnly,
                _ => Access::Execute,
            };
            out[taken] = frame_of(*entry);
            *entry = ((place + taken) << 12) as Entry | SWAPPED | Missing::allows(access);
            taken += 1;
        }
        taken
    }

    /// A new space with a copy of every private page of the user half, for `fork`. Shared pages
    /// (shared memory, registers of devices, the screen) are left out: they stay with this space.
    pub fn copy_private(self) -> Option<Self> {
        let copy = Self::new()?;
        // SAFETY: the caller's thread owns this space, so its tables do not change meanwhile; the
        // copy is not used by anybody yet.
        let copied = unsafe { copy_table(self.0, copy, LEVELS - 1, 0, KERNEL_HALF) };
        if copied.is_none() {
            // SAFETY: no CPU has used the copy.
            unsafe { copy.destroy() };
            return None;
        }
        Some(copy)
    }

    /// Removes a mapping and returns its frame.
    pub fn unmap(self, va: usize) -> Option<PhysAddr> {
        let _guard = TABLES.lock();
        let entry = self.entry(va).ok()?;
        // SAFETY: `entry` points into the last-level table covering `va`.
        let old = unsafe { core::ptr::replace(entry, 0) };
        flush_page(va);
        if let Some(place) = Missing::of(old).and_then(Missing::place) {
            swap::release(place);
        }
        (old & PRESENT != 0).then_some(frame_of(old))
    }

    /// Changes the access rights of a mapped page.
    pub fn protect(self, va: usize, access: Access) -> Option<()> {
        let _guard = TABLES.lock();
        // SAFETY: as in `unmap`.
        let entry = unsafe { &mut *self.entry(va).ok()? };
        if let Some(Missing(old)) = Missing::of(*entry) {
            *entry = old & !ALLOWS | Missing::allows(access);
            return Some(());
        }
        if *entry & PRESENT == 0 {
            return None;
        }
        *entry = *entry & (ADDR_MASK | SHARED) | PRESENT | USER | access.bits();
        flush_page(va);
        Some(())
    }

    /// Physical address behind user address `va`, if the process may read (or write) it.
    pub fn translate(self, va: usize, write: bool) -> Option<PhysAddr> {
        if va >= USER_END {
            return None;
        }
        // SAFETY: as in `unmap`.
        let entry = unsafe { *self.entry(va).ok()? };
        let needed = PRESENT | USER | if write { WRITABLE } else { 0 };
        (entry & needed == needed)
            .then(|| PhysAddr(frame_of(entry).as_u64() + (va % PAGE_SIZE) as u64))
    }

    /// First run of `pages` unmapped pages in `start..end`, plus one guard page after it.
    pub fn find_free(self, start: usize, end: usize, pages: usize) -> Option<usize> {
        let wanted = (pages + 1) * PAGE_SIZE;
        let (mut candidate, mut va) = (start, start);
        while va < end {
            match self.entry(va) {
                // SAFETY: as in `unmap`.
                Ok(entry) if unsafe { *entry } != 0 => {
                    va += PAGE_SIZE;
                    candidate = va;
                }
                Ok(_) => va += PAGE_SIZE,
                // Skip to the end of the missing table.
                Err(span) => va = (va | (span - 1)) + 1,
            }
            if va.min(end) - candidate >= wanted {
                return Some(candidate);
            }
        }
        None
    }

    /// Number of pages that belong to this space alone.
    ///
    /// # Safety
    ///
    /// The tables must not change meanwhile.
    pub unsafe fn private_pages(self) -> usize {
        // SAFETY: the caller makes sure that the tables stay.
        unsafe { count_private(self.0, LEVELS - 1, KERNEL_HALF) }
    }

    /// Frees the user half and the root table.
    ///
    /// # Safety
    ///
    /// No CPU may use this space any more.
    pub unsafe fn destroy(self) {
        // SAFETY: the caller guarantees exclusive access.
        unsafe { free_table(self.0, LEVELS - 1, KERNEL_HALF) };
    }

    /// Last-level entry for `va`, or the size of the hole around it if a table is missing.
    fn entry(self, va: usize) -> Result<*mut Entry, usize> {
        let mut current = self.0;
        for level in (1..LEVELS).rev() {
            // SAFETY: `current` is a page table of this space.
            let entry = unsafe { *table(current).add(index(va, level)) };
            if entry & PRESENT == 0 {
                return Err(PAGE_SIZE << (level * INDEX_BITS));
            }
            current = (entry & ADDR_MASK) as usize;
        }
        // SAFETY: the index is below `ENTRIES`.
        Ok(unsafe { table(current).add(index(va, 0)) })
    }
}

fn table(phys: usize) -> *mut Entry {
    phys_to_virt(phys) as *mut Entry
}

fn index(va: usize, level: usize) -> usize {
    va >> (12 + level * INDEX_BITS) & (ENTRIES - 1)
}

#[allow(clippy::unnecessary_cast)] // `Entry` is `u32` on x86
fn frame_of(entry: Entry) -> PhysAddr {
    PhysAddr((entry & ADDR_MASK) as u64)
}

/// Copies the private pages below the first `count` entries of table `phys` into `into`. `va`
/// is the first address that the table covers.
///
/// # Safety
///
/// `phys` must be a user page table of `level` that does not change meanwhile.
unsafe fn copy_table(
    phys: usize,
    into: Space,
    level: usize,
    va: usize,
    count: usize,
) -> Option<()> {
    for i in 0..count {
        // SAFETY: `i` is below `ENTRIES`.
        let entry = unsafe { *table(phys).add(i) };
        if entry == 0 {
            continue;
        }
        let va = va + (i << (12 + level * INDEX_BITS));
        if level > 0 {
            // SAFETY: a lower table of the same space, which does not change either.
            unsafe { copy_table(frame_of(entry).as_usize(), into, level - 1, va, ENTRIES)? };
            continue;
        }
        if entry & SHARED != 0 {
            continue;
        }
        let frame = pmm::alloc_zeroed_frame()?;
        // The page may go to the swap file whenever this thread is not running, so nothing
        // interrupts it from the look at the entry until the page is copied.
        let flags = crate::arch::save_flags_disable_irqs();
        // SAFETY: as above.
        let entry = unsafe { *table(phys).add(i) };
        let copied = match Missing::of(entry) {
            Some(missing) => {
                pmm::free_frame(frame).expect("frame was just allocated");
                match missing.place() {
                    Some(place) if !swap::share(place) => None,
                    place => {
                        let _guard = TABLES.lock();
                        let put = into.put(va, entry);
                        if let (None, Some(place)) = (put, place) {
                            swap::release(place);
                        }
                        put
                    }
                }
            }
            None => {
                // SAFETY: both are whole frames; the new one belongs to nobody else yet.
                unsafe {
                    core::ptr::copy_nonoverlapping(
                        phys_to_virt(frame_of(entry).as_usize()) as *const u8,
                        phys_to_virt(frame.as_usize()) as *mut u8,
                        PAGE_SIZE,
                    );
                }
                let put = into.map_bits(va, frame, entry & !ADDR_MASK & !PRESENT);
                if put.is_none() {
                    pmm::free_frame(frame).expect("frame was just allocated");
                }
                put
            }
        };
        crate::arch::restore_flags(flags);
        copied?;
    }
    Some(())
}

/// Counts the private pages below the first `count` entries of a table.
///
/// # Safety
///
/// `phys` must be a user page table of `level` that does not change meanwhile.
unsafe fn count_private(phys: usize, level: usize, count: usize) -> usize {
    (0..count)
        .map(|i| {
            // SAFETY: `i` is below `ENTRIES`.
            let entry = unsafe { *table(phys).add(i) };
            match entry & PRESENT != 0 {
                // SAFETY: a lower table of the same space, which does not change either.
                true if level > 0 => unsafe {
                    count_private(frame_of(entry).as_usize(), level - 1, ENTRIES)
                },
                true => usize::from(entry & SHARED == 0),
                false => 0,
            }
        })
        .sum()
}

/// # Safety
///
/// `phys` must be an unused page table, and its first `count` entries must be user entries.
unsafe fn free_table(phys: usize, level: usize, count: usize) {
    for i in 0..count {
        // SAFETY: `i` is below `ENTRIES`.
        let entry = unsafe { *table(phys).add(i) };
        if let Some(place) = Missing::of(entry).and_then(Missing::place) {
            swap::release(place);
        }
        if entry & PRESENT == 0 {
            continue;
        }
        if level > 0 {
            // SAFETY: user tables are never shared between spaces.
            unsafe { free_table(frame_of(entry).as_usize(), level - 1, ENTRIES) };
        } else if entry & SHARED == 0
            && let Err(error) = pmm::free_frame(frame_of(entry))
        {
            // A damaged entry must not stop the whole system when a program ends: the frame is
            // left alone, and the log says so.
            use core::fmt::Write;
            use hal_core::SerialConsole;
            let mut console = crate::board::log_console();
            let _ = writeln!(
                crate::log::Tee(&mut console).writer(),
                "[mem]    Entry {entry:#x} of an ended program kept: {error:?}"
            );
        }
    }
    pmm::free_frame(PhysAddr(phys as u64)).expect("page table was allocated");
}
