//! `x86_64` kernel thread context switch. Saved state lives on the thread's own stack.

use core::arch::global_asm;

unsafe extern "C" {
    /// Saves the callee-saved registers and stack pointer into `*save`, then resumes the thread
    /// whose stack pointer is `load`.
    ///
    /// # Safety
    ///
    /// Interrupts must be disabled, and `load` must come from [`prepare_stack`] or an earlier
    /// `switch_context` of a thread that is not running on any CPU.
    pub fn switch_context(save: *mut usize, load: usize);
    fn thread_start();
    /// Continues in Ring 3 with empty registers.
    ///
    /// # Safety
    ///
    /// The current thread must own the active address space.
    pub fn enter_user(entry: usize, stack_top: usize) -> !;
    /// Continues in Ring 3 with `rdi = arg` and all other registers cleared.
    ///
    /// # Safety
    ///
    /// The current thread must own the active address space and `stack_top` must point to a valid
    /// user stack.
    pub fn enter_user_arg(entry: usize, stack_top: usize, arg: usize) -> !;
    /// Continues in Ring 3 32-bit compatibility mode (`CS = 0x2B`, `DS/ES/SS = 0x1B`) with
    /// `eax = arg`.
    ///
    /// # Safety
    ///
    /// The current thread must own the active address space and `stack_top` must point to a valid
    /// 32-bit user stack below 4 GiB.
    pub fn enter_user32(entry: usize, stack_top: usize, arg: usize) -> !;
    /// Continues in Ring 3 with the registers in `*state`.
    ///
    /// # Safety
    ///
    /// The current thread must own the active address space, and `state` must lie on its stack
    /// and come from a system call of a program.
    pub fn resume_user(state: *const UserState) -> !;
}

/// Registers of a program at a system call, with which a copy of it continues (`fork`).
#[derive(Clone, Copy)]
#[repr(C)]
pub struct UserState(pub super::idt::TrapFrame64);

global_asm!(
    r#"
.section .text
.global switch_context
switch_context:
    push rbp
    push rbx
    push r12
    push r13
    push r14
    push r15
    mov [rdi], rsp
    mov rsp, rsi
    pop r15
    pop r14
    pop r13
    pop r12
    pop rbx
    pop rbp
    ret

.global thread_start
thread_start:
    mov rdi, r12
    mov rsi, r13
    call {main}

.global enter_user
enter_user:
    xor edx, edx
.global enter_user_arg
enter_user_arg:
    cli
    xor eax, eax
    mov ds, ax
    mov es, ax
    mov fs, ax
    mov gs, ax
    push 0x1B                     /* user data segment */
    push rsi
    push 0x202                    /* interrupts enabled */
    push 0x23                     /* user code segment */
    push rdi
    mov rdi, rdx
    xor ebx, ebx
    xor ecx, ecx
    xor edx, edx
    xor esi, esi
    xor ebp, ebp
    xor r8d, r8d
    xor r9d, r9d
    xor r10d, r10d
    xor r11d, r11d
    xor r12d, r12d
    xor r13d, r13d
    xor r14d, r14d
    xor r15d, r15d
    iretq

.global enter_user32
enter_user32:
    cli
    mov ax, 0x1B                  /* user data segment (required in 32-bit compat mode) */
    mov ds, ax
    mov es, ax
    xor eax, eax
    mov fs, ax
    mov gs, ax
    push 0x1B                     /* user data segment */
    push rsi
    push 0x202                    /* interrupts enabled */
    push 0x2B                     /* user 32-bit compat code segment */
    push rdi
    mov eax, edx
    xor ebx, ebx
    xor ecx, ecx
    xor edx, edx
    xor esi, esi
    xor edi, edi
    xor ebp, ebp
    xor r8d, r8d
    xor r9d, r9d
    xor r10d, r10d
    xor r11d, r11d
    xor r12d, r12d
    xor r13d, r13d
    xor r14d, r14d
    xor r15d, r15d
    iretq

.global resume_user
resume_user:
    cli
    mov rsp, rdi
    mov ax, 0x1B                  /* valid for both 64-bit and 32-bit compat Ring 3 */
    mov ds, ax
    mov es, ax
    xor eax, eax                  /* not fs: that would clear its base (`set_foreign`) */
    mov gs, ax
    pop r15
    pop r14
    pop r13
    pop r12
    pop r11
    pop r10
    pop r9
    pop r8
    pop rbp
    pop rdi
    pop rsi
    pop rdx
    pop rcx
    pop rbx
    pop rax
    add rsp, 16                   /* vector and error code */
    iretq
"#,
    main = sym crate::sched::thread_main,
);

/// Builds the first frame of a new thread and returns its stack pointer.
///
/// # Safety
///
/// `stack_top` must be the 16-byte aligned end of an unused, mapped stack.
pub unsafe fn prepare_stack(stack_top: usize, entry: fn(usize), arg: usize) -> usize {
    // Popped by `switch_context`: r15, r14, r13, r12, rbx, rbp, return address.
    let frame = [
        0,
        0,
        arg,
        entry as usize,
        0,
        0,
        thread_start as *const () as usize,
    ];
    let sp = stack_top - core::mem::size_of_val(&frame);
    // SAFETY: the frame lies inside the stack provided by the caller.
    unsafe { core::ptr::write(sp as *mut [usize; 7], frame) };
    sp
}
