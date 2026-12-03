//! 64-bit `x86_64` Interrupt Descriptor Table (IDT), exception diagnostics, and PIC IRQ stubs.

use core::arch::{asm, global_asm};
use core::fmt::Write;

use hal_core::SerialConsole;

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

    const fn interrupt_gate(handler: usize) -> Self {
        Self {
            offset_lo: (handler & 0xFFFF) as u16,
            selector: 0x08,
            ist: 0,
            type_attr: 0x8E,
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
extern "C" fn rust_exception_handler_x64(frame: &TrapFrame64) -> ! {
    let cr2: u64;
    // SAFETY: Reading CR2 on x86_64 Ring 0 is always valid.
    unsafe {
        asm!("mov {}, cr2", out(reg) cr2, options(nomem, nostack, preserves_flags));
    }

    let mut console = crate::board::emergency_console();
    let mut out = console.writer();
    let _ = writeln!(
        out,
        "\n[KERNEL PANIC] x86_64 Exception vec={} err={:#x} RIP={:#x} CS={:#x} RFLAGS={:#x} CR2={:#x}",
        frame.vector, frame.err_code, frame.rip, frame.cs, frame.rflags, cr2
    );
    loop {
        // SAFETY: Halting CPU after unrecoverable Ring-0 exception.
        unsafe { asm!("cli; hlt", options(nomem, nostack)) };
    }
}

#[unsafe(no_mangle)]
extern "C" fn rust_irq_handler_x64(frame: &TrapFrame64) {
    crate::irq::handle_vector(frame.vector as u8);
}

unsafe extern "C" {
    static isr64_stub_table: [usize; 52];
}

global_asm!(
    r#"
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
IRQ64_STUB 240
IRQ64_STUB 241

/* Spurious Local APIC interrupt: must not be acknowledged. */
isr64_stub_spurious:
    iretq

.global isr64_stub_default
isr64_stub_default:
    push 0
    push 255
    jmp isr64_common_exc

isr64_common_exc:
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
    pop rax
    add rsp, 16
    iretq

isr64_common_irq:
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
    .quad isr64_stub_default
    .quad isr64_stub_240
    .quad isr64_stub_241
    .quad isr64_stub_spurious
"#
);

pub fn init() {
    // SAFETY: Single-core early boot IDT population before enabling interrupts.
    unsafe {
        let idt = &raw mut IDT64;
        let mut vec = 0usize;
        while vec < 256 {
            let stub = match vec {
                0..=47 => vec,
                240 => 49,
                241 => 50,
                255 => 51,
                _ => 48,
            };
            let addr = isr64_stub_table[stub];
            (*idt).entries[vec] = IdtEntry64::interrupt_gate(addr);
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
