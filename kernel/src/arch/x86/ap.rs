//! 32-bit entry of secondary CPUs.

use core::arch::{asm, global_asm};

use crate::arch::ap_boot::ControlRegs;

global_asm!(
    r#"
/* 0x8070: CR0, CR4 and EFER, written by `install_trampoline`. */
.section .boot, "ax"
.global ap_entry32
ap_entry32:
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    mov ss, ax
    mov eax, dword ptr [0x8074]
    mov cr4, eax
    mov eax, offset boot_tables_phys
    mov cr3, eax
    mov eax, dword ptr [0x8070]
    mov cr0, eax
    mov eax, offset .Lap_high
    jmp eax
.section .text
.Lap_high:
    mov eax, dword ptr [AP_ROOT]
    mov cr3, eax
    mov esp, dword ptr [AP_STACK]
    sub esp, 12
    push dword ptr [AP_CPU]
    call {main}
"#,
    main = sym crate::smp::ap_main,
);

pub fn control_regs() -> ControlRegs {
    let (cr0, cr4): (usize, usize);
    // SAFETY: reading control registers in Ring 0 has no side effects. `LocalIrq` implies a
    // P6-class CPU, which has CR4.
    unsafe {
        asm!("mov {}, cr0", "mov {}, cr4",
             out(reg) cr0, out(reg) cr4, options(nomem, nostack, preserves_flags));
    }
    ControlRegs { cr0, cr4, efer: 0 }
}
