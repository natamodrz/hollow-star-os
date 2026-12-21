//! Memory shared between processes.

use delta_abi::errno;
use hal_core::{PAGE_SIZE, PhysAddr};

use crate::arch::paging::Access;
use crate::mem::{phys_to_virt, pmm};
use crate::proc::{Current, SHM_AREA};
use crate::sync::IrqSpinLock;

const MAX_REGIONS: usize = 160;
/// Processes per region.
const MAX_PEERS: usize = 8;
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
    mappings: [Option<Mapping>; MAX_PEERS],
}

#[derive(Clone, Copy)]
struct Mapping {
    pid: u64,
    address: usize,
    /// How often the process has mapped it. It stays until it was unmapped as often, so that a server
    /// can use one region for two requests.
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
        mappings: [None; MAX_PEERS],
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
        let list = pmm::alloc_contiguous(len.div_ceil(FRAMES_PER_LIST_PAGE))?;
        let mut frames = Self {
            list: list.as_usize(),
            len: 0,
        };
        while frames.len < len {
            let Some(frame) = pmm::alloc_zeroed_frame() else {
                frames.free(len);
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
        for frame in self.iter() {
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
    // Zeroing takes long, so it happens before interrupts are blocked by the lock.
    let frames = FrameList::alloc(pages).ok_or(errno::ENOMEM)?;
    let created = {
        let mut table = TABLE.lock();
        let id = table.last_id % i32::MAX as u32 + 1;
        let slot = table.regions.iter().position(|r| r.id == 0);
        slot.ok_or(errno::ENOMEM).and_then(|slot| {
            let address = map_frames(me, frames)?;
            let mut region = Region {
                id,
                owner: me.pid,
                bytes,
                frames,
                allowed: [0; MAX_PEERS],
                mappings: [None; MAX_PEERS],
            };
            region.mappings[0] = Some(Mapping {
                pid: me.pid,
                address,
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

/// Maps a region into the caller and returns its address and size.
pub fn map(me: Current, id: usize) -> Result<(usize, usize), isize> {
    let mut table = TABLE.lock();
    let region = table.get(id)?;
    if region.owner != me.pid && !region.allowed.contains(&me.pid) {
        return Err(errno::EPERM);
    }
    let mut mappings = region.mappings.iter_mut().flatten();
    if let Some(known) = mappings.find(|m| m.pid == me.pid) {
        known.count = known.count.checked_add(1).ok_or(errno::ENOMEM)?;
        return Ok((known.address, region.bytes));
    }
    let frames = region.frames;
    let free = region.mappings.iter_mut().find(|m| m.is_none());
    let free = free.ok_or(errno::ENOMEM)?;
    let address = map_frames(me, frames)?;
    *free = Some(Mapping {
        pid: me.pid,
        address,
        count: 1,
    });
    Ok((address, region.bytes))
}

/// Takes back one `create` or `map` of the caller. The last user frees the region.
pub fn unmap(me: Current, id: usize) -> Result<(), isize> {
    let frames = {
        let mut table = TABLE.lock();
        let region = table.get(id)?;
        let mut mappings = region.mappings.iter_mut().flatten();
        let mapping = mappings.find(|m| m.pid == me.pid).ok_or(errno::ENOENT)?;
        mapping.count -= 1;
        if mapping.count > 0 {
            return Ok(());
        }
        unmap_region(me, region)
    };
    if let Some(frames) = frames {
        frames.free(frames.len);
    }
    Ok(())
}

/// Writes page numbers of a region that the caller has mapped, beginning with page `first`.
pub fn pages(me: Current, id: usize, first: usize, to: &mut [u32]) -> Result<usize, isize> {
    let mut table = TABLE.lock();
    let region = table.get(id)?;
    if !region.mappings.iter().flatten().any(|m| m.pid == me.pid) {
        return Err(errno::EPERM);
    }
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
        let frames = {
            let mut table = TABLE.lock();
            let region = &mut table.regions[slot];
            for peer in region.allowed.iter_mut().filter(|p| **p == me.pid) {
                *peer = 0;
            }
            if region.id == 0 {
                None
            } else {
                unmap_region(me, region)
            }
        };
        if let Some(frames) = frames {
            frames.free(frames.len);
        }
    }
}

/// Returns the frames to free if nobody uses the region any more.
fn unmap_region(me: Current, region: &mut Region) -> Option<FrameList> {
    let mine = |m: &mut Mapping| m.pid == me.pid;
    for mapping in &mut region.mappings {
        if let Some(Mapping { address, .. }) = mapping.take_if(mine) {
            for page in 0..region.frames.len {
                me.space.unmap(address + page * PAGE_SIZE);
            }
        }
    }
    if region.mappings.iter().any(Option::is_some) {
        return None;
    }
    region.id = 0;
    Some(region.frames)
}

fn map_frames(me: Current, frames: FrameList) -> Result<usize, isize> {
    let start = me
        .space
        .find_free(SHM_AREA.start, SHM_AREA.end, frames.len)
        .ok_or(errno::ENOMEM)?;
    for (page, frame) in frames.iter().enumerate() {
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
