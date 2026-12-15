//! `x86` kernel thread context switch. Saved state lives on the thread's own stack.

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
    /// Continues in Ring 3 with `eax = arg` (cdecl argument is also placed on the user stack).
    ///
    /// # Safety
    ///
    /// The current thread must own the active address space and `stack_top` must point to a valid
    /// user stack.
    pub fn enter_user_arg(entry: usize, stack_top: usize, arg: usize) -> !;
    /// Continues in Ring 3 with the registers in `*state`.
    ///
    /// # Safety
    ///
    /// The current thread must own the active address space, and `state` must lie on its stack
    /// and come from a system call of a program.
    pub fn resume_user(state: *const UserState) -> !;
}

/// Alias for 32-bit user entry on native `x86`.
///
/// # Safety
///
/// Same requirements as [`enter_user_arg`].
pub unsafe fn enter_user32(entry: usize, stack_top: usize, arg: usize) -> ! {
    // SAFETY: caller upholds `enter_user_arg` invariants.
    unsafe { enter_user_arg(entry, stack_top, arg) }
}

/// Registers of a program at a system call, with which a copy of it continues (`fork`).
#[derive(Clone, Copy)]
#[repr(C)]
pub struct UserState {
    pub frame: super::idt::TrapFrame32,
    pub esp: u32,
    pub ss: u32,
}

global_asm!(
    r#"
.section .text
.global switch_context
switch_context:
    mov eax, [esp + 4]
    mov ecx, [esp + 8]
    push ebp
    push ebx
    push esi
    push edi
    mov [eax], esp
    mov esp, ecx
    pop edi
    pop esi
    pop ebx
    pop ebp
    ret

.global thread_start
thread_start:
    sub esp, 8
    push esi
    push ebx
    call {main}

.global enter_user
enter_user:
    mov ecx, [esp + 4]
    mov edx, [esp + 8]
    xor esi, esi
    jmp 1f
.global enter_user_arg
enter_user_arg:
    mov ecx, [esp + 4]
    mov edx, [esp + 8]
    mov esi, [esp + 12]
1:
    cli
    mov ax, 0x23
    mov ds, ax
    mov es, ax
    xor eax, eax
    mov fs, ax
    mov gs, ax
    push 0x23                     /* user data segment */
    push edx
    push 0x202                    /* interrupts enabled */
    push 0x1B                     /* user code segment */
    push ecx
    mov eax, esi
    xor ebx, ebx
    xor ecx, ecx
    xor edx, edx
    xor esi, esi
    xor edi, edi
    xor ebp, ebp
    iretd

.global resume_user
resume_user:
    mov eax, [esp + 4]
    cli
    mov esp, eax
    pop eax                       /* data segment of the program */
    mov ds, ax
    mov es, ax
    xor eax, eax
    mov fs, ax
    mov gs, ax
    popad
    add esp, 8                    /* vector and error code */
    iretd
"#,
    main = sym crate::sched::thread_main,
);

/// Builds the first frame of a new thread and returns its stack pointer.
///
/// # Safety
///
/// `stack_top` must be the 16-byte aligned end of an unused, mapped stack.
pub unsafe fn prepare_stack(stack_top: usize, entry: fn(usize), arg: usize) -> usize {
    // Popped by `switch_context`: edi, esi, ebx, ebp, return address.
    let frame = [
        0,
        arg,
        entry as usize,
        0,
        thread_start as *const () as usize,
    ];
    let sp = stack_top - core::mem::size_of_val(&frame);
    // SAFETY: the frame lies inside the stack provided by the caller.
    unsafe { core::ptr::write(sp as *mut [usize; 5], frame) };
    sp
}
