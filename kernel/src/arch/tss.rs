//! Task state segments, one per CPU: the stack for entering Ring 0 and the I/O ports that the
//! running process may use.

use core::ops::Range;

use hal_core::MAX_CPUS;

const HEADER_BYTES: usize = 104;
/// One bit per port, and the mandatory last byte of ones.
const BITMAP_BYTES: usize = 65536 / 8 + 1;
pub const LIMIT: usize = HEADER_BYTES + BITMAP_BYTES - 1;

#[repr(C, align(128))]
struct Tss {
    header: [u32; HEADER_BYTES / 4],
    /// Set bit = port forbidden in Ring 3.
    io_bitmap: [u8; BITMAP_BYTES],
    open_ports: Range<u16>,
}

static mut TSS: [Tss; MAX_CPUS] = [const {
    Tss {
        header: [0; HEADER_BYTES / 4],
        io_bitmap: [0; BITMAP_BYTES],
        open_ports: 0..0,
    }
}; MAX_CPUS];

fn of(cpu: usize) -> *mut Tss {
    assert!(cpu < MAX_CPUS);
    // SAFETY: only the address is taken; `cpu` is in bounds.
    unsafe { (&raw mut TSS).cast::<Tss>().add(cpu) }
}

/// Prepares the TSS of `cpu` and returns its address. Call on that CPU, before loading it.
pub fn init(cpu: usize) -> usize {
    let tss = of(cpu);
    // SAFETY: each CPU accesses only its own TSS.
    unsafe {
        #[cfg(target_arch = "x86")]
        {
            (*tss).header[2] = 0x10; // ss0 = kernel data
        }
        (*tss).header[25] = (HEADER_BYTES as u32) << 16; // offset of the bitmap
        (*tss).io_bitmap.fill(0xFF);
    }
    tss as usize
}

/// Prepares CPU `cpu` for running a thread with this kernel stack and these I/O ports. Call on
/// that CPU with interrupts disabled.
pub fn set_thread(cpu: usize, stack_top: usize, ports: Range<u16>) {
    // SAFETY: each CPU accesses only its own TSS, and interrupts are off.
    let tss = unsafe { &mut *of(cpu) };
    tss.header[1] = stack_top as u32;
    #[cfg(target_arch = "x86_64")]
    {
        tss.header[2] = (stack_top >> 32) as u32;
    }
    if tss.open_ports != ports {
        for port in core::mem::replace(&mut tss.open_ports, ports.clone()) {
            tss.io_bitmap[usize::from(port / 8)] |= 1 << (port % 8);
        }
        for port in ports {
            tss.io_bitmap[usize::from(port / 8)] &= !(1 << (port % 8));
        }
    }
}
