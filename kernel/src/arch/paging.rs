//! Address spaces. Every space shares the kernel half; the lower half belongs to one process.
//!
//! Threads of one process share a space, and the swap file takes pages from others, so [`TABLES`]
//! guards every change. Switching to another space flushes the TLB. [`Space::unmap_all`],
//! [`Space::vacate`] and [`Space::protect`] also reach the other CPUs with threads of the process
//! ([`smp::flush_others`]); [`Space::unmap`] is only for the calling CPU. Until all of them have
//! forgotten a page, nothing else may get its frame or its address ([`LEAVING`]).
//!
//! An entry that is not present but not `0` either is a promise: the page is zeroed memory that
//! comes with the first access ([`EMPTY`]), or it is in the swap file ([`SWAPPED`]).

use core::arch::asm;
use core::ops::Range;
use core::sync::atomic::{AtomicUsize, Ordering};

use hal_core::{PAGE_SIZE, PhysAddr};

use super::imp::mmu::{ADDR_MASK, Entry, INDEX_BITS, LEVELS, flush_page, load_root, no_execute};
use crate::mem::{phys_to_virt, pmm};
use crate::sync::IrqSpinLock;
use crate::{smp, swap};

pub const PRESENT: Entry = 1 << 0;
pub const WRITABLE: Entry = 1 << 1;
pub const USER: Entry = 1 << 2;
/// Normally write-through. [`init_memory_types`] turns it into write-combining.
const WRITE_COMBINING: Entry = 1 << 3;
/// Write-through and cache disable.
const UNCACHED: Entry = 1 << 3 | 1 << 4;
/// Ignored by the CPU: the frame is shared, so it must outlive this address space.
const SHARED: Entry = 1 << 9;

/// Ignored by the CPU: a page of [`Access::Turning`]. In entries with `PRESENT` only.
const TURNS: Entry = 1 << 10;
/// Ignored by the CPU: the program may write to the page, but its frame can belong to other spaces as
/// well since a `fork`, so [`Space::make_writable`] comes first. In entries with `PRESENT` only.
/// Frames of entries with [`WRITABLE`] belong to one space (or are [`SHARED`]).
const LATER: Entry = 1 << 11;

/// Set by the CPU when a page is used.
const ACCESSED: Entry = 1 << 5;

// Entries without `PRESENT`, which the CPU does not read. The access rights are in the bits of
// `ALLOWS`, and the place in the swap file is where the address of the frame would be.
const EMPTY: Entry = 1 << 10;
const SWAPPED: Entry = 1 << 11;
/// Nothing is here any more, but other CPUs may still know the page, so the address is not free yet.
/// Alone in an entry.
const LEAVING: Entry = 1 << 9;
const ALLOWS: Entry = 3 << 3;
const ALLOWS_WRITE: Entry = 1 << 3;
const ALLOWS_EXECUTE: Entry = 2 << 3;
const ALLOWS_BOTH: Entry = ALLOWS_WRITE | ALLOWS_EXECUTE;

/// Held while tables of any user half change. Inside it only the frame allocator and the swap file
/// are locked.
static TABLES: IrqSpinLock<()> = IrqSpinLock::new(());

/// End of the addresses that programs get without asking for certain ones.
pub const USER_END: usize = 0x8000_0000;
/// End of the user half. Only foreign code on 64-bit CPUs has something beyond [`USER_END`]. The
/// last page stays free, as an address right behind it would not be a valid one.
pub const SPACE_END: usize = if cfg!(target_arch = "x86_64") {
    (1_u64 << 47) as usize - PAGE_SIZE
} else {
    USER_END
};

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
    /// Writable or executable, whatever the program did last, but never both ([`Space::make_executable`]). For
    /// foreign programs that make code while they run.
    Turning,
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
            Self::Turning => WRITABLE | TURNS | no_execute(),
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
            Access::Turning => ALLOWS_BOTH,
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
            ALLOWS_BOTH => Access::Turning,
            _ => Access::ReadOnly,
        }
    }

    /// Its place in the swap file, or `None` for zeroed memory.
    pub fn place(self) -> Option<usize> {
        (self.0 & SWAPPED != 0).then_some((self.0 >> 12) as usize)
    }

    /// Whether the program may use the page this way.
    pub fn permits(self, write: bool) -> bool {
        !write || matches!(self.access(), Access::ReadWrite | Access::Turning)
    }
}

/// Result of [`Space::make_writable`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Written {
    /// The program can try again.
    Done,
    NeedsFrame,
    Forbidden,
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
        // SAFETY: `make_table` returns the last-level table covering `va`.
        let entry = unsafe { &mut *self.make_table(va)?.add(index(va, 0)) };
        if *entry != 0 {
            return None;
        }
        *entry = new;
        Some(())
    }

    /// The last-level table covering `va`, which is made if it is missing. The caller holds
    /// [`TABLES`].
    fn make_table(self, va: usize) -> Option<*mut Entry> {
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
        Some(table(current))
    }

    /// The entries of the pages from `va` on that are in one last-level table, at most `pages`. If
    /// there is no table, how many of the pages have none.
    ///
    /// # Safety
    ///
    /// The caller holds [`TABLES`] while it uses the entries, and gets no others meanwhile.
    unsafe fn entries<'a>(self, va: usize, pages: usize) -> Result<&'a mut [Entry], usize> {
        let up_to_end = |span: usize| pages.min((span - va % span) / PAGE_SIZE);
        match self.entry(va) {
            Ok(first) => {
                let len = up_to_end(PAGE_SIZE * ENTRIES);
                // SAFETY: that many entries follow in the same table; the caller has the lock.
                Ok(unsafe { core::slice::from_raw_parts_mut(first, len) })
            }
            Err(span) => Err(up_to_end(span)),
        }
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
        let row = |done: usize| {
            // SAFETY: the lock is held, and one row is used after the other.
            unsafe { self.entries(start + done * PAGE_SIZE, pages - done) }
        };
        let mut done = 0;
        while done < pages {
            let made = self.make_table(start + done * PAGE_SIZE);
            let free = made.and_then(|_| row(done).ok());
            let Some(free) = free.filter(|row| row.iter().all(|entry| *entry == 0)) else {
                break;
            };
            free.fill(Missing::empty(access).0);
            done += free.len();
        }
        if done == pages {
            return Some(());
        }
        let mut taken_back = 0;
        while taken_back < done {
            // Rows end where they ended before, so the last one is not longer than `done` says.
            taken_back += row(taken_back).map_or_else(
                |hole| hole,
                |row| {
                    row.fill(0);
                    row.len()
                },
            );
        }
        None
    }

    /// What stands in for the page at `va`, if it is not in memory.
    pub fn missing(self, va: usize) -> Option<Missing> {
        if va >= SPACE_END {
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
        while *from < SPACE_END && looks < most_looks && taken < out.len() {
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
            // A frame that others use as well would not be free afterwards.
            if *entry & PRESENT == 0
                || *entry & SHARED != 0
                || va == keep
                || pmm::is_shared(frame_of(*entry))
            {
                continue;
            }
            if *entry & ACCESSED != 0 {
                *entry &= !ACCESSED;
                continue;
            }
            let access = access_of(*entry).unwrap_or(Access::ReadOnly);
            out[taken] = frame_of(*entry);
            *entry = ((place + taken) << 12) as Entry | SWAPPED | Missing::allows(access);
            taken += 1;
        }
        taken
    }

    /// The next page from `*from` on that is in the swap file, with its address. Looks at
    /// `most_looks` pages and moves `from`.
    ///
    /// # Safety
    ///
    /// The space must not be destroyed meanwhile.
    pub unsafe fn next_swapped(
        self,
        from: &mut usize,
        most_looks: usize,
    ) -> Option<(usize, Missing)> {
        let _guard = TABLES.lock();
        for _ in 0..most_looks {
            let va = *from;
            if va >= SPACE_END {
                break;
            }
            let entry = match self.entry(va) {
                Ok(entry) => entry,
                Err(span) => {
                    *from = (va | (span - 1)) + 1;
                    continue;
                }
            };
            *from = va + PAGE_SIZE;
            // SAFETY: `entry` points into the last-level table covering `va`; the lock is held.
            let missing = Missing::of(unsafe { *entry });
            if let Some(missing) = missing.filter(|missing| missing.place().is_some()) {
                return Some((va, missing));
            }
        }
        None
    }

    /// A new space with the private pages of the user half, for `fork`. Both spaces use the same
    /// frames until one of them writes to a page. Shared pages (shared memory, registers of devices,
    /// the screen) are left out: they stay with this space. No lock may be held.
    pub fn copy_private(self) -> Option<Self> {
        let copy = Self::new()?;
        // SAFETY: the caller's thread runs in this space, so its tables stay; the copy is not used by
        // anybody yet.
        let copied = unsafe { copy_table(self.0, copy, LEVELS - 1, 0, KERNEL_HALF) };
        // Pages of this space cannot be written any more until they are its own again.
        crate::arch::flush_tlb();
        smp::flush_others(self);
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

    /// Removes `pages` mappings of frames that others keep from `start` on. Before one of these frames
    /// is freed the caller must call [`Self::vacate`], which also makes the addresses free again.
    pub fn leave(self, start: usize, pages: usize) {
        self.change(start, pages, |va, entry| {
            if *entry & PRESENT != 0 {
                *entry = LEAVING;
                flush_page(va);
            }
        });
    }

    /// Has all CPUs forget the pages that [`Self::leave`] removed. No lock may be held.
    pub fn vacate(self, start: usize, pages: usize) {
        smp::flush_others(self);
        self.change(start, pages, |_, entry| {
            if *entry == LEAVING {
                *entry = 0;
            }
        });
    }

    /// Hands `pages` entries from `start` on to `what`, with their addresses.
    fn change(self, start: usize, pages: usize, mut what: impl FnMut(usize, &mut Entry)) {
        let mut done = 0;
        while done < pages {
            let start = start + done * PAGE_SIZE;
            // For each table anew, so that interrupts do not wait long.
            let _guard = TABLES.lock();
            // SAFETY: the lock is held.
            match unsafe { self.entries(start, pages - done) } {
                Ok(row) => {
                    done += row.len();
                    for (page, entry) in row.iter_mut().enumerate() {
                        what(start + page * PAGE_SIZE, entry);
                    }
                }
                Err(hole) => done += hole,
            }
        }
    }

    /// Removes `pages` mappings from `start` on and hands their frames to `free` when no other thread
    /// can reach them any more. Holes are fine. No lock may be held. With `keep` there is zeroed memory
    /// with the same rights afterwards.
    pub fn unmap_all(self, start: usize, pages: usize, keep: bool, mut free: impl FnMut(PhysAddr)) {
        const MOST: usize = 64;
        let mut done = 0;
        while done < pages {
            let mut frames = [PhysAddr(0); MOST];
            let mut count = 0;
            let before = done;
            {
                let start = start + done * PAGE_SIZE;
                // For each part anew, so that interrupts do not wait long.
                let _guard = TABLES.lock();
                // SAFETY: the lock is held.
                let row = match unsafe { self.entries(start, pages - done) } {
                    Ok(row) => row,
                    Err(hole) => {
                        done += hole;
                        continue;
                    }
                };
                for (page, entry) in row.iter_mut().enumerate() {
                    if count == MOST {
                        break;
                    }
                    done += 1;
                    let new = match access_of(*entry) {
                        Some(access) if keep => Missing::empty(access).0,
                        // As in `leave`.
                        _ if *entry & PRESENT != 0 || *entry == LEAVING => LEAVING,
                        _ => 0,
                    };
                    let old = core::mem::replace(entry, new);
                    if old & PRESENT != 0 {
                        flush_page(start + page * PAGE_SIZE);
                        frames[count] = frame_of(old);
                        count += 1;
                    } else if let Some(place) = Missing::of(old).and_then(Missing::place) {
                        swap::release(place);
                    }
                }
            }
            if count > 0 {
                self.vacate(start + before * PAGE_SIZE, done - before);
                frames[..count].iter().for_each(|frame| free(*frame));
            }
        }
    }

    /// Changes the access rights of `pages` mapped pages from `start` on, for all threads. No lock may
    /// be held.
    pub fn protect(self, start: usize, pages: usize, access: Access) -> Option<()> {
        let changed = self.protect_here(start, pages, access);
        smp::flush_others(self);
        changed
    }

    fn protect_here(self, start: usize, pages: usize, access: Access) -> Option<()> {
        let mut done = 0;
        while done < pages {
            let start = start + done * PAGE_SIZE;
            let _guard = TABLES.lock();
            // SAFETY: the lock is held.
            let row = unsafe { self.entries(start, pages - done) }.ok()?;
            done += row.len();
            for (page, entry) in row.iter_mut().enumerate() {
                if let Some(Missing(old)) = Missing::of(*entry) {
                    *entry = old & !ALLOWS | Missing::allows(access);
                } else if *entry & PRESENT != 0 {
                    let mut bits = access.bits();
                    if bits & WRITABLE != 0
                        && *entry & SHARED == 0
                        && pmm::is_shared(frame_of(*entry))
                    {
                        let later = if bits & TURNS != 0 { 0 } else { LATER };
                        bits = bits & !WRITABLE | later;
                    }
                    *entry = *entry & (ADDR_MASK | SHARED) | PRESENT | USER | bits;
                    flush_page(start + page * PAGE_SIZE);
                } else {
                    return None;
                }
            }
        }
        Some(())
    }

    /// Makes a page of [`Access::Turning`] executable for all threads. Returns whether there is one at
    /// `va`. No lock may be held.
    pub fn make_executable(self, va: usize) -> bool {
        if va >= SPACE_END {
            return false;
        }
        {
            let _guard = TABLES.lock();
            let Ok(entry) = self.entry(va) else {
                return false;
            };
            // SAFETY: `entry` points into the last-level table covering `va`; the lock is held.
            let entry = unsafe { &mut *entry };
            if *entry & (PRESENT | TURNS) != PRESENT | TURNS {
                return false;
            }
            *entry &= !(WRITABLE | no_execute());
            flush_page(va);
        }
        smp::flush_others(self);
        true
    }

    /// Makes a page in memory writable that the program may write to ([`LATER`],
    /// [`Access::Turning`]). If another space uses its frame, `spare` gets the contents and takes its
    /// place. No lock may be held.
    pub fn make_writable(self, va: usize, spare: &mut Option<PhysAddr>) -> Written {
        if va >= SPACE_END {
            return Written::Forbidden;
        }
        let old = {
            let _guard = TABLES.lock();
            let Ok(entry) = self.entry(va) else {
                return Written::Forbidden;
            };
            // SAFETY: `entry` points into the last-level table covering `va`; the lock is held.
            let entry = unsafe { &mut *entry };
            if *entry & PRESENT == 0 {
                // It went to the swap file just now, or there is none.
                return match *entry {
                    0 => Written::Forbidden,
                    _ => Written::Done,
                };
            }
            if *entry & WRITABLE != 0 {
                return Written::Done;
            }
            if *entry & (LATER | TURNS) == 0 {
                return Written::Forbidden;
            }
            let frame = frame_of(*entry);
            let bits = *entry & !(ADDR_MASK | LATER) | WRITABLE | no_execute();
            let old = if pmm::is_shared(frame) {
                let Some(new) = spare.take() else {
                    return Written::NeedsFrame;
                };
                // SAFETY: both are whole frames. Nobody can write to the old one, and nobody else
                // knows the new one yet.
                unsafe { copy_frame(frame, new) };
                *entry = new.as_u64() as Entry | bits;
                Some(frame)
            } else {
                *entry = frame.as_u64() as Entry | bits;
                None
            };
            flush_page(va);
            if old.is_none() && bits & TURNS == 0 {
                // Others only find out later that they may write as well.
                return Written::Done;
            }
            old
        };
        smp::flush_others(self);
        if let Some(old) = old {
            pmm::free_frame(old).expect("the frame was in use");
        }
        Written::Done
    }

    /// Physical address behind user address `va`, if the process may read (or write) it.
    pub fn translate(self, va: usize, write: bool) -> Option<PhysAddr> {
        if va >= SPACE_END {
            return None;
        }
        // SAFETY: as in `unmap`.
        let entry = unsafe { *self.entry(va).ok()? };
        let needed = PRESENT | USER | if write { WRITABLE } else { 0 };
        (entry & needed == needed)
            .then(|| PhysAddr(frame_of(entry).as_u64() + (va % PAGE_SIZE) as u64))
    }

    /// First run of `pages` unmapped pages in `start..end` (whole pages), plus one guard page after it.
    pub fn find_free(self, start: usize, end: usize, pages: usize) -> Option<usize> {
        let wanted = (pages + 1) * PAGE_SIZE;
        let (mut candidate, mut va) = (start, start);
        while va < end {
            // SAFETY: they are only read, one after the other.
            match unsafe { self.entries(va, (end - va) / PAGE_SIZE) } {
                Ok(row) => {
                    for entry in row {
                        va += PAGE_SIZE;
                        if *entry != 0 {
                            candidate = va;
                        } else if va - candidate >= wanted {
                            return Some(candidate);
                        }
                    }
                }
                Err(hole) => va += hole * PAGE_SIZE,
            }
            if va - candidate >= wanted {
                return Some(candidate);
            }
        }
        None
    }

    /// The next pages from `from` on that are there or promised, as far as they lie side by side with
    /// the same access rights.
    pub fn next_area(self, from: usize) -> Option<(Range<usize>, Access)> {
        let mut va = from - from % PAGE_SIZE;
        let mut found: Option<(Range<usize>, Access)> = None;
        while va < SPACE_END {
            // For each table anew, so that interrupts do not wait long.
            let _guard = TABLES.lock();
            // SAFETY: the lock is held.
            let row = match unsafe { self.entries(va, (SPACE_END - va) / PAGE_SIZE) } {
                Ok(row) => row,
                Err(_) if found.is_some() => break,
                Err(hole) => {
                    va += hole * PAGE_SIZE;
                    continue;
                }
            };
            for entry in row {
                match (&mut found, access_of(*entry)) {
                    (Some((area, now)), Some(access)) if *now == access => {
                        area.end = va + PAGE_SIZE;
                    }
                    (Some(_), _) => return found,
                    (None, Some(access)) => found = Some((va..va + PAGE_SIZE, access)),
                    (None, None) => {}
                }
                va += PAGE_SIZE;
            }
        }
        found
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

/// What the program may do with a page of memory, if there is one.
fn access_of(entry: Entry) -> Option<Access> {
    if entry & PRESENT == 0 {
        return Missing::of(entry).map(Missing::access);
    }
    Some(match entry {
        entry if entry & TURNS != 0 => Access::Turning,
        entry if entry & (WRITABLE | LATER) != 0 => Access::ReadWrite,
        entry if entry & no_execute() != 0 => Access::ReadOnly,
        _ => Access::Execute,
    })
}

/// Gives `into` the private pages below the first `count` entries of table `phys`. `va` is the first
/// address that the table covers.
///
/// # Safety
///
/// `phys` must be a user page table of `level` of a space that is not destroyed meanwhile, and nobody
/// may use `into` yet.
unsafe fn copy_table(
    phys: usize,
    into: Space,
    level: usize,
    va: usize,
    count: usize,
) -> Option<()> {
    if level == 0 {
        // For each table anew, so that interrupts do not wait long.
        let _guard = TABLES.lock();
        let copy = into.make_table(va)?;
        return (0..count).try_for_each(|i| {
            // SAFETY: the lock is held, `i` is below `ENTRIES`, and the tables are different ones.
            let (from, to) = unsafe { (&mut *table(phys).add(i), &mut *copy.add(i)) };
            *to = share_page(from)?;
            Some(())
        });
    }
    for i in 0..count {
        // SAFETY: `i` is below `ENTRIES`. Other threads may add a table, but never take one away.
        let entry = unsafe { table(phys).add(i).read_volatile() };
        if entry != 0 {
            let va = va + (i << (12 + level * INDEX_BITS));
            // SAFETY: a lower table of the same space.
            unsafe { copy_table(frame_of(entry).as_usize(), into, level - 1, va, ENTRIES)? };
        }
    }
    Some(())
}

/// The entry for the same page in a new space. The caller holds [`TABLES`] and flushes the TLB.
fn share_page(entry: &mut Entry) -> Option<Entry> {
    if let Some(missing) = Missing::of(*entry) {
        return missing.place().is_none_or(swap::share).then_some(*entry);
    }
    if *entry & PRESENT == 0 || *entry & SHARED != 0 {
        return Some(0);
    }
    let frame = frame_of(*entry);
    if pmm::share_frame(frame) {
        if *entry & WRITABLE != 0 {
            let later = if *entry & TURNS != 0 { 0 } else { LATER };
            *entry = *entry & !WRITABLE | later;
        }
        return Some(*entry);
    }
    let new = pmm::alloc_frame()?;
    // SAFETY: both are whole frames; the new one belongs to nobody else yet.
    unsafe { copy_frame(frame, new) };
    let rights = match access_of(*entry) {
        Some(Access::ReadWrite) => WRITABLE,
        _ => 0,
    };
    Some(new.as_u64() as Entry | *entry & !(ADDR_MASK | LATER) | rights)
}

/// # Safety
///
/// Both must be frames that the kernel reaches, and nobody else may use `to`.
unsafe fn copy_frame(from: PhysAddr, to: PhysAddr) {
    // SAFETY: the caller makes sure of both.
    unsafe {
        core::ptr::copy_nonoverlapping(
            phys_to_virt(from.as_usize()) as *const u8,
            phys_to_virt(to.as_usize()) as *mut u8,
            PAGE_SIZE,
        );
    }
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
