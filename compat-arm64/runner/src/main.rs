#![no_std]
#![no_main]

//! Runs the ARM64 program that the kernel put at `ARM64_PROGRAM`, instruction by instruction,
//! and passes its system calls to the kernel.

use compat_arm64::bridge::{Kernel, system_call};
use compat_arm64::cpu::{Cpu, Memory, Stop};
use compat_arm64::image::Image;
use delta_abi::{ARM64_PROGRAM, ARM64_PROGRAM_MAX, SyscallId};
use libdelta::{println, syscall, vm_allocate};

const PAGE: usize = 4096;
/// Programs of the Deck edition get as much from their kernel.
const STACK_PAGES: usize = 64;
/// Addresses that Ring-3 programs may use.
const USER: core::ops::Range<u64> = 0x1000..0x8000_0000;
/// Instructions between checks; the kernel switches programs anyway.
const BUDGET: u64 = 1 << 20;

/// Guest memory: the program lies elsewhere in the runner, everything else (stack, shared
/// memory, pages from `VmAllocate`) at the same address.
struct Guest {
    image: Image,
    program: &'static mut [u8],
}

impl Memory for Guest {
    fn bytes(&mut self, address: u64, len: usize) -> Option<&mut [u8]> {
        let end = address.checked_add(len as u64)?;
        if address >= self.image.start && address < self.image.end {
            let at = (address - self.image.start) as usize;
            return self.program.get_mut(at..at + len);
        }
        if address < USER.start || end > USER.end {
            return None;
        }
        // SAFETY: the address lies in user memory of this process. Unmapped pages fault, which
        // ends the runner like the program would end on its own computer. The guest may only
        // damage the runner, never other processes.
        Some(unsafe { core::slice::from_raw_parts_mut(address as usize as *mut u8, len) })
    }
}

struct Native;

impl Kernel for Native {
    fn call(&mut self, id: SyscallId, args: [usize; 4]) -> isize {
        // SAFETY: the bridge gave addresses of guest memory that hold what the call accesses.
        match unsafe { syscall(id, args) } {
            Ok(value) => value as isize,
            Err(code) => code,
        }
    }
}

fn start() -> Result<(Cpu, Guest), &'static str> {
    // SAFETY: the kernel mapped the length and the program read-only before the runner started.
    let elf = unsafe {
        let length = (ARM64_PROGRAM as *const u64).read() as usize;
        if length > ARM64_PROGRAM_MAX {
            return Err("program too big");
        }
        core::slice::from_raw_parts((ARM64_PROGRAM + PAGE) as *const u8, length)
    };
    let image = Image::of(elf).map_err(|_| "not an ARM64 program")?;
    let memory = vm_allocate(image.bytes() / PAGE).map_err(|_| "no memory for the program")?;
    // SAFETY: `vm_allocate` gave that many zeroed, writable pages only to this slice.
    let program = unsafe { core::slice::from_raw_parts_mut(memory, image.bytes()) };
    image.load(elf, program).map_err(|_| "broken program")?;
    let stack = vm_allocate(STACK_PAGES).map_err(|_| "no memory for the stack")?;
    let top = stack as u64 + (STACK_PAGES * PAGE) as u64;
    Ok((Cpu::new(image.entry, top), Guest { image, program }))
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let (mut cpu, mut guest) = match start() {
        Ok(started) => started,
        Err(reason) => {
            println!("arm64: {reason}");
            return 1;
        }
    };
    loop {
        match cpu.run(&mut guest, BUDGET) {
            Stop::Svc(0) => system_call(&mut cpu, &mut guest, &mut Native),
            Stop::Budget => {}
            stop => {
                println!("arm64: {stop:x?} at {:#x}", cpu.pc);
                return 1;
            }
        }
    }
}
