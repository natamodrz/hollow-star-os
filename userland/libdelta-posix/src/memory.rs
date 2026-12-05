//! `malloc` and the others: blocks with their size in front, and a list of free ones.

use core::ffi::c_void;
use core::ptr::{self, null_mut};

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

static mut FREE: *mut Header = null_mut();

/// A free block of at least `size` bytes, taken from the list.
unsafe fn take(size: usize) -> *mut Header {
    // SAFETY: programs have one thread, and the list holds only blocks of this file.
    unsafe {
        let mut link = &raw mut FREE;
        while !(*link).is_null() {
            let block = *link;
            if (*block).size >= size {
                *link = (*block).next;
                // The rest stays free, if it is worth it.
                if (*block).size >= size + HEADER + 64 {
                    let rest = block.cast::<u8>().add(HEADER + size).cast::<Header>();
                    rest.write(Header {
                        size: (*block).size - size - HEADER,
                        next: FREE,
                    });
                    FREE = rest;
                    (*block).size = size;
                }
                return block;
            }
            link = &raw mut (*block).next;
        }
        let bytes = (size + HEADER).max(CHUNK).next_multiple_of(PAGE);
        let Ok(start) = libdelta::vm_allocate(bytes / PAGE) else {
            return null_mut();
        };
        let block = start.cast::<Header>();
        block.write(Header {
            size: bytes - HEADER,
            next: null_mut(),
        });
        // Put it in the list, so that the code above splits it.
        (*block).next = FREE;
        FREE = block;
        take(size)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn malloc(size: usize) -> *mut c_void {
    let size = size.max(1).next_multiple_of(16);
    // SAFETY: see `take`.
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
    // SAFETY: `data` came from `malloc`, so its header lies in front of it.
    unsafe {
        let block = data.cast::<Header>().sub(1);
        (*block).next = FREE;
        FREE = block;
    }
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
