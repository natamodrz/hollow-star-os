//! 32-bit `x86` Interrupt Descriptor Table (IDT), exception diagnostics, and PIC IRQ stubs.

use core::arch::{asm, global_asm};
use core::fmt::Write;

use hal_core::SerialConsole;

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct IdtEntry32 {
    offset_lo: u16,
    selector: u16,
    zero: u8,
    type_attr: u8,
    offset_hi: u16,
}

impl IdtEntry32 {
    const EMPTY: Self = Self {
        offset_lo: 0,
        selector: 0,
        zero: 0,
        type_attr: 0,
        offset_hi: 0,
    };

    const fn interrupt_gate(handler: usize) -> Self {
        Self {
            offset_lo: (handler & 0xFFFF) as u16,
            selector: 0x08,
            zero: 0,
            type_attr: 0x8E,
            offset_hi: ((handler >> 16) & 0xFFFF) as u16,
        }
    }
}

#[repr(C, packed)]
struct IdtPtr32 {
    limit: u16,
    base: u32,
}

#[repr(C, align(16))]
struct IdtTable32 {
    entries: [IdtEntry32; 256],
}

static mut IDT32: IdtTable32 = IdtTable32 {
    entries: [IdtEntry32::EMPTY; 256],
};

#[repr(C)]
pub struct TrapFrame32 {
    pub ds: u32,
    pub edi: u32,
    pub esi: u32,
    pub ebp: u32,
    pub esp_ignored: u32,
    pub ebx: u32,
    pub edx: u32,
    pub ecx: u32,
    pub eax: u32,
    pub vector: u32,
    pub err_code: u32,
    pub eip: u32,
    pub cs: u32,
    pub eflags: u32,
}

#[unsafe(no_mangle)]
extern "C" fn rust_exception_handler_x86(frame: &TrapFrame32) -> ! {
    let cr2: u32;
    // SAFETY: Reading CR2 on x86 Ring 0 is always valid.
    unsafe {
        asm!("mov {}, cr2", out(reg) cr2, options(nomem, nostack, preserves_flags));
    }

    let mut console = crate::board::emergency_console();
    let mut out = console.writer();
    let _ = writeln!(
        out,
        "\n[KERNEL PANIC] x86 Exception vec={} err={:#x} EIP={:#x} CS={:#x} EFLAGS={:#x} CR2={:#x}",
        frame.vector, frame.err_code, frame.eip, frame.cs, frame.eflags, cr2
    );
    loop {
        // SAFETY: Halting CPU after unrecoverable Ring-0 exception.
        unsafe { asm!("cli; hlt", options(nomem, nostack)) };
    }
}

#[unsafe(no_mangle)]
extern "C" fn rust_irq_handler_x86(frame: &TrapFrame32) {
    crate::irq::handle_vector(frame.vector as u8);
}

unsafe extern "C" {
    static isr32_stub_table: [usize; 52];
}

global_asm!(
    r#"
.macro ISR32_NOERR vec
.global isr32_stub_\vec
isr32_stub_\vec:
    push 0
    push \vec
    jmp isr32_common_exc
.endm

.macro ISR32_ERR vec
.global isr32_stub_\vec
isr32_stub_\vec:
    push \vec
    jmp isr32_common_exc
.endm

.macro IRQ32_STUB vec
.global isr32_stub_\vec
isr32_stub_\vec:
    push 0
    push \vec
    jmp isr32_common_irq
.endm

ISR32_NOERR 0
ISR32_NOERR 1
ISR32_NOERR 2
ISR32_NOERR 3
ISR32_NOERR 4
ISR32_NOERR 5
ISR32_NOERR 6
ISR32_NOERR 7
ISR32_ERR   8
ISR32_NOERR 9
ISR32_ERR   10
ISR32_ERR   11
ISR32_ERR   12
ISR32_ERR   13
ISR32_ERR   14
ISR32_NOERR 15
ISR32_NOERR 16
ISR32_ERR   17
ISR32_NOERR 18
ISR32_NOERR 19
ISR32_NOERR 20
ISR32_ERR   21
ISR32_NOERR 22
ISR32_NOERR 23
ISR32_NOERR 24
ISR32_NOERR 25
ISR32_NOERR 26
ISR32_NOERR 27
ISR32_NOERR 28
ISR32_ERR   29
ISR32_ERR   30
ISR32_NOERR 31

IRQ32_STUB 32
IRQ32_STUB 33
IRQ32_STUB 34
IRQ32_STUB 35
IRQ32_STUB 36
IRQ32_STUB 37
IRQ32_STUB 38
IRQ32_STUB 39
IRQ32_STUB 40
IRQ32_STUB 41
IRQ32_STUB 42
IRQ32_STUB 43
IRQ32_STUB 44
IRQ32_STUB 45
IRQ32_STUB 46
IRQ32_STUB 47
IRQ32_STUB 240
IRQ32_STUB 241

/* Spurious Local APIC interrupt: must not be acknowledged. */
isr32_stub_spurious:
    iretd

.global isr32_stub_default
isr32_stub_default:
    push 0
    push 255
    jmp isr32_common_exc

isr32_common_exc:
    pushad
    xor eax, eax
    mov ax, ds
    push eax
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov ebx, esp
    and esp, -16
    sub esp, 12
    push ebx
    call rust_exception_handler_x86
    mov esp, ebx
    pop eax
    mov ds, ax
    mov es, ax
    popad
    add esp, 8
    iretd

isr32_common_irq:
    pushad
    xor eax, eax
    mov ax, ds
    push eax
    mov ax, 0x10
    mov ds, ax
    mov es, ax
    mov ebx, esp
    and esp, -16
    sub esp, 12
    push ebx
    call rust_irq_handler_x86
    mov esp, ebx
    pop eax
    mov ds, ax
    mov es, ax
    popad
    add esp, 8
    iretd

.section .rodata
.p2align 2
.global isr32_stub_table
isr32_stub_table:
    .long isr32_stub_0
    .long isr32_stub_1
    .long isr32_stub_2
    .long isr32_stub_3
    .long isr32_stub_4
    .long isr32_stub_5
    .long isr32_stub_6
    .long isr32_stub_7
    .long isr32_stub_8
    .long isr32_stub_9
    .long isr32_stub_10
    .long isr32_stub_11
    .long isr32_stub_12
    .long isr32_stub_13
    .long isr32_stub_14
    .long isr32_stub_15
    .long isr32_stub_16
    .long isr32_stub_17
    .long isr32_stub_18
    .long isr32_stub_19
    .long isr32_stub_20
    .long isr32_stub_21
    .long isr32_stub_22
    .long isr32_stub_23
    .long isr32_stub_24
    .long isr32_stub_25
    .long isr32_stub_26
    .long isr32_stub_27
    .long isr32_stub_28
    .long isr32_stub_29
    .long isr32_stub_30
    .long isr32_stub_31
    .long isr32_stub_32
    .long isr32_stub_33
    .long isr32_stub_34
    .long isr32_stub_35
    .long isr32_stub_36
    .long isr32_stub_37
    .long isr32_stub_38
    .long isr32_stub_39
    .long isr32_stub_40
    .long isr32_stub_41
    .long isr32_stub_42
    .long isr32_stub_43
    .long isr32_stub_44
    .long isr32_stub_45
    .long isr32_stub_46
    .long isr32_stub_47
    .long isr32_stub_default
    .long isr32_stub_240
    .long isr32_stub_241
    .long isr32_stub_spurious
"#
);

pub fn init() {
    // SAFETY: Single-core early boot IDT population before enabling interrupts.
    unsafe {
        let idt = &raw mut IDT32;
        let mut vec = 0usize;
        while vec < 256 {
            let stub = match vec {
                0..=47 => vec,
                240 => 49,
                241 => 50,
                255 => 51,
                _ => 48,
            };
            let addr = isr32_stub_table[stub];
            (*idt).entries[vec] = IdtEntry32::interrupt_gate(addr);
            vec += 1;
        }
    }
    load();
}

/// Loads the shared IDT on the calling CPU.
pub fn load() {
    // SAFETY: `init` filled the table before any CPU calls this.
    unsafe {
        let ptr = IdtPtr32 {
            limit: (core::mem::size_of::<IdtTable32>() - 1) as u16,
            base: (&raw const IDT32) as u32,
        };
        asm!("lidt [{}]", in(reg) &ptr, options(readonly, nostack, preserves_flags));
    }
}
