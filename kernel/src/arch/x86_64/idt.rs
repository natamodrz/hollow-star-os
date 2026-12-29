//! 64-bit `x86_64` Interrupt Descriptor Table (IDT), exception diagnostics, and PIC IRQ stubs.

use core::arch::{asm, global_asm};

use delta_abi::SYSCALL_VECTOR;

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct IdtEntry64 {
    offset_lo: u16,
    selector: u16,
    ist: u8,
    type_attr: u8,
    offset_mid: u16,
    offset_hi: u32,
    zero: u32,
}

impl IdtEntry64 {
    const EMPTY: Self = Self {
        offset_lo: 0,
        selector: 0,
        ist: 0,
        type_attr: 0,
        offset_mid: 0,
        offset_hi: 0,
        zero: 0,
    };

    const fn gate(handler: usize, type_attr: u8) -> Self {
        Self {
            offset_lo: (handler & 0xFFFF) as u16,
            selector: 0x08,
            ist: 0,
            type_attr,
            offset_mid: ((handler >> 16) & 0xFFFF) as u16,
            offset_hi: ((handler >> 32) & 0xFFFF_FFFF) as u32,
            zero: 0,
        }
    }
}

#[repr(C, packed)]
struct IdtPtr64 {
    limit: u16,
    base: u64,
}

#[repr(C, align(16))]
struct IdtTable64 {
    entries: [IdtEntry64; 256],
}

static mut IDT64: IdtTable64 = IdtTable64 {
    entries: [IdtEntry64::EMPTY; 256],
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct TrapFrame64 {
    pub r15: u64,
    pub r14: u64,
    pub r13: u64,
    pub r12: u64,
    pub r11: u64,
    pub r10: u64,
    pub r9: u64,
    pub r8: u64,
    pub rbp: u64,
    pub rdi: u64,
    pub rsi: u64,
    pub rdx: u64,
    pub rcx: u64,
    pub rbx: u64,
    pub rax: u64,
    pub vector: u64,
    pub err_code: u64,
    pub rip: u64,
    pub cs: u64,
    pub rflags: u64,
    pub rsp: u64,
    pub ss: u64,
}

#[unsafe(no_mangle)]
extern "C" fn rust_exception_handler_x64(frame: &mut TrapFrame64) {
    if frame.cs & 3 == 0
        && let Some(ip) = crate::arch::msr::recover(frame.vector as usize, frame.rip as usize)
    {
        frame.rip = ip as _;
        return;
    }
    // The instruction `syscall` is not enabled, because our own programs use `int 0x80`.
    const INVALID_INSTRUCTION: u64 = 6;
    if frame.vector == INVALID_INSTRUCTION
        && frame.cs & 3 == 3
        && super::signal::start_foreign_call(frame)
    {
        super::signal::deliver(frame);
        return;
    }
    let address: usize;
    // SAFETY: reading CR2 in Ring 0 has no side effects.
    unsafe {
        asm!("mov {}, cr2", out(reg) address, options(nomem, nostack, preserves_flags));
    }
    crate::fault::handle(crate::fault::Fault {
        vector: frame.vector as usize,
        error: frame.err_code as usize,
        ip: frame.rip as usize,
        address,
        user: frame.cs & 3 == 3,
    })
}

#[unsafe(no_mangle)]
extern "C" fn rust_irq_handler_x64(frame: &mut TrapFrame64) {
    if frame.vector as u8 == SYSCALL_VECTOR {
        let compat32 = frame.cs == super::gdt::USER_CODE32;
        let id = if compat32 {
            (frame.rax as u32) as usize
        } else {
            frame.rax as usize
        };
        if id == delta_abi::SyscallId::Fork as usize {
            let mut copy = *frame;
            copy.rax = 0;
            let pid = crate::proc::fork(super::context::UserState(copy));
            frame.rax = if compat32 {
                (pid as i32 as u32) as u64
            } else {
                pid as u64
            };
            return;
        }
        if id == delta_abi::SyscallId::SignalReturn as usize {
            super::signal::restore(frame);
        } else {
            let args = if compat32 {
                [frame.rbx, frame.rcx, frame.rdx, frame.rdi].map(|r| (r as u32) as usize)
            } else {
                [frame.rdi, frame.rsi, frame.rdx, frame.r10].map(|r| r as usize)
            };
            let ret = crate::syscall::dispatch_mode(id, args, compat32);
            frame.rax = if compat32 {
                (ret as i32 as u32) as u64
            } else {
                ret as u64
            };
        }
    } else {
        crate::irq::handle_vector(frame.vector as u8);
    }
    super::signal::deliver(frame);
}

unsafe extern "C" {
    static isr64_stub_table: [usize; 61];
}

global_asm!(
    r#"
.section .text
.macro ISR64_NOERR vec
.global isr64_stub_\vec
isr64_stub_\vec:
    push 0
    push \vec
    jmp isr64_common_exc
.endm

.macro ISR64_ERR vec
.global isr64_stub_\vec
isr64_stub_\vec:
    push \vec
    jmp isr64_common_exc
.endm

.macro IRQ64_STUB vec
.global isr64_stub_\vec
isr64_stub_\vec:
    push 0
    push \vec
    jmp isr64_common_irq
.endm

ISR64_NOERR 0
ISR64_NOERR 1
ISR64_NOERR 2
ISR64_NOERR 3
ISR64_NOERR 4
ISR64_NOERR 5
ISR64_NOERR 6
ISR64_NOERR 7
ISR64_ERR   8
ISR64_NOERR 9
ISR64_ERR   10
ISR64_ERR   11
ISR64_ERR   12
ISR64_ERR   13
ISR64_ERR   14
ISR64_NOERR 15
ISR64_NOERR 16
ISR64_ERR   17
ISR64_NOERR 18
ISR64_NOERR 19
ISR64_NOERR 20
ISR64_ERR   21
ISR64_NOERR 22
ISR64_NOERR 23
ISR64_NOERR 24
ISR64_NOERR 25
ISR64_NOERR 26
ISR64_NOERR 27
ISR64_NOERR 28
ISR64_ERR   29
ISR64_ERR   30
ISR64_NOERR 31

IRQ64_STUB 32
IRQ64_STUB 33
IRQ64_STUB 34
IRQ64_STUB 35
IRQ64_STUB 36
IRQ64_STUB 37
IRQ64_STUB 38
IRQ64_STUB 39
IRQ64_STUB 40
IRQ64_STUB 41
IRQ64_STUB 42
IRQ64_STUB 43
IRQ64_STUB 44
IRQ64_STUB 45
IRQ64_STUB 46
IRQ64_STUB 47
IRQ64_STUB 48
IRQ64_STUB 49
IRQ64_STUB 50
IRQ64_STUB 51
IRQ64_STUB 52
IRQ64_STUB 53
IRQ64_STUB 54
IRQ64_STUB 55
IRQ64_STUB 240
IRQ64_STUB 241
IRQ64_STUB 128

/* Spurious Local APIC interrupt: must not be acknowledged. */
isr64_stub_spurious:
    iretq

.global isr64_stub_default
isr64_stub_default:
    push 0
    push 255
    jmp isr64_common_exc

isr64_common_exc:
    cld
    push rax
    push rbx
    push rcx
    push rdx
    push rsi
    push rdi
    push rbp
    push r8
    push r9
    push r10
    push r11
    push r12
    push r13
    push r14
    push r15
    mov rbp, rsp
    and rsp, -16
    mov rdi, rbp
    call rust_exception_handler_x64
    mov rsp, rbp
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
    cmp qword ptr [rsp + 32], 0x2B
    jne 1f
    mov ax, 0x1B
    mov ds, ax
    mov es, ax
1:
    pop rax
    add rsp, 16
    iretq

isr64_common_irq:
    cld
    push rax
    push rbx
    push rcx
    push rdx
    push rsi
    push rdi
    push rbp
    push r8
    push r9
    push r10
    push r11
    push r12
    push r13
    push r14
    push r15
    mov rbp, rsp
    and rsp, -16
    mov rdi, rbp
    call rust_irq_handler_x64
    mov rsp, rbp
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
    cmp qword ptr [rsp + 32], 0x2B
    jne 1f
    mov ax, 0x1B
    mov ds, ax
    mov es, ax
1:
    pop rax
    add rsp, 16
    iretq

.section .rodata
.p2align 3
.global isr64_stub_table
isr64_stub_table:
    .quad isr64_stub_0
    .quad isr64_stub_1
    .quad isr64_stub_2
    .quad isr64_stub_3
    .quad isr64_stub_4
    .quad isr64_stub_5
    .quad isr64_stub_6
    .quad isr64_stub_7
    .quad isr64_stub_8
    .quad isr64_stub_9
    .quad isr64_stub_10
    .quad isr64_stub_11
    .quad isr64_stub_12
    .quad isr64_stub_13
    .quad isr64_stub_14
    .quad isr64_stub_15
    .quad isr64_stub_16
    .quad isr64_stub_17
    .quad isr64_stub_18
    .quad isr64_stub_19
    .quad isr64_stub_20
    .quad isr64_stub_21
    .quad isr64_stub_22
    .quad isr64_stub_23
    .quad isr64_stub_24
    .quad isr64_stub_25
    .quad isr64_stub_26
    .quad isr64_stub_27
    .quad isr64_stub_28
    .quad isr64_stub_29
    .quad isr64_stub_30
    .quad isr64_stub_31
    .quad isr64_stub_32
    .quad isr64_stub_33
    .quad isr64_stub_34
    .quad isr64_stub_35
    .quad isr64_stub_36
    .quad isr64_stub_37
    .quad isr64_stub_38
    .quad isr64_stub_39
    .quad isr64_stub_40
    .quad isr64_stub_41
    .quad isr64_stub_42
    .quad isr64_stub_43
    .quad isr64_stub_44
    .quad isr64_stub_45
    .quad isr64_stub_46
    .quad isr64_stub_47
    .quad isr64_stub_48
    .quad isr64_stub_49
    .quad isr64_stub_50
    .quad isr64_stub_51
    .quad isr64_stub_52
    .quad isr64_stub_53
    .quad isr64_stub_54
    .quad isr64_stub_55
    .quad isr64_stub_default
    .quad isr64_stub_240
    .quad isr64_stub_241
    .quad isr64_stub_spurious
    .quad isr64_stub_128
"#
);

pub fn init() {
    const SYSCALL_ENTRY: usize = SYSCALL_VECTOR as usize;
    // SAFETY: Single-core early boot IDT population before enabling interrupts.
    unsafe {
        let idt = &raw mut IDT64;
        let mut vec = 0usize;
        while vec < 256 {
            let stub = match vec {
                0..=55 => vec,
                240 => 57,
                241 => 58,
                255 => 59,
                SYSCALL_ENTRY => 60,
                _ => 56,
            };
            let addr = isr64_stub_table[stub];
            // System calls: open to Ring 3, and interrupts stay enabled.
            let type_attr = if vec == SYSCALL_ENTRY { 0xEF } else { 0x8E };
            (*idt).entries[vec] = IdtEntry64::gate(addr, type_attr);
            vec += 1;
        }
    }
    load();
}

/// Loads the shared IDT on the calling CPU.
pub fn load() {
    // SAFETY: `init` filled the table before any CPU calls this.
    unsafe {
        let ptr = IdtPtr64 {
            limit: (core::mem::size_of::<IdtTable64>() - 1) as u16,
            base: (&raw const IDT64) as u64,
        };
        asm!("lidt [{}]", in(reg) &ptr, options(readonly, nostack, preserves_flags));
    }
}
