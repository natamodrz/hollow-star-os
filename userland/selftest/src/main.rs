#![no_std]
#![no_main]

//! Child process of the boot checks. It asks `init` what to do and reports through its exit code:
//! `OK`, or the code the kernel sets when it stops a process for a forbidden access.

use core::arch::asm;

use libdelta::delta_abi::{APP_NAME, IpcMessage, SyscallId, errno, kernel_console, vm_prot};
use libdelta::{
    getpid, port_call, port_create, port_recv, port_recv_timeout, port_try_send, service_lookup,
    service_register, shm_map, shm_unmap, syscall, vm_allocate, vm_protect,
};

include!("jobs.rs");

#[cfg(target_arch = "x86")]
const KERNEL_ADDRESS: usize = 0xC010_0000;
#[cfg(target_arch = "x86_64")]
const KERNEL_ADDRESS: usize = 0xFFFF_FFFF_8010_0000;

static CONSTANT: u32 = 1;

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let init = service_lookup(SVC_TEST).expect("init runs the test service");
    let order = port_call(init, &IpcMessage::new(ASK_JOB)).expect("init answers");
    match order.tag {
        JOB_EXIT => {}
        JOB_READ_KERNEL => drop(read(KERNEL_ADDRESS)),
        JOB_READ_NULL => drop(read(0)),
        JOB_WRITE_CONSTANT => write(&raw const CONSTANT as usize),
        JOB_DISABLE_INTERRUPTS => {
            // SAFETY: the CPU must refuse this.
            unsafe { asm!("cli") }
        }
        JOB_USE_PORT => {
            // SAFETY: the CPU must refuse this, because only the serial driver has the port.
            unsafe { asm!("out dx, al", in("dx") 0x3F8u16, in("al") b'!') }
        }
        JOB_USE_FPU => {
            // SAFETY: hardware x87/SSE FPU is enabled and saved per thread; `fninit` must succeed.
            unsafe { asm!("fninit") }
        }
        JOB_RUN_DATA => {
            let page = vm_allocate(1).expect("memory");
            run_return_instruction(page);
        }
        JOB_BAD_POINTERS => bad_pointers(),
        JOB_MEMORY => memory(),
        JOB_WRITE_PROTECTED => {
            let page = vm_allocate(1).expect("memory");
            // SAFETY: the forbidden write below is the point of this test.
            unsafe { vm_protect(page, 1, vm_prot::RO) }.expect("protect");
            write(page as usize);
        }
        JOB_SHARE => share(init, order.flags as usize),
        JOB_DIE_AS_SERVER => {
            let port = port_create(1).expect("port");
            service_register(SVC_TEST_CHILD, port).expect("name is free");
            port_call(init, &IpcMessage::new(READY)).expect("init answers");
            // Exits with the request unanswered.
            port_recv(port).expect("request from init");
        }
        _ => return 1,
    }
    OK
}

fn read(address: usize) -> u32 {
    // SAFETY: the tests expect the CPU to refuse this.
    unsafe { (address as *const u32).read_volatile() }
}

fn write(address: usize) {
    // SAFETY: as in `read`.
    unsafe { (address as *mut u32).write_volatile(2) }
}

/// Writes `ret` to the page and calls it.
fn run_return_instruction(page: *mut u8) {
    // SAFETY: the page is writable, and `ret` is a complete function.
    unsafe {
        page.write_volatile(0xC3);
        core::mem::transmute::<*mut u8, extern "C" fn()>(page)();
    }
}

/// System calls must refuse addresses the program itself could not use.
fn bad_pointers() {
    let port = port_create(1).expect("port");
    // A full port says so instead of waiting, and nothing is left of that later.
    assert_eq!(port_try_send(port, &IpcMessage::new(READY)), Ok(()));
    assert_eq!(
        port_try_send(port, &IpcMessage::new(READY)),
        Err(errno::EAGAIN)
    );
    assert_eq!(port_recv(port).map(|msg| msg.tag), Ok(READY));
    let empty = port_recv_timeout(port, 20).map(|msg| msg.tag);
    assert_eq!(empty, Err(errno::EAGAIN));
    let read_only = &raw const CONSTANT as usize;
    // The last one runs past the end of the program's memory (after the start information).
    for address in [0, KERNEL_ADDRESS, usize::MAX - 8, 0x8000_0000 - 8] {
        // SAFETY: the kernel must not touch these addresses.
        let sent = unsafe { syscall(SyscallId::PortSend, [port, address, 0, 0]) };
        assert_eq!(sent, Err(errno::EFAULT));
    }
    for address in [KERNEL_ADDRESS, read_only] {
        // SAFETY: as above.
        let written = unsafe { syscall(SyscallId::GetSysCaps, [address, 0, 0, 0]) };
        assert_eq!(written, Err(errno::EFAULT));
        // SAFETY: as above.
        let name = unsafe { syscall(SyscallId::ProcessApp, [getpid(), address, 0, 0]) };
        assert_eq!(name, Err(errno::EFAULT));
    }
    for (address, len, code) in [
        (KERNEL_ADDRESS, 8, errno::EFAULT),
        (read_only, APP_NAME + 1, errno::EINVAL),
        (read_only, usize::MAX, errno::EINVAL),
    ] {
        // SAFETY: as above.
        let set = unsafe { syscall(SyscallId::SetChildApp, [address, len, 0, 0]) };
        assert_eq!(set, Err(code));
    }
    // SAFETY: takes no pointers.
    let unknown = unsafe { syscall(SyscallId::MapFbPhys, [0xB8000, 4096, 0, 0]) };
    assert_eq!(unknown, Err(errno::EPERM));
    // Only the file server may let a program use the kernel console, and it has let nobody in.
    for what in kernel_console::ALLOW..=kernel_console::CRASH {
        let refused = libdelta::kernel_console(what, 1, 0x80, 0);
        assert_eq!(refused, Err(errno::EPERM));
    }
}

fn memory() {
    let pages = vm_allocate(3).expect("memory");
    // SAFETY: the three pages belong to this program, and only the last one changes its rights.
    unsafe {
        assert!((0..3 * 4096).all(|i| pages.add(i).read() == 0));
        pages.write_bytes(0xAA, 3 * 4096);
        let last = pages.add(2 * 4096);
        let both = vm_protect(last, 1, vm_prot::WRITE | vm_prot::EXEC);
        assert_eq!(both, Err(errno::EPERM));
        last.write(0xC3);
        vm_protect(last, 1, vm_prot::RX).expect("protect");
        core::mem::transmute::<*mut u8, extern "C" fn()>(last)();
    }
    let other = vm_allocate(1).expect("memory");
    assert_ne!(pages, other);
}

/// Shared memory must be closed to us until `init` allows it.
fn share(init: usize, id: usize) {
    assert_eq!(shm_map(id), Err(errno::EPERM));
    let port = port_create(1).expect("port");
    service_register(SVC_TEST_CHILD, port).expect("name is free");
    port_call(init, &IpcMessage::new(READY)).expect("init answers");
    let (memory, size) = shm_map(id).expect("init allowed it");
    assert_eq!(size, SHARED_BYTES);
    // Mapped twice, it stays after it was unmapped once.
    assert_eq!(shm_map(id), Ok((memory, size)));
    // SAFETY: `memory` is still mapped, as its first reading below shows.
    unsafe { shm_unmap(id) }.expect("region is mapped");
    // SAFETY: `init` waits for our exit before it uses the memory again.
    let memory = unsafe { core::slice::from_raw_parts_mut(memory, size) };
    assert!(memory.iter().all(|&b| b == 0x11));
    memory.fill(0x22);
}
