//! 32-bit entry and Long Mode switch of secondary CPUs.

use core::arch::{asm, global_asm};

use crate::arch::ap_boot::ControlRegs;

const IA32_EFER: u32 = 0xC000_0080;
/// Read-only "long mode active" status; the AP must not write it back.
const EFER_LMA: u32 = 1 << 10;

global_asm!(
    r#"
.section .boot, "ax"
.code32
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
    mov ecx, 0xC0000080
    rdmsr
    mov eax, dword ptr [AP_EFER]
    wrmsr
    mov eax, dword ptr [AP_CR0]
    mov cr0, eax
    /* jmp 0x18:ap_entry64 */
    .byte 0xEA
    .long ap_entry64
    .short 0x18

.code64
ap_entry64:
    mov rsp, qword ptr [rip + AP_STACK]
    mov edi, dword ptr [rip + AP_CPU]
    call {main}
.section .text
"#,
    main = sym crate::smp::ap_main,
);

pub fn control_regs() -> ControlRegs {
    let (cr0, cr3, cr4): (usize, usize, usize);
    let efer: u32;
    // SAFETY: reading control registers and EFER in Ring 0 has no side effects.
    unsafe {
        asm!("mov {}, cr0", "mov {}, cr3", "mov {}, cr4",
             out(reg) cr0, out(reg) cr3, out(reg) cr4, options(nomem, nostack, preserves_flags));
        asm!("rdmsr", in("ecx") IA32_EFER, out("eax") efer, out("edx") _,
             options(nomem, nostack, preserves_flags));
    }
    ControlRegs {
        cr0,
        cr3,
        cr4,
        efer: efer & !EFER_LMA,
    }
}
