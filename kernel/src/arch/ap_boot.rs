//! Start-up path of secondary CPUs (APs), shared by both architectures.
//!
//! An AP wakes in 16-bit real mode below 1 MiB. A small copied trampoline enters 32-bit
//! protected mode and jumps to the linked kernel code `ap_entry32`, which copies the boot CPU's
//! control registers and calls `smp::ap_main`.

use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use crate::arch::paging::Space;
use crate::mem::phys_to_virt;

/// Conventional-memory page for the trampoline. The PMM never hands out memory below 1 MiB.
pub const TRAMPOLINE_PHYS: u32 = 0x8000;

const GDT_OFFSET: usize = 0x40;
const GDT_PTR_OFFSET: usize = 0x60;

/// CR0, CR4 and EFER for `ap_entry32`, which runs before the kernel's own data is mapped.
const REGS_OFFSET: usize = 0x70;

/// Page tables to use once the AP runs at kernel addresses.
#[unsafe(no_mangle)]
static AP_ROOT: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static AP_STACK: AtomicUsize = AtomicUsize::new(0);
#[unsafe(no_mangle)]
static AP_CPU: AtomicU32 = AtomicU32::new(0);

unsafe extern "C" {
    fn ap_entry32();
}

/// Control registers of the boot CPU, copied by every AP.
pub struct ControlRegs {
    pub cr0: usize,
    pub cr4: usize,
    /// `x86_64` only.
    pub efer: u32,
}

/// Writes the trampoline page. Call once, before the first [`set_target`].
pub fn install_trampoline(regs: ControlRegs) {
    AP_ROOT.store(Space::kernel().as_raw(), Ordering::Relaxed);

    let gdt_ptr = (TRAMPOLINE_PHYS as usize + GDT_PTR_OFFSET) as u16;
    let [ptr_lo, ptr_hi] = gdt_ptr.to_le_bytes();
    // The boot code runs at its physical address, so the address fits a 32-bit far jump.
    let [e0, e1, e2, e3] = (ap_entry32 as *const () as usize as u32).to_le_bytes();
    #[rustfmt::skip]
    let code = [
        0xFA,                                     // cli
        0xFC,                                     // cld
        0x31, 0xC0,                               // xor ax, ax
        0x8E, 0xD8,                               // mov ds, ax
        0x66, 0x0F, 0x01, 0x16, ptr_lo, ptr_hi,   // lgdt [gdt_ptr]
        0x0F, 0x20, 0xC0,                         // mov eax, cr0
        0x0C, 0x01,                               // or al, 1 (protected mode)
        0x0F, 0x22, 0xC0,                         // mov cr0, eax
        0x66, 0xEA, e0, e1, e2, e3, 0x08, 0x00,   // jmp 0x08:ap_entry32
    ];
    let gdt: [u64; 4] = [
        0,
        0x00CF_9A00_0000_FFFF, // 0x08: 32-bit code
        0x00CF_9200_0000_FFFF, // 0x10: data
        0x00AF_9A00_0000_FFFF, // 0x18: 64-bit code
    ];

    let page = phys_to_virt(TRAMPOLINE_PHYS as usize) as *mut u8;
    // SAFETY: the page is mapped writable and reserved for this use. `code` is shorter than
    // `GDT_OFFSET`, the GDT ends exactly at
    // `GDT_PTR_OFFSET`, and its 6-byte pointer ends before `REGS_OFFSET`.
    unsafe {
        core::ptr::copy_nonoverlapping(code.as_ptr(), page, code.len());
        core::ptr::write_unaligned(page.add(GDT_OFFSET).cast(), gdt);
        let limit = (core::mem::size_of_val(&gdt) - 1) as u16;
        core::ptr::write_unaligned(page.add(GDT_PTR_OFFSET).cast(), limit);
        core::ptr::write_unaligned(
            page.add(GDT_PTR_OFFSET + 2).cast(),
            TRAMPOLINE_PHYS + GDT_OFFSET as u32,
        );
        let regs = [regs.cr0 as u32, regs.cr4 as u32, regs.efer];
        core::ptr::write_unaligned(page.add(REGS_OFFSET).cast(), regs);
    }
}

/// Sets the CPU number and stack the next started AP will use.
pub fn set_target(cpu: usize, stack_top: usize) {
    AP_CPU.store(cpu as u32, Ordering::Relaxed);
    AP_STACK.store(stack_top, Ordering::Release);
}
