//! Registers of the processor for the kernel console. A model-specific register that does not exist
//! makes the processor raise an exception, which [`recover`] turns into an error.

use core::arch::{asm, global_asm};

const GENERAL_PROTECTION: usize = 13;

unsafe extern "C" {
    fn msr_read(number: u32, value: *mut u32) -> u32;
    fn msr_write(number: u32, value: *const u32) -> u32;
    static msr_read_at: u8;
    static msr_write_at: u8;
    static msr_failed: u8;
}

// Both return 1, or 0 through `msr_failed`. Nothing is on the stack at the instructions that may
// fail besides what was there at the call (and on `x86` the saved `ebx`).
#[cfg(target_arch = "x86_64")]
global_asm!(
    r#"
.section .text
.global msr_read
msr_read:
    mov ecx, edi
.global msr_read_at
msr_read_at:
    rdmsr
    mov [rsi], eax
    mov [rsi + 4], edx
    mov eax, 1
    ret
.global msr_write
msr_write:
    mov ecx, edi
    mov eax, [rsi]
    mov edx, [rsi + 4]
.global msr_write_at
msr_write_at:
    wrmsr
    mov eax, 1
    ret
.global msr_failed
msr_failed:
    xor eax, eax
    ret
"#
);

#[cfg(target_arch = "x86")]
global_asm!(
    r#"
.section .text
.global msr_read
msr_read:
    push ebx
    mov ecx, [esp + 8]
    mov ebx, [esp + 12]
.global msr_read_at
msr_read_at:
    rdmsr
    mov [ebx], eax
    mov [ebx + 4], edx
    mov eax, 1
    pop ebx
    ret
.global msr_write
msr_write:
    push ebx
    mov ecx, [esp + 8]
    mov ebx, [esp + 12]
    mov eax, [ebx]
    mov edx, [ebx + 4]
.global msr_write_at
msr_write_at:
    wrmsr
    mov eax, 1
    pop ebx
    ret
.global msr_failed
msr_failed:
    xor eax, eax
    pop ebx
    ret
"#
);

/// Where the kernel goes on after exception `vector` at `ip`, if it came from this file.
pub fn recover(vector: usize, ip: usize) -> Option<usize> {
    let places = [&raw const msr_read_at, &raw const msr_write_at];
    let ours = vector == GENERAL_PROTECTION && places.iter().any(|place| place.addr() == ip);
    ours.then(|| (&raw const msr_failed).addr())
}

/// Whether the processor has model-specific registers.
fn has_registers() -> bool {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::__cpuid;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::__cpuid;
    __cpuid(1).edx & 1 << 5 != 0
}

pub fn read(number: u32) -> Option<u64> {
    let mut value = [0u32; 2];
    // SAFETY: reading has no effect on memory besides `value`, and `recover` handles registers that
    // do not exist.
    let works = has_registers() && unsafe { msr_read(number, value.as_mut_ptr()) } != 0;
    works.then(|| u64::from(value[0]) | u64::from(value[1]) << 32)
}

/// # Safety
///
/// The value may change how the processor works. Only for the head administrator, who asked for it.
pub unsafe fn write(number: u32, value: u64) -> Option<()> {
    let parts = [value as u32, (value >> 32) as u32];
    // SAFETY: the caller answers for the effect; `recover` handles refused values.
    (has_registers() && unsafe { msr_write(number, parts.as_ptr()) } != 0).then_some(())
}

/// Control register 0, 2, 3 or 4.
pub fn control(number: u64) -> Option<usize> {
    let value: usize;
    // SAFETY: reading them in Ring 0 has no side effects, and every supported processor has these
    // four (`cr4` came with the Pentium).
    unsafe {
        match number {
            0 => asm!("mov {}, cr0", out(reg) value, options(nomem, nostack, preserves_flags)),
            2 => asm!("mov {}, cr2", out(reg) value, options(nomem, nostack, preserves_flags)),
            3 => asm!("mov {}, cr3", out(reg) value, options(nomem, nostack, preserves_flags)),
            4 => asm!("mov {}, cr4", out(reg) value, options(nomem, nostack, preserves_flags)),
            _ => return None,
        }
    }
    Some(value)
}
