//! 32-bit `x86` Interrupt Descriptor Table (IDT), exception diagnostics, and PIC IRQ stubs.

use core::arch::{asm, global_asm};

use delta_abi::SYSCALL_VECTOR;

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

    const fn gate(handler: usize, type_attr: u8) -> Self {
        Self {
            offset_lo: (handler & 0xFFFF) as u16,
            selector: 0x08,
            zero: 0,
            type_attr,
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
#[derive(Clone, Copy)]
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
extern "C" fn rust_exception_handler_x86(frame: &mut TrapFrame32) {
    if frame.cs & 3 == 0
        && let Some(ip) = crate::arch::msr::recover(frame.vector as usize, frame.eip as usize)
    {
        frame.eip = ip as _;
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
        ip: frame.eip as usize,
        address,
        user: frame.cs & 3 == 3,
    })
}

#[unsafe(no_mangle)]
extern "C" fn rust_irq_handler_x86(frame: &mut TrapFrame32) {
    if frame.vector as u8 == SYSCALL_VECTOR {
        if frame.eax as usize == delta_abi::SyscallId::Fork as usize {
            let address = &raw const *frame;
            // SAFETY: system calls come from Ring 3, so the CPU pushed the stack pointer and stack
            // segment of the program right after the frame.
            let [esp, ss] = unsafe { *(address.add(1) as *const [u32; 2]) };
            let mut copy = *frame;
            copy.eax = 0;
            let state = super::context::UserState {
                frame: copy,
                esp,
                ss,
            };
            frame.eax = crate::proc::fork(state) as u32;
            return;
        }
        if frame.eax as usize == delta_abi::SyscallId::SignalReturn as usize {
            super::signal::restore(frame);
        } else {
            let args = [frame.ebx, frame.ecx, frame.edx, frame.edi].map(|r| r as usize);
            frame.eax = crate::syscall::dispatch(frame.eax as usize, args) as u32;
        }
    } else {
        crate::irq::handle_vector(frame.vector as u8);
    }
    super::signal::deliver(frame);
}

unsafe extern "C" {
    static isr32_stub_table: [usize; 61];
}

global_asm!(
    r#"
.section .text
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
IRQ32_STUB 48
IRQ32_STUB 49
IRQ32_STUB 50
IRQ32_STUB 51
IRQ32_STUB 52
IRQ32_STUB 53
IRQ32_STUB 54
IRQ32_STUB 55
IRQ32_STUB 240
IRQ32_STUB 241
IRQ32_STUB 128

/* Spurious Local APIC interrupt: must not be acknowledged. */
isr32_stub_spurious:
    iretd

.global isr32_stub_default
isr32_stub_default:
    push 0
    push 255
    jmp isr32_common_exc

isr32_common_exc:
    cld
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
    cld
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
    .long isr32_stub_48
    .long isr32_stub_49
    .long isr32_stub_50
    .long isr32_stub_51
    .long isr32_stub_52
    .long isr32_stub_53
    .long isr32_stub_54
    .long isr32_stub_55
    .long isr32_stub_default
    .long isr32_stub_240
    .long isr32_stub_241
    .long isr32_stub_spurious
    .long isr32_stub_128
"#
);

pub fn init() {
    const SYSCALL_ENTRY: usize = SYSCALL_VECTOR as usize;
    // SAFETY: Single-core early boot IDT population before enabling interrupts.
    unsafe {
        let idt = &raw mut IDT32;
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
            let addr = isr32_stub_table[stub];
            // System calls: open to Ring 3, and interrupts stay enabled.
            let type_attr = if vec == SYSCALL_ENTRY { 0xEF } else { 0x8E };
            (*idt).entries[vec] = IdtEntry32::gate(addr, type_attr);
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
