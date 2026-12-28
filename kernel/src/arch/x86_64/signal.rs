//! Signal handlers on `x86_64`: the kernel saves the registers of the program in a
//! [`Frame`] on its stack, below the red zone, and starts the handler code with `rdi` = signal and
//! `rsi` = frame. `SignalReturn` puts the registers back.

use delta_abi::signal::{Frame, SEGV, SIGNALED};

use super::idt::TrapFrame64;
use crate::arch::paging::SPACE_END;
use crate::proc::{self, user};

/// Bytes below the stack pointer that the program may use without moving it.
const RED_ZONE: u64 = 128;
/// Flags a program may change: carry, parity, adjust, zero, sign, direction, overflow.
const USER_FLAGS: u64 = 0xCD5;
/// Interrupts on, and the bit that is always set.
const FIXED_FLAGS: u64 = 0x202;
const DIRECTION: u64 = 0x400;

fn words(f: &TrapFrame64) -> [u64; 22] {
    [
        f.r15, f.r14, f.r13, f.r12, f.r11, f.r10, f.r9, f.r8, f.rbp, f.rdi, f.rsi, f.rdx, f.rcx,
        f.rbx, f.rax, f.vector, f.err_code, f.rip, f.cs, f.rflags, f.rsp, f.ss,
    ]
}

fn from_words(w: [u64; 22]) -> TrapFrame64 {
    let [
        r15,
        r14,
        r13,
        r12,
        r11,
        r10,
        r9,
        r8,
        rbp,
        rdi,
        rsi,
        rdx,
        rcx,
        rbx,
        rax,
        vector,
        err_code,
        rip,
        cs,
        rflags,
        rsp,
        ss,
    ] = w;
    TrapFrame64 {
        r15,
        r14,
        r13,
        r12,
        r11,
        r10,
        r9,
        r8,
        rbp,
        rdi,
        rsi,
        rdx,
        rcx,
        rbx,
        rax,
        vector,
        err_code,
        rip,
        cs,
        rflags,
        rsp,
        ss,
    }
}

/// Before going back to a program: runs what its signals ask for, and starts a handler.
pub fn deliver(frame: &mut TrapFrame64) {
    if frame.cs & 3 != 3 || !crate::signal::waiting() {
        return;
    }
    crate::arch::enable_irqs();
    let Some(handler) = crate::signal::next() else {
        return;
    };
    let saved = Frame {
        registers: words(frame),
        mask: handler.mask,
        _pad: 0,
    };
    let size = core::mem::size_of::<Frame>() as u64;
    let at = (frame.rsp.wrapping_sub(RED_ZONE + size)) & !15;
    let me = proc::current();
    if user::write_value(me.space, at as usize, &saved).is_err() {
        proc::exit(SIGNALED | SEGV as usize);
    }
    frame.rip = handler.entry as u64;
    frame.rsp = at;
    frame.rdi = u64::from(handler.number);
    frame.rsi = at;
    frame.rflags &= !DIRECTION;
}

/// The program ran an unknown instruction. If it is `syscall` in foreign code, starts the handler
/// for that and returns `true`.
pub fn start_foreign_call(frame: &mut TrapFrame64) -> bool {
    const SYSCALL: [u8; 2] = [0x0F, 0x05];
    let Some(handler) = crate::sched::foreign().handler_for(frame.rip as usize) else {
        return false;
    };
    crate::arch::enable_irqs();
    let me = proc::current();
    if user::read_value::<[u8; 2]>(me.space, frame.rip as usize) != Ok(SYSCALL) {
        return false;
    }
    frame.rip += SYSCALL.len() as u64;
    // What the instruction leaves in these registers.
    frame.rcx = frame.rip;
    frame.r11 = frame.rflags;
    let saved = Frame {
        registers: words(frame),
        mask: crate::sched::signal::mask(),
        _pad: 0,
    };
    let sp = crate::sched::foreign().stack_for(frame.rsp as usize, RED_ZONE as usize);
    let Some(at) = crate::foreign::save(sp, &saved) else {
        proc::exit(SIGNALED | SEGV as usize);
    };
    frame.rip = handler as u64;
    frame.rsp = at as u64;
    frame.rdi = at as u64;
    frame.rflags &= !DIRECTION;
    true
}

/// `SignalReturn`: the registers from the frame at `rdi`, with the segments and privileged flags
/// of the kernel's choice.
pub fn restore(frame: &mut TrapFrame64) {
    let me = proc::current();
    let Ok(saved) = user::read_value::<Frame>(me.space, frame.rdi as usize) else {
        proc::exit(SIGNALED | SEGV as usize);
    };
    let mut restored = from_words(saved.registers);
    if restored.rip >= SPACE_END as u64 || restored.rsp > SPACE_END as u64 {
        proc::exit(SIGNALED | SEGV as usize);
    }
    restored.cs = frame.cs;
    restored.ss = frame.ss;
    restored.rflags = (restored.rflags & USER_FLAGS) | FIXED_FLAGS;
    *frame = restored;
    crate::sched::signal::set_mask(saved.mask);
}
