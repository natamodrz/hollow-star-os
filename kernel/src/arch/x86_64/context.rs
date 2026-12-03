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
}

global_asm!(
    r#"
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
