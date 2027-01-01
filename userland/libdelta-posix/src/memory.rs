//! `malloc` and the others: blocks with their size in front, and lists of free ones by size.
//! `mmap`: `MAP_SHARED` is really shared for `memfd_create`, `shm_open` and `MAP_ANONYMOUS`; a
//! mapped file is a copy that `msync` and `munmap` write back.

use core::ffi::{CStr, c_char, c_int, c_uint, c_void};
use core::ptr::{self, null_mut};
use core::slice;
use core::sync::atomic::{AtomicBool, Ordering};

use libdelta::delta_abi::{
    IPC_MAX_DATA, MEMORY_CREATE, MEMORY_EMPTY, MEMORY_NEW, MEMORY_SEALABLE, MSG_MEMORY_MAP,
    MSG_MEMORY_OPEN, MSG_MEMORY_SEAL, MSG_MEMORY_SEEK, MSG_MEMORY_SIZE, MSG_MEMORY_UNLINK,
    MSG_MEMORY_UNMAP, errno as code, vm_prot,
};

use crate::files::Fd;
use crate::{Global, fail, files, pipe};

/// In front of every block. Blocks are multiples of 16 bytes.
#[repr(C, align(16))]
struct Header {
    size: usize,
    /// Next free block.
    next: *mut Header,
}

const HEADER: usize = size_of::<Header>();
const PAGE: usize = 4096;
/// Asked from the system at once, at least.
const CHUNK: usize = 64 * 1024;

static HEAP_LOCK: AtomicBool = AtomicBool::new(false);
/// Free blocks by size, so that `malloc` does not search through all of them.
static mut FREE: [*mut Header; CLASSES] = [null_mut(); CLASSES];
/// The rest of the memory asked from the system last, from which small blocks are cut.
static mut REST: *mut Header = null_mut();
/// Bytes asked from the system, and those that were given back since [`join`] ran last.
static mut HEAP: usize = 0;
static mut GIVEN: usize = 0;

/// Blocks up to this size have a class for every 16 bytes, larger ones four for every doubling.
const FINE: usize = 1024;
const FINE_CLASSES: usize = FINE / 16;
const CLASSES: usize = FINE_CLASSES + (usize::BITS as usize - FINE.ilog2() as usize) * 4;
/// Larger blocks keep their exact size instead of that of their class, to waste no memory.
const ROUNDED: usize = 64 * 1024;

/// The class of a free block: the last one whose size is not above `size` (16 or more).
const fn class_of(size: usize) -> usize {
    if size <= FINE {
        return size / 16 - 1;
    }
    let doubling = size.ilog2() as usize;
    let quarter = (size >> (doubling - 2)) & 3;
    FINE_CLASSES - 1 + (doubling - FINE.ilog2() as usize) * 4 + quarter
}

/// The size a block for `size` bytes gets: every free block of its class is large enough.
const fn rounded(size: usize) -> usize {
    if size > ROUNDED {
        return size.next_multiple_of(16);
    }
    let size = if size == 0 { 1 } else { size }.next_multiple_of(16);
    if size <= FINE {
        return size;
    }
    size.next_multiple_of(1 << (size.ilog2() - 2))
}

struct HeapGuard;

impl HeapGuard {
    fn lock() -> Self {
        while HEAP_LOCK
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            libdelta::yield_now();
        }
        Self
    }
}

impl Drop for HeapGuard {
    fn drop(&mut self) {
        HEAP_LOCK.store(false, Ordering::Release);
    }
}

// The block of every class that `malloc` uses must be large enough for the sizes rounded to it.
const _: () = {
    let mut size = 1;
    while size <= ROUNDED {
        let block = rounded(size);
        assert!(block >= size && block <= size + size / 4 + 16);
        // Anything in a class is at least as large as its smallest block.
        assert!(block == 16 || class_of(block - 16) < class_of(block));
        size += 16;
    }
    assert!(class_of(usize::MAX) < CLASSES);
};

/// Puts a block into the list of its class.
///
/// # Safety
/// The caller must hold [`HEAP_LOCK`], and nothing may use the block any more.
unsafe fn give(block: *mut Header) {
    // SAFETY: caller holds `HEAP_LOCK`; the block has a header with its size.
    unsafe {
        GIVEN = GIVEN.saturating_add((*block).size);
        let class = class_of((*block).size);
        (*block).next = FREE[class];
        FREE[class] = block;
    }
}

/// Shortens a block to `size` bytes if a useful block is left; that one is returned.
///
/// # Safety
/// The block belongs to the caller and has at least `size` bytes (a multiple of 16).
unsafe fn split(block: *mut Header, size: usize, worth: usize) -> Option<*mut Header> {
    // SAFETY: the rest lies inside the block, behind its first `size` bytes.
    unsafe {
        if (*block).size < size + HEADER + worth {
            return None;
        }
        let rest = block.cast::<u8>().add(HEADER + size).cast::<Header>();
        rest.write(Header {
            size: (*block).size - size - HEADER,
            next: null_mut(),
        });
        (*block).size = size;
        Some(rest)
    }
}

/// Sorts a list of blocks by their addresses.
///
/// # Safety
/// The caller must hold [`HEAP_LOCK`], and the blocks belong to it.
unsafe fn sort(mut list: *mut Header) -> *mut Header {
    // `runs[i]` is null or a sorted list of 2^i blocks; the last one may have more.
    let mut runs = [null_mut::<Header>(); 32];
    // SAFETY: every block is in one list only, and has a header.
    unsafe {
        let merge = |mut a: *mut Header, mut b: *mut Header| {
            let mut first = null_mut();
            let mut link = &raw mut first;
            while !a.is_null() && !b.is_null() {
                let least = if a < b { &mut a } else { &mut b };
                *link = *least;
                link = &raw mut (**least).next;
                *least = (**least).next;
            }
            *link = if a.is_null() { b } else { a };
            first
        };
        while !list.is_null() {
            let mut run = list;
            list = (*list).next;
            (*run).next = null_mut();
            let mut i = 0;
            while i + 1 < runs.len() && !runs[i].is_null() {
                run = merge(core::mem::take(&mut runs[i]), run);
                i += 1;
            }
            runs[i] = merge(runs[i], run);
        }
        runs.into_iter().fold(null_mut(), merge)
    }
}

/// Makes one block of free blocks that lie behind each other. Without this, a program that takes and
/// gives blocks of changing sizes cuts its large ones into ever smaller parts and needs new memory
/// forever.
///
/// # Safety
/// The caller must hold [`HEAP_LOCK`].
unsafe fn join() {
    // SAFETY: caller holds `HEAP_LOCK`, and the lists hold only free blocks with a header.
    unsafe {
        let mut all = null_mut();
        let lists = &raw mut FREE;
        for class in &mut *lists {
            let mut list = core::mem::take(class);
            while !list.is_null() {
                let block = list;
                list = (*block).next;
                (*block).next = all;
                all = block;
            }
        }
        let mut list = sort(all);
        while !list.is_null() {
            let block = list;
            list = (*block).next;
            while !list.is_null() && block.cast::<u8>().add(HEADER + (*block).size) == list.cast() {
                (*block).size += HEADER + (*list).size;
                list = (*list).next;
            }
            give(block);
        }
        GIVEN = 0;
    }
}

/// A large block of at least `size` bytes: a free one, or new memory.
///
/// # Safety
/// The caller must hold [`HEAP_LOCK`].
unsafe fn take_large(size: usize) -> *mut Header {
    // SAFETY: the caller's promise.
    unsafe {
        let mut block = take_free(size);
        // Not each time, as it looks at all free blocks.
        if block.is_null() && GIVEN >= size.max(HEAP / 8).max(CHUNK) {
            join();
            block = take_free(size);
        }
        if !block.is_null() {
            return block;
        }
        let Some(bytes) = size.checked_add(HEADER + PAGE - 1) else {
            return null_mut();
        };
        let pages = bytes / PAGE;
        let Ok(start) = libdelta::vm_allocate(pages) else {
            join();
            return take_free(size);
        };
        HEAP += pages * PAGE;
        let block = start.cast::<Header>();
        block.write(Header {
            size: pages * PAGE - HEADER,
            next: null_mut(),
        });
        block
    }
}

/// A free block of at least `size` bytes, or null.
///
/// # Safety
/// The caller must hold [`HEAP_LOCK`].
unsafe fn take_free(size: usize) -> *mut Header {
    // SAFETY: caller holds `HEAP_LOCK`, and the lists hold only blocks of this file.
    unsafe {
        let own = class_of(size);
        for class in own..CLASSES {
            let mut link = (&raw mut FREE).cast::<*mut Header>().add(class);
            // Blocks of the same class can be a little too small, those of higher ones never.
            while !(*link).is_null() {
                let block = *link;
                if (*block).size >= size {
                    *link = (*block).next;
                    if let Some(rest) = split(block, size, PAGE) {
                        give(rest);
                    }
                    return block;
                }
                link = &raw mut (*block).next;
            }
        }
    }
    null_mut()
}

/// A block of at least `size` bytes ([`rounded`]), or null.
///
/// # Safety
/// The caller must hold [`HEAP_LOCK`].
unsafe fn take(size: usize) -> *mut Header {
    // SAFETY: caller holds `HEAP_LOCK`, and the lists hold only blocks of this file.
    unsafe {
        if size > ROUNDED {
            return take_large(size);
        }
        let class = class_of(size);
        let block = FREE[class];
        if !block.is_null() {
            FREE[class] = (*block).next;
            return block;
        }
        if REST.is_null() || (*REST).size < size {
            if !REST.is_null() {
                give(REST);
            }
            REST = take_large((size + HEADER).max(CHUNK) - HEADER);
            if REST.is_null() {
                return null_mut();
            }
        }
        let block = REST;
        REST = split(block, size, 16).unwrap_or_default();
        block
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn malloc(size: usize) -> *mut c_void {
    if size > isize::MAX as usize {
        return null_mut();
    }
    let size = rounded(size);
    let _guard = HeapGuard::lock();
    // SAFETY: `HEAP_LOCK` is held for the duration of `take`.
    let block = unsafe { take(size) };
    if block.is_null() {
        return null_mut();
    }
    // SAFETY: the block has room for its header and `size` bytes.
    unsafe { block.add(1).cast() }
}

#[unsafe(no_mangle)]
pub extern "C" fn free(data: *mut c_void) {
    if data.is_null() {
        return;
    }
    let _guard = HeapGuard::lock();
    // SAFETY: `HEAP_LOCK` is held and `data` came from `malloc`, so its header lies in front of it.
    unsafe { give(data.cast::<Header>().sub(1)) };
}

#[unsafe(no_mangle)]
pub extern "C" fn calloc(count: usize, size: usize) -> *mut c_void {
    let Some(bytes) = count.checked_mul(size) else {
        return null_mut();
    };
    let data = malloc(bytes);
    if !data.is_null() {
        // SAFETY: `malloc` gave at least `bytes` bytes.
        unsafe { ptr::write_bytes(data.cast::<u8>(), 0, bytes) };
    }
    data
}

#[unsafe(no_mangle)]
pub extern "C" fn realloc(data: *mut c_void, size: usize) -> *mut c_void {
    if data.is_null() {
        return malloc(size);
    }
    // SAFETY: `data` came from `malloc`.
    let old = unsafe { (*data.cast::<Header>().sub(1)).size };
    if old >= size {
        return data;
    }
    let new = malloc(size);
    if !new.is_null() {
        // SAFETY: both blocks have at least `old` bytes and do not overlap.
        unsafe { ptr::copy_nonoverlapping(data.cast::<u8>(), new.cast::<u8>(), old) };
        free(data);
    }
    new
}

const PROT_READ: c_int = 1;
const PROT_WRITE: c_int = 2;
const PROT_EXEC: c_int = 4;
const MAP_SHARED: c_int = 0x01;
const MAP_ANONYMOUS: c_int = 0x20;
pub const MAP_FAILED: *mut c_void = usize::MAX as *mut c_void;
const MAX_MAPS: usize = if cfg!(target_pointer_width = "64") {
    1024
} else {
    64
};

#[derive(Clone, Copy)]
struct Map {
    ptr: *mut u8,
    len: usize,
    fd: c_int,
    offset: i64,
    shared: bool,
    /// Really shared, not a copy.
    memory: Option<Mapped>,
}

/// Shared memory of `svc.pipe` that is mapped here.
#[derive(Clone, Copy)]
struct Mapped {
    /// Its number in `svc.pipe`.
    id: u32,
    shm: usize,
    start: *mut u8,
    pages: usize,
}

impl Mapped {
    /// Maps the memory `id` at the address `at`, or anywhere with null. Also returns its size.
    fn new(id: u32, at: *mut u8) -> Result<(Self, usize), isize> {
        let reply = pipe::call(MSG_MEMORY_MAP, id, &[])?;
        let (shm, size) = (
            pipe::word(&reply, 0) as usize,
            pipe::long(&reply, 4) as usize,
        );
        let pages = pipe::word(&reply, 12) as usize;
        match libdelta::shm_map_at(shm, at as usize, pages) {
            Ok(start) => {
                let mapped = Self {
                    id,
                    shm,
                    start,
                    pages,
                };
                Ok((mapped, size))
            }
            Err(error) => {
                let _ = pipe::call(MSG_MEMORY_UNMAP, id, &[]);
                Err(error)
            }
        }
    }

    /// # Safety
    /// Nothing uses the memory at this address any more.
    unsafe fn end(self) {
        // SAFETY: the caller's promise.
        let _ = unsafe { libdelta::shm_unmap_at(self.shm, self.start) };
        let _ = pipe::call(MSG_MEMORY_UNMAP, self.id, &[]);
    }
}

/// Number of new memory: without a name, or that called `name`.
pub fn open_memory(name: &[u8], flags: u32) -> Result<u32, isize> {
    let mut data = [0; IPC_MAX_DATA];
    let len = 4 + name.len();
    data[..4].copy_from_slice(&flags.to_le_bytes());
    data.get_mut(4..len)
        .ok_or(code::EINVAL)?
        .copy_from_slice(name);
    pipe::call(MSG_MEMORY_OPEN, 0, &data[..len]).map(|reply| reply.flags)
}

/// New shared memory with `len` bytes, which `fill` writes.
pub fn filled(len: usize, fill: impl FnOnce(&mut [u8])) -> Result<u32, isize> {
    let id = open_memory(&[], MEMORY_CREATE)?;
    match size(id, Some(len as u64)).and_then(|_| Mapped::new(id, null_mut())) {
        Ok((mapped, _)) => {
            // SAFETY: the memory has `len` bytes and only this program knows it; the mapping ends
            // after the last use.
            unsafe {
                fill(slice::from_raw_parts_mut(mapped.start, len));
                mapped.end();
            }
            Ok(id)
        }
        Err(error) => {
            pipe::close(id, false);
            Err(error)
        }
    }
}

/// A copy of what is in shared memory, which this program then no longer uses.
pub fn taken(id: u32) -> Option<&'static [u8]> {
    let (mapped, len) = Mapped::new(id, null_mut()).ok()?;
    let copy = malloc(len.max(1)).cast::<u8>();
    // SAFETY: the memory and the copy have `len` bytes, and the mapping ends after the last use.
    // The copy is never freed.
    let copy = unsafe {
        if !copy.is_null() {
            copy.copy_from_nonoverlapping(mapped.start, len);
        }
        mapped.end();
        (!copy.is_null()).then(|| slice::from_raw_parts(copy, len))
    };
    pipe::close(id, false);
    copy
}

/// The size of shared memory, after changing it to `new` if given.
pub fn size(id: u32, new: Option<u64>) -> Result<u64, isize> {
    let bytes = new.unwrap_or(0).to_le_bytes();
    let data = if new.is_some() { &bytes[..] } else { &[] };
    pipe::call(MSG_MEMORY_SIZE, id, data).map(|reply| pipe::long(&reply, 0))
}

pub fn seek(id: u32, offset: i64, whence: c_int) -> Result<i64, isize> {
    let mut data = [0; 12];
    data[..4].copy_from_slice(&whence.to_le_bytes());
    data[4..].copy_from_slice(&offset.to_le_bytes());
    pipe::call(MSG_MEMORY_SEEK, id, &data).map(|reply| pipe::long(&reply, 0) as i64)
}

/// Adds seals (`F_SEAL_*`) and returns all.
pub fn seal(id: u32, more: u32) -> Result<u32, isize> {
    let reply = pipe::call(MSG_MEMORY_SEAL, id, &more.to_le_bytes())?;
    Ok(pipe::word(&reply, 0))
}

/// `ftruncate` for shared memory (`src/c/files_at.c`): 1 if `fd` is something else.
#[unsafe(no_mangle)]
pub extern "C" fn __delta_resize_memory(fd: c_int, length: i64) -> c_int {
    let Some(Fd::Memory { id }) = files::get(fd) else {
        return 1;
    };
    match u64::try_from(length)
        .map_err(|_| code::EINVAL)
        .and_then(|length| size(id, Some(length)))
    {
        Ok(_) => 0,
        Err(error) => fail(error),
    }
}

/// Memory without a name that other programs can map when they get the descriptor.
#[unsafe(no_mangle)]
pub extern "C" fn memfd_create(_name: *const c_char, flags: c_uint) -> c_int {
    const MFD_CLOEXEC: c_uint = 1;
    const MFD_ALLOW_SEALING: c_uint = 2;
    let sealable = match flags & MFD_ALLOW_SEALING {
        0 => 0,
        _ => MEMORY_SEALABLE,
    };
    match open_memory(&[], MEMORY_CREATE | sealable) {
        Ok(id) => files::add_or_close(Fd::Memory { id }, flags & MFD_CLOEXEC != 0),
        Err(error) => fail(error),
    }
}

/// Runs `what` with the list of maps, while no other thread changes it.
fn with_maps<T>(what: impl FnOnce(&mut [Option<Map>; MAX_MAPS]) -> T) -> T {
    let _guard = HeapGuard::lock();
    // SAFETY: `HEAP_LOCK` is held, and `what` does not come back here.
    what(unsafe { MAPS.get() })
}

/// The memory that the copy of this program maps too.
fn shared_maps() -> impl Iterator<Item = u32> {
    (0..MAX_MAPS).filter_map(|place| with_maps(|maps| Some(maps[place]?.memory?.id)))
}

/// Keeps shared memory for the copy, even if this program ends first.
pub fn before_fork() {
    shared_maps().for_each(|id| pipe::share(id, false));
}

pub fn fork_failed() {
    shared_maps().for_each(|id| pipe::close(id, false));
}

/// Maps the shared memory again in the copy, at the same addresses.
pub fn forked() {
    // Another thread of the original may have had the lock.
    HEAP_LOCK.store(false, Ordering::Relaxed);
    // SAFETY: the copy has one thread.
    for place in unsafe { MAPS.get() } {
        let Some((map, old)) = place.as_ref().and_then(|map| Some((*map, map.memory?))) else {
            continue;
        };
        let again = pipe::call(MSG_MEMORY_MAP, old.id, &[])
            .and_then(|_| libdelta::shm_map_at(old.shm, old.start as usize, old.pages));
        *place = again.is_ok().then_some(map);
        pipe::close(old.id, false);
    }
}

static MAPS: Global<[Option<Map>; MAX_MAPS]> = Global::new([None; MAX_MAPS]);

fn to_vm_prot(prot: c_int) -> usize {
    let mut flags = 0usize;
    if prot & PROT_READ != 0 {
        flags |= vm_prot::READ;
    }
    if prot & PROT_WRITE != 0 {
        flags |= vm_prot::WRITE;
    }
    if prot & PROT_EXEC != 0 && prot & PROT_WRITE == 0 {
        flags |= vm_prot::EXEC;
    }
    flags
}

fn sync_map(map: &Map) -> c_int {
    if !map.shared || map.fd < 0 {
        return 0;
    }
    let saved = files::lseek(map.fd, 0, 1);
    if saved < 0 {
        return -1;
    }
    if files::lseek(map.fd, map.offset, 0) < 0 {
        let _ = files::lseek(map.fd, saved, 0);
        return -1;
    }
    let written = files::write(map.fd, map.ptr.cast(), map.len);
    let _ = files::lseek(map.fd, saved, 0);
    if written < 0 {
        return -1;
    }
    files::settle(map.fd).map_or_else(fail, |()| 0)
}

/// # Safety
/// Returns page-aligned memory allocated via `vm_allocate`, or `MAP_FAILED`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mmap(
    _address: *mut c_void,
    length: usize,
    protection: c_int,
    flags: c_int,
    fd: c_int,
    offset: i64,
) -> *mut c_void {
    if length == 0 || offset < 0 {
        fail(code::EINVAL);
        return MAP_FAILED;
    }
    let memory = match files::get(fd) {
        Some(Fd::Memory { id }) if flags & MAP_ANONYMOUS == 0 => Some(id),
        _ => None,
    };
    if flags & MAP_SHARED != 0 && (memory.is_some() || flags & MAP_ANONYMOUS != 0) {
        return match map_shared(memory, length, offset) {
            Ok(start) => start.cast(),
            Err(error) => {
                fail(error);
                MAP_FAILED
            }
        };
    }
    let pages = length.div_ceil(PAGE);
    let Ok(base) = libdelta::vm_allocate(pages) else {
        fail(code::ENOMEM);
        return MAP_FAILED;
    };
    let ptr = base.cast::<u8>();
    // SAFETY: `vm_allocate(pages)` returns `pages * PAGE` writable zero-initialized bytes.
    unsafe { ptr::write_bytes(ptr, 0, pages * PAGE) };

    let anon = flags & MAP_ANONYMOUS != 0 || fd < 0;
    if let Some(id) = memory {
        // A private copy, which does not move the common place.
        let (mapped, size) = match Mapped::new(id, null_mut()) {
            Ok(found) => found,
            Err(error) => {
                fail(error);
                return MAP_FAILED;
            }
        };
        let from = (offset as usize).min(size);
        let count = length.min(size - from);
        // SAFETY: `from + count` is within the size, `ptr` has `length` bytes, and the mapping is
        // used only here.
        unsafe {
            ptr.copy_from_nonoverlapping(mapped.start.add(from), count);
            mapped.end();
        }
    } else if !anon {
        let saved = files::lseek(fd, 0, 1);
        if saved < 0 || files::lseek(fd, offset, 0) < 0 {
            fail(code::EBADF);
            return MAP_FAILED;
        }
        let mut got = 0usize;
        while got < length {
            // SAFETY: `ptr.add(got)` lies inside the allocated mapping.
            let dst = unsafe { ptr.add(got) };
            let n = files::read(fd, dst.cast(), length - got);
            if n <= 0 {
                break;
            }
            got += n as usize;
        }
        let _ = files::lseek(fd, saved, 0);
    }

    let prot = to_vm_prot(protection);
    if prot != (vm_prot::READ | vm_prot::WRITE) {
        // SAFETY: `ptr` was allocated via `vm_allocate(pages)` and is page-aligned.
        let _ = unsafe { libdelta::vm_protect(ptr.cast(), pages, prot) };
    }

    let _ = keep(Map {
        ptr,
        len: length,
        fd: if anon || memory.is_some() { -1 } else { fd },
        offset,
        shared: flags & MAP_SHARED != 0,
        memory: None,
    });
    ptr.cast()
}

/// Puts a map into the list, or returns `ENOMEM`.
fn keep(map: Map) -> Result<(), isize> {
    with_maps(|maps| {
        *maps.iter_mut().find(|s| s.is_none()).ok_or(code::ENOMEM)? = Some(map);
        Ok(())
    })
}

/// Maps the shared memory `id`, or new memory that only copies of this program get (`fork`).
pub fn map_shared(id: Option<u32>, length: usize, offset: i64) -> Result<*mut u8, isize> {
    let offset = usize::try_from(offset).map_err(|_| code::EINVAL)?;
    let end = offset.checked_add(length).ok_or(code::EINVAL)?;
    if !offset.is_multiple_of(PAGE) {
        return Err(code::EINVAL);
    }
    let mapped = match id {
        Some(id) => Mapped::new(id, null_mut()),
        None => open_memory(&[], MEMORY_CREATE).and_then(|id| {
            let mapped = size(id, Some(length as u64)).and_then(|_| Mapped::new(id, null_mut()));
            // The mapping keeps it.
            pipe::close(id, false);
            mapped
        }),
    };
    let (mapped, _) = mapped?;
    let ptr = mapped.start.wrapping_add(offset);
    let kept = match end.div_ceil(PAGE) <= mapped.pages {
        true => keep(Map {
            ptr,
            len: length,
            fd: -1,
            offset: offset as i64,
            shared: true,
            memory: Some(mapped),
        }),
        // There is nothing behind the end.
        false => Err(code::EINVAL),
    };
    if let Err(error) = kept {
        // SAFETY: nobody knows the address yet.
        unsafe { mapped.end() };
        return Err(error);
    }
    Ok(ptr)
}

/// Makes a map longer or shorter; it may move.
///
/// # Safety
/// `address` came from [`mmap`], and nothing uses the old address after a move.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mremap(
    address: *mut c_void,
    old_length: usize,
    new_length: usize,
    flags: c_int,
) -> *mut c_void {
    const MREMAP_MAYMOVE: c_int = 1;
    let failed = |error| {
        fail(error);
        MAP_FAILED
    };
    if new_length == 0 {
        return failed(code::EINVAL);
    }
    let known = with_maps(|maps| {
        let mut maps = maps.iter_mut().flatten();
        let map = maps.find(|map| map.ptr.cast() == address)?;
        if new_length <= map.len {
            map.len = new_length;
        }
        Some(*map)
    });
    let Some(map) = known else {
        return failed(code::EINVAL);
    };
    if new_length <= map.len {
        return address;
    }
    if flags & MREMAP_MAYMOVE == 0 {
        return failed(code::ENOMEM);
    }
    let new = match map.memory {
        Some(memory) => match map_shared(Some(memory.id), new_length, map.offset) {
            Ok(new) => new.cast(),
            Err(error) => return failed(error),
        },
        // The copy of a file would lose its place on the disk.
        None if map.fd >= 0 && map.shared => return failed(code::EINVAL),
        None => {
            let (access, kind) = (PROT_READ | PROT_WRITE, MAP_ANONYMOUS);
            // SAFETY: new memory.
            let new = unsafe { mmap(null_mut(), new_length, access, kind, -1, 0) };
            if new == MAP_FAILED {
                return new;
            }
            let count = map.len.min(old_length);
            // SAFETY: both maps have at least `count` bytes, and the new one is separate.
            unsafe { new.copy_from_nonoverlapping(address, count) };
            new
        }
    };
    // SAFETY: the caller's promise.
    unsafe { munmap(address, map.len) };
    new
}

/// # Safety
/// `address` must be page-aligned and belong to this process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mprotect(address: *mut c_void, length: usize, protection: c_int) -> c_int {
    if address.is_null() || length == 0 {
        return fail(code::EINVAL);
    }
    let place = address.cast::<u8>();
    let shared = with_maps(|maps| {
        let mut maps = maps.iter().flatten().filter_map(|map| map.memory);
        maps.any(|m| (m.start..m.start.wrapping_add(m.pages * PAGE)).contains(&place))
    });
    if shared {
        // Shared memory can always be read and written, and never run.
        return match protection & PROT_EXEC {
            0 => 0,
            _ => fail(code::EACCES),
        };
    }
    let pages = length.div_ceil(PAGE);
    // SAFETY: caller guarantees `address` is a valid page-aligned mapping of `pages` pages.
    match unsafe { libdelta::vm_protect(address.cast(), pages, to_vm_prot(protection)) } {
        Ok(()) => 0,
        Err(e) => fail(e),
    }
}

/// # Safety
/// `address` must be a valid pointer returned by [`mmap`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn msync(address: *mut c_void, _length: usize, _flags: c_int) -> c_int {
    if address.is_null() {
        return fail(code::EINVAL);
    }
    let map = with_maps(|maps| {
        let mut maps = maps.iter().flatten();
        maps.find(|m| m.ptr.cast() == address).copied()
    });
    map.map_or(0, |map| sync_map(&map))
}

/// # Safety
/// `address` must be a valid pointer returned by [`mmap`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn munmap(address: *mut c_void, length: usize) -> c_int {
    if address.is_null() || length == 0 {
        return fail(code::EINVAL);
    }
    let map = with_maps(|maps| {
        let this = |map: &mut Map| map.ptr.cast() == address;
        maps.iter_mut().find_map(|place| place.take_if(this))
    });
    match map {
        Some(Map {
            memory: Some(memory),
            ..
        }) => {
            // SAFETY: the caller no longer uses this map.
            unsafe { memory.end() };
        }
        Some(map) => {
            let _ = sync_map(&map);
        }
        None => {}
    }
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn mlock(_address: *const c_void, _length: usize) -> c_int {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn munlock(_address: *const c_void, _length: usize) -> c_int {
    0
}

/// The name of shared memory, with or without `/` in front.
///
/// # Safety
/// `name` is null or ends with zero.
unsafe fn shared_name<'a>(name: *const c_char) -> Result<&'a [u8], isize> {
    if name.is_null() {
        return Err(code::EINVAL);
    }
    // SAFETY: the caller's promise.
    let name = unsafe { CStr::from_ptr(name) }.to_bytes();
    let name = name.strip_prefix(b"/").unwrap_or(name);
    if name.is_empty() || name.contains(&b'/') {
        return Err(code::EINVAL);
    }
    Ok(name)
}

/// Memory that programs of one account find by its name, until [`shm_unlink`].
///
/// # Safety
/// `name` is a NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shm_open(name: *const c_char, oflag: c_int, _mode: u32) -> c_int {
    let mut flags = 0;
    for (wanted, flag) in [
        (files::O_CREAT, MEMORY_CREATE),
        (files::O_EXCL, MEMORY_NEW),
        (files::O_TRUNC, MEMORY_EMPTY),
    ] {
        if oflag & wanted != 0 {
            flags |= flag;
        }
    }
    // SAFETY: the caller's promise.
    match unsafe { shared_name(name) }.and_then(|name| open_memory(name, flags)) {
        Ok(id) => files::add_or_close(Fd::Memory { id }, true),
        Err(error) => fail(error),
    }
}

/// # Safety
/// `name` is a NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shm_unlink(name: *const c_char) -> c_int {
    // SAFETY: the caller's promise.
    let name = match unsafe { shared_name(name) } {
        Ok(name) if name.len() <= IPC_MAX_DATA => name,
        Ok(_) => return fail(code::ENOENT),
        Err(error) => return fail(error),
    };
    match pipe::call(MSG_MEMORY_UNLINK, 0, name) {
        Ok(_) => 0,
        Err(error) => fail(error),
    }
}
