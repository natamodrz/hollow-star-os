//! `malloc` and the others: blocks with their size in front, and lists of free ones by size.

use core::ffi::{CStr, c_char, c_int, c_void};
use core::ptr::{self, null_mut};
use core::sync::atomic::{AtomicBool, Ordering};

use libdelta::delta_abi::{errno as code, vm_prot};
use libdelta::fs;

use crate::{Global, fail, files};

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

/// A large block of at least `size` bytes: a free one, or new memory.
///
/// # Safety
/// The caller must hold [`HEAP_LOCK`].
unsafe fn take_large(size: usize) -> *mut Header {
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
        let Some(bytes) = size.checked_add(HEADER + PAGE - 1) else {
            return null_mut();
        };
        let pages = bytes / PAGE;
        let Ok(start) = libdelta::vm_allocate(pages) else {
            return null_mut();
        };
        let block = start.cast::<Header>();
        block.write(Header {
            size: pages * PAGE - HEADER,
            next: null_mut(),
        });
        block
    }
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
const MAP_FAILED: *mut c_void = usize::MAX as *mut c_void;
const MAX_MAPS: usize = 32;

#[derive(Clone, Copy)]
struct Map {
    ptr: *mut u8,
    len: usize,
    fd: c_int,
    offset: i64,
    shared: bool,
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
    if written < 0 { -1 } else { 0 }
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
    let pages = length.div_ceil(PAGE);
    let Ok(base) = libdelta::vm_allocate(pages) else {
        fail(code::ENOMEM);
        return MAP_FAILED;
    };
    let ptr = base.cast::<u8>();
    // SAFETY: `vm_allocate(pages)` returns `pages * PAGE` writable zero-initialized bytes.
    unsafe { ptr::write_bytes(ptr, 0, pages * PAGE) };

    let anon = flags & MAP_ANONYMOUS != 0 || fd < 0;
    if !anon {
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

    // SAFETY: single-process POSIX table.
    let maps = unsafe { &mut *MAPS.get() };
    if let Some(slot) = maps.iter_mut().find(|s| s.is_none()) {
        *slot = Some(Map {
            ptr,
            len: length,
            fd: if anon { -1 } else { fd },
            offset,
            shared: flags & MAP_SHARED != 0,
        });
    }
    ptr.cast()
}

/// # Safety
/// `address` must be page-aligned and belong to this process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mprotect(address: *mut c_void, length: usize, protection: c_int) -> c_int {
    if address.is_null() || length == 0 {
        return fail(code::EINVAL);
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
    // SAFETY: single-process POSIX table.
    let maps = unsafe { &*MAPS.get() };
    if let Some(map) = maps.iter().flatten().find(|m| m.ptr.cast() == address) {
        return sync_map(map);
    }
    0
}

/// # Safety
/// `address` must be a valid pointer returned by [`mmap`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn munmap(address: *mut c_void, length: usize) -> c_int {
    if address.is_null() || length == 0 {
        return fail(code::EINVAL);
    }
    // SAFETY: single-process POSIX table.
    let maps = unsafe { &mut *MAPS.get() };
    for slot in maps.iter_mut() {
        if let Some(map) = *slot
            && map.ptr.cast() == address
        {
            let _ = sync_map(&map);
            *slot = None;
            break;
        }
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

fn shm_path(name: *const c_char, buf: &mut [u8; 128]) -> Option<*const c_char> {
    if name.is_null() {
        return None;
    }
    // SAFETY: caller passes a NUL-terminated C string.
    let s = unsafe { CStr::from_ptr(name) }.to_str().ok()?;
    let stem = s.trim_start_matches('/');
    if stem.is_empty() || stem.contains('/') || stem.contains("..") {
        return None;
    }
    let prefix = b"/user/.shm/";
    if prefix.len() + stem.len() + 1 > buf.len() {
        return None;
    }
    buf[..prefix.len()].copy_from_slice(prefix);
    buf[prefix.len()..prefix.len() + stem.len()].copy_from_slice(stem.as_bytes());
    buf[prefix.len() + stem.len()] = 0;
    Some(buf.as_ptr().cast())
}

/// # Safety
/// `name` is a NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shm_open(name: *const c_char, oflag: c_int, mode: u32) -> c_int {
    let mut buf = [0u8; 128];
    let Some(path) = shm_path(name, &mut buf) else {
        return fail(code::EINVAL);
    };
    let _ = fs::make_dir("/user/.shm");
    files::open(path, oflag, mode as c_int)
}

/// # Safety
/// `name` is a NUL-terminated C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shm_unlink(name: *const c_char) -> c_int {
    let mut buf = [0u8; 128];
    let Some(path) = shm_path(name, &mut buf) else {
        return fail(code::EINVAL);
    };
    files::unlink(path)
}
