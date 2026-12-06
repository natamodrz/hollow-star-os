//! Signal handlers on `x86`: the kernel saves the registers of the program in a [`Frame`] on its
//! stack and starts the handler code with `eax` = signal and `edx` = frame. `SignalReturn` puts
//! the registers back.

use delta_abi::signal::{Frame, SEGV, SIGNALED};

use super::idt::TrapFrame32;
use crate::proc::{self, user};

/// Flags a program may change: carry, parity, adjust, zero, sign, direction, overflow.
const USER_FLAGS: u32 = 0xCD5;
/// Interrupts on, and the bit that is always set.
const FIXED_FLAGS: u32 = 0x202;
const DIRECTION: u32 = 0x400;

/// The stack pointer and stack segment of the program, which the CPU pushed right after the
/// frame when it left Ring 3.
fn user_stack(frame: &mut TrapFrame32) -> &mut [u32; 2] {
    let address = &raw mut *frame;
    // SAFETY: callers check that the frame comes from Ring 3, so the CPU pushed these two words
    // after it on the same kernel stack, and they live as long as the frame.
    unsafe { &mut *(address.add(1) as *mut [u32; 2]) }
}

fn words(f: &TrapFrame32, [esp, ss]: [u32; 2]) -> [u32; 16] {
    [
        f.ds,
        f.edi,
        f.esi,
        f.ebp,
        f.esp_ignored,
        f.ebx,
        f.edx,
        f.ecx,
        f.eax,
        f.vector,
        f.err_code,
        f.eip,
        f.cs,
        f.eflags,
        esp,
        ss,
    ]
}

/// Before going back to a program: runs what its signals ask for, and starts a handler.
pub fn deliver(frame: &mut TrapFrame32) {
    if frame.cs & 3 != 3 || !crate::signal::waiting() {
        return;
    }
    crate::arch::enable_irqs();
    let Some(handler) = crate::signal::next() else {
        return;
    };
    let stack = *user_stack(frame);
    let saved = Frame {
        registers: words(frame, stack),
        mask: handler.mask,
        _pad: 0,
    };
    let size = core::mem::size_of::<Frame>() as u32;
    let at = stack[0].wrapping_sub(size) & !15;
    let me = proc::current();
    if user::write_value(me.space, at as usize, &saved).is_err() {
        proc::exit(SIGNALED | SEGV as usize);
    }
    frame.eip = handler.entry as u32;
    frame.eax = handler.number;
    frame.edx = at;
    frame.eflags &= !DIRECTION;
    user_stack(frame)[0] = at;
}

/// `SignalReturn`: the registers from the frame at `ebx`, with the segments and privileged flags
/// of the kernel's choice.
pub fn restore(frame: &mut TrapFrame32) {
    let me = proc::current();
    let Ok(saved) = user::read_value::<Frame>(me.space, frame.ebx as usize) else {
        proc::exit(SIGNALED | SEGV as usize);
    };
    // The segments stay those of the kernel's choice.
    let [
        _,
        edi,
        esi,
        ebp,
        _,
        ebx,
        edx,
        ecx,
        eax,
        _,
        _,
        eip,
        _,
        eflags,
        esp,
        _,
    ] = saved.registers;
    frame.edi = edi;
    frame.esi = esi;
    frame.ebp = ebp;
    frame.ebx = ebx;
    frame.edx = edx;
    frame.ecx = ecx;
    frame.eax = eax;
    frame.eip = eip;
    frame.eflags = (eflags & USER_FLAGS) | FIXED_FLAGS;
    user_stack(frame)[0] = esp;
    crate::sched::signal::set_mask(saved.mask);
}
