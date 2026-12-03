//! 32-bit entry of secondary CPUs.

use core::arch::{asm, global_asm};

use crate::arch::ap_boot::ControlRegs;

global_asm!(
    r#"
.section .boot, "ax"
.global ap_entry32
ap_entry32:
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    mov ss, ax
    mov eax, dword ptr [AP_CR4]
    mov cr4, eax
    mov eax, dword ptr [AP_CR3]
    mov cr3, eax
    mov eax, dword ptr [AP_CR0]
    mov cr0, eax
    mov esp, dword ptr [AP_STACK]
    sub esp, 12
    push dword ptr [AP_CPU]
    call {main}
.section .text
"#,
    main = sym crate::smp::ap_main,
);

pub fn control_regs() -> ControlRegs {
    let (cr0, cr3, cr4): (usize, usize, usize);
    // SAFETY: reading control registers in Ring 0 has no side effects. `LocalIrq` implies a
    // P6-class CPU, which has CR4.
    unsafe {
        asm!("mov {}, cr0", "mov {}, cr3", "mov {}, cr4",
             out(reg) cr0, out(reg) cr3, out(reg) cr4, options(nomem, nostack, preserves_flags));
    }
    ControlRegs {
        cr0,
        cr3,
        cr4,
        efer: 0,
    }
}
