//! Memory shared between processes.

use delta_abi::errno;
use hal_core::{PAGE_SIZE, PhysAddr};

use crate::arch::paging::Access;
use crate::mem::{phys_to_virt, pmm};
use crate::proc::{Current, SHM_AREA};
use crate::swap;
use crate::sync::IrqSpinLock;

/// Large programs for Linux run on 64-bit computers only.
const WIDE: bool = cfg!(target_pointer_width = "64");
const MAX_REGIONS: usize = if WIDE { 2048 } else { 224 };
/// Processes per region.
const MAX_PEERS: usize = if WIDE { 24 } else { 8 };
/// Mappings per region. A process has more than one after the region has grown.
const MAX_MAPPINGS: usize = if WIDE { 32 } else { 12 };
/// 128 MiB, enough to unpack photos of 24 million points.
const MAX_PAGES: usize = 32_768;
const FRAMES_PER_LIST_PAGE: usize = PAGE_SIZE / size_of::<u32>();

#[derive(Clone, Copy)]
struct Region {
    /// `0` = unused.
    id: u32,
    owner: u64,
    bytes: usize,
    frames: FrameList,
    /// Processes besides the owner that may map the region.
    allowed: [u64; MAX_PEERS],
    mappings: [Option<Mapping>; MAX_MAPPINGS],
    /// Physical frame numbers were handed to a PCI device for DMA; frames stay pinned in RAM.
    dma_pinned: bool,
}

#[derive(Clone, Copy)]
struct Mapping {
    pid: u64,
    address: usize,
    /// Fewer than the region has if it has grown since.
    pages: usize,
    /// How often the process has mapped it. It stays until it was unmapped as often, so that a server
    /// can use one region for two requests. With 0 it is gone, but some CPU may still know its pages.
    count: u32,
}

struct Table {
    regions: [Region; MAX_REGIONS],
    last_id: u32,
}

impl Table {
    fn get(&mut self, id: usize) -> Result<&mut Region, isize> {
        self.regions
            .iter_mut()
            .find(|r| r.id != 0 && r.id as usize == id)
            .ok_or(errno::ENOENT)
    }
}

static TABLE: IrqSpinLock<Table> = IrqSpinLock::new(Table {
    regions: [Region {
        id: 0,
        owner: 0,
        bytes: 0,
        frames: FrameList { list: 0, len: 0 },
        allowed: [0; MAX_PEERS],
        mappings: [None; MAX_MAPPINGS],
        dma_pinned: false,
    }; MAX_REGIONS],
    last_id: 0,
});

/// Frame numbers of a region, kept in frames of their own.
#[derive(Clone, Copy)]
struct FrameList {
    /// Physical address.
    list: usize,
    len: usize,
}

impl FrameList {
    fn alloc(len: usize) -> Option<Self> {
        Self::alloc_after(0, len)
    }

    /// A list for `len` frames, with new ones from number `first` on. The numbers before them are
    /// not valid yet.
    fn alloc_after(first: usize, len: usize) -> Option<Self> {
        let list = pmm::alloc_contiguous(len.div_ceil(FRAMES_PER_LIST_PAGE))?;
        let mut frames = Self {
            list: list.as_usize(),
            len: first,
        };
        while frames.len < len {
            let Some(frame) = pmm::alloc_zeroed_frame() else {
                frames.free_from(first, len);
                return None;
            };
            // SAFETY: the list has room for `len` numbers and nobody else uses it yet.
            unsafe { *frames.entry(frames.len) = frame.frame_index() as u32 };
            frames.len += 1;
        }
        Some(frames)
    }

    fn entry(&self, i: usize) -> *mut u32 {
        (phys_to_virt(self.list) as *mut u32).wrapping_add(i)
    }

    fn iter(self) -> impl Iterator<Item = PhysAddr> {
        // SAFETY: the first `len` entries are initialized.
        (0..self.len).map(move |i| PhysAddr::from_frame_index(unsafe { *self.entry(i) } as usize))
    }

    /// Frees the frames and the list, which was allocated for `capacity` numbers.
    fn free(self, capacity: usize) {
        self.free_from(0, capacity);
    }

    /// As [`Self::free`], but the frames before number `first` stay.
    fn free_from(self, first: usize, capacity: usize) {
        for frame in self.iter().skip(first) {
            pmm::free_frame(frame).expect("shared frame was allocated");
        }
        let list = PhysAddr(self.list as u64);
        pmm::free_contiguous(list, capacity.div_ceil(FRAMES_PER_LIST_PAGE));
    }
}

/// Creates a region mapped in the caller and returns its ID and address.
pub fn create(me: Current, bytes: usize) -> Result<(usize, usize), isize> {
    let pages = bytes.div_ceil(PAGE_SIZE);
    if pages == 0 || pages > MAX_PAGES {
        return Err(errno::EINVAL);
    }
    swap::make_room(pages);
    // Zeroing takes long, so it happens before interrupts are blocked by the lock.
    let frames = FrameList::alloc(pages).ok_or(errno::ENOMEM)?;
    let created = {
        let mut table = TABLE.lock();
        let id = table.last_id % i32::MAX as u32 + 1;
        let slot = table.regions.iter().position(|r| r.id == 0);
        slot.ok_or(errno::ENOMEM).and_then(|slot| {
            let address = map_frames(me, frames, pages, 0)?;
            let mut region = Region {
                id,
                owner: me.pid,
                bytes,
                frames,
                allowed: [0; MAX_PEERS],
                mappings: [None; MAX_MAPPINGS],
                dma_pinned: false,
            };
            region.mappings[0] = Some(Mapping {
                pid: me.pid,
                address,
                pages,
                count: 1,
            });
            table.regions[slot] = region;
            table.last_id = id;
            Ok((id as usize, address))
        })
    };
    if created.is_err() {
        frames.free(pages);
    }
    created
}

/// Lets process `peer` map a region of the caller.
pub fn allow(me: Current, id: usize, peer: u64) -> Result<(), isize> {
    let mut table = TABLE.lock();
    let region = table.get(id)?;
    if region.owner != me.pid {
        return Err(errno::EPERM);
    }
    if !region.allowed.contains(&peer) {
        let free = region.allowed.iter_mut().find(|p| **p == 0);
        *free.ok_or(errno::ENOMEM)? = peer;
    }
    Ok(())
}

/// Makes a region of the caller larger. The mappings stay as they are.
pub fn grow(me: Current, id: usize, bytes: usize) -> Result<(), isize> {
    let pages = bytes.div_ceil(PAGE_SIZE);
    if pages > MAX_PAGES {
        return Err(errno::EINVAL);
    }
    let old = {
        let mut table = TABLE.lock();
        let region = table.get(id)?;
        if region.owner != me.pid {
            return Err(errno::EPERM);
        }
        if pages <= region.frames.len {
            region.bytes = region.bytes.max(bytes);
            return Ok(());
        }
        region.frames
    };
    swap::make_room(pages - old.len);
    // As in `create`, without the lock.
    let new = FrameList::alloc_after(old.len, pages).ok_or(errno::ENOMEM)?;
    let grown = {
        let mut table = TABLE.lock();
        match table.get(id) {
            // Another thread of the caller may have changed it meanwhile.
            Ok(region) if region.owner == me.pid && region.frames.list == old.list => {
                for i in 0..old.len {
                    // SAFETY: the old list has `old.len` numbers and the new one has room for more.
                    unsafe { *new.entry(i) = *old.entry(i) };
                }
                region.frames = new;
                region.bytes = bytes;
                true
            }
            _ => false,
        }
    };
    if !grown {
        new.free_from(old.len, pages);
        return Err(errno::EAGAIN);
    }
    // Only the list: its frames are in the new one.
    old.free_from(old.len, old.len);
    Ok(())
}

/// Maps a region into the caller and returns its address and size.
pub fn map(me: Current, id: usize) -> Result<(usize, usize), isize> {
    let (address, bytes) = map_part(me, id, 0, 0)?;
    Ok((address, bytes))
}

/// Maps `pages` pages of a region, or all with 0, at the address `at`, or anywhere with 0.
pub fn map_at(me: Current, id: usize, at: usize, pages: usize) -> Result<usize, isize> {
    map_part(me, id, at, pages).map(|(address, _)| address)
}

fn map_part(me: Current, id: usize, at: usize, pages: usize) -> Result<(usize, usize), isize> {
    let mut table = TABLE.lock();
    let region = table.get(id)?;
    if region.owner != me.pid && !region.allowed.contains(&me.pid) {
        return Err(errno::EPERM);
    }
    let frames = region.frames;
    let pages = if pages == 0 { frames.len } else { pages };
    if pages > frames.len {
        return Err(errno::EINVAL);
    }
    let mut mappings = region.mappings.iter_mut().flatten();
    let fits = |m: &&mut Mapping| {
        m.pid == me.pid && m.count > 0 && m.pages == pages && (at == 0 || m.address == at)
    };
    if let Some(known) = mappings.find(fits) {
        known.count = known.count.checked_add(1).ok_or(errno::ENOMEM)?;
        return Ok((known.address, region.bytes));
    }
    let free = region.mappings.iter_mut().find(|m| m.is_none());
    let free = free.ok_or(errno::ENOMEM)?;
    let address = map_frames(me, frames, pages, at)?;
    *free = Some(Mapping {
        pid: me.pid,
        address,
        pages,
        count: 1,
    });
    Ok((address, region.bytes))
}

/// Takes back one `create` or `map` of the caller. The last user frees the region.
pub fn unmap(me: Current, id: usize) -> Result<(), isize> {
    unmap_at(me, id, 0)
}

/// As [`unmap`], for the mapping at `address`, or any with 0.
pub fn unmap_at(me: Current, id: usize, address: usize) -> Result<(), isize> {
    let leaving = {
        let mut table = TABLE.lock();
        let mut slots = table.regions.iter_mut().enumerate();
        let found = slots.find(|(_, r)| r.id != 0 && r.id as usize == id);
        let (slot, region) = found.ok_or(errno::ENOENT)?;
        let mine = |m: &&mut Mapping| {
            m.pid == me.pid && m.count > 0 && (address == 0 || m.address == address)
        };
        let mut mappings = region.mappings.iter_mut().flatten();
        let mapping = mappings.find(mine).ok_or(errno::ENOENT)?;
        mapping.count -= 1;
        if mapping.count > 0 {
            return Ok(());
        }
        let address = mapping.address;
        Leaving::begin(me, slot, region, |m| m.address == address)
    };
    leaving.finish(me);
    Ok(())
}

/// Writes page numbers of a region that the caller has mapped, beginning with page `first`.
pub fn pages(me: Current, id: usize, first: usize, to: &mut [u32]) -> Result<usize, isize> {
    let mut table = TABLE.lock();
    let region = table.get(id)?;
    if !region.mappings.iter().flatten().any(|m| m.pid == me.pid) {
        return Err(errno::EPERM);
    }
    region.dma_pinned = true;
    let frames = region.frames.iter().skip(first);
    let pages = to.iter_mut().zip(frames);
    Ok(pages
        .map(|(to, frame)| *to = frame.frame_index() as u32)
        .count())
}

/// Bytes of the regions that a process has made.
pub fn made_by(pid: u64) -> usize {
    let table = TABLE.lock();
    let own = table.regions.iter().filter(|r| r.id != 0 && r.owner == pid);
    own.map(|region| region.bytes).sum()
}

/// Unmaps all regions of an exiting process.
pub fn release(me: Current) {
    for slot in 0..MAX_REGIONS {
        let leaving = {
            let mut table = TABLE.lock();
            let region = &mut table.regions[slot];
            for peer in region.allowed.iter_mut().filter(|p| **p == me.pid) {
                *peer = 0;
            }
            if region.id == 0 {
                continue;
            }
            Leaving::begin(me, slot, region, |_| true)
        };
        leaving.finish(me);
    }
}

/// Mappings of a region on their way out. Other threads of the process may run on other CPUs, which
/// still know the pages. If the frames or the addresses had a new use before these forget them, the
/// threads would read and write the wrong memory. So the mappings count until then, also for other
/// processes that have the region.
struct Leaving {
    /// The region in [`TABLE`]. The mappings keep it there.
    slot: usize,
    /// Address and pages, at the places that the mappings have in the region.
    places: [Option<(usize, usize)>; MAX_MAPPINGS],
}

impl Leaving {
    /// Takes the mappings of the caller that `which` chooses out of its space.
    #[must_use]
    fn begin(
        me: Current,
        slot: usize,
        region: &mut Region,
        which: impl Fn(&Mapping) -> bool,
    ) -> Self {
        let mut places = [None; MAX_MAPPINGS];
        for (mapping, place) in region.mappings.iter_mut().zip(&mut places) {
            if let Some(mapping) = mapping.as_mut().filter(|m| m.pid == me.pid && which(m)) {
                mapping.count = 0;
                me.space.leave(mapping.address, mapping.pages);
                *place = Some((mapping.address, mapping.pages));
            }
        }
        Self { slot, places }
    }

    /// Has all CPUs forget them, and frees the region if nobody uses it any more. No lock may be held.
    fn finish(self, me: Current) {
        if self.places.iter().all(Option::is_none) {
            return;
        }
        for (address, pages) in self.places.into_iter().flatten() {
            me.space.vacate(address, pages);
        }
        let frames = {
            let mut table = TABLE.lock();
            let region = &mut table.regions[self.slot];
            for (mapping, place) in region.mappings.iter_mut().zip(self.places) {
                if place.is_some() {
                    *mapping = None;
                }
            }
            if region.mappings.iter().any(Option::is_some) {
                return;
            }
            region.id = 0;
            region.frames
        };
        frames.free(frames.len);
    }
}

/// Maps the first `pages` frames at `at`, or anywhere with 0.
fn map_frames(me: Current, frames: FrameList, pages: usize, at: usize) -> Result<usize, isize> {
    let area = if at == 0 {
        SHM_AREA
    } else {
        // `find_free` wants one free page more.
        let end = at.saturating_add((pages + 1) * PAGE_SIZE);
        if !at.is_multiple_of(PAGE_SIZE) || at < SHM_AREA.start || end > SHM_AREA.end {
            return Err(errno::EINVAL);
        }
        at..end
    };
    let start = me
        .space
        .find_free(area.start, area.end, pages)
        .ok_or(errno::ENOMEM)?;
    for (page, frame) in frames.iter().take(pages).enumerate() {
        let address = start + page * PAGE_SIZE;
        if me
            .space
            .map(address, frame, Access::ReadWrite, true)
            .is_none()
        {
            for mapped in 0..page {
                me.space.unmap(start + mapped * PAGE_SIZE);
            }
            return Err(errno::ENOMEM);
        }
    }
    Ok(start)
}
