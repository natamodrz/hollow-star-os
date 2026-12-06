//! Boot checks of Ring 3: isolation, IPC, shared memory and cleanup after processes.
//! A failure panics, and the smoke test reports it.

use libdelta::delta_abi::{IpcMessage, errno};
use libdelta::{
    port_call, port_create, port_recv, port_reply, println, service_lookup, service_register,
    shm_allow_port, shm_create, shm_unmap, spawn_elf, sys_caps, uptime_ms, wait_pid, yield_now,
};

include!("../../selftest/src/jobs.rs");

static CHILD: &[u8] = include_bytes!(env!("PROGRAM_SELFTEST"));

/// Exit codes of processes stopped by a CPU exception.
const STOPPED: usize = 128;
const NO_FPU: usize = STOPPED + 7;
const PROTECTION_FAULT: usize = STOPPED + 13;
const PAGE_FAULT: usize = STOPPED + 14;

pub fn run() {
    let port = port_create(4).expect("port");
    service_register(SVC_TEST, port).expect("name is free");

    // The first round may leave page tables behind in `init` itself.
    share(port);
    let before = free_memory();

    println!("[init]   Expect stopped processes: each one tries something forbidden");
    check(port, JOB_EXIT, OK);
    check(port, JOB_READ_KERNEL, PAGE_FAULT);
    check(port, JOB_READ_NULL, PAGE_FAULT);
    check(port, JOB_WRITE_CONSTANT, PAGE_FAULT);
    check(port, JOB_WRITE_PROTECTED, PAGE_FAULT);
    check(port, JOB_DISABLE_INTERRUPTS, PROTECTION_FAULT);
    check(port, JOB_USE_PORT, PROTECTION_FAULT);
    check(port, JOB_USE_FPU, NO_FPU);
    if data_is_not_executable() {
        check(port, JOB_RUN_DATA, PAGE_FAULT);
    }
    check(port, JOB_BAD_POINTERS, OK);
    check(port, JOB_MEMORY, OK);
    server_death(port);
    for _ in 0..40 {
        share(port);
        check(port, JOB_EXIT, OK);
    }

    // Kernel stacks are freed shortly after the exit code arrives. Drivers that run meanwhile
    // may also take memory, so this does not wait forever (seen on CDs started with a BIOS).
    let start = uptime_ms();
    while free_memory() < before && uptime_ms() - start < 3000 {
        yield_now();
    }
    match before.saturating_sub(free_memory()) / 1024 {
        0 => println!("[init]   Isolation, IPC, shared memory and cleanup OK"),
        kib => println!(
            "[init]   Isolation, IPC and shared memory OK; {kib} KiB in use since the checks"
        ),
    }
}

/// 32-bit paging has no such protection, and old PCs may lack it or have it disabled in the BIOS.
#[cfg(target_arch = "x86")]
fn data_is_not_executable() -> bool {
    false
}

#[cfg(target_arch = "x86_64")]
fn data_is_not_executable() -> bool {
    const FEATURES: u32 = 0x8000_0001;
    const NX: u32 = 1 << 20;
    core::arch::x86_64::__cpuid(FEATURES).edx & NX != 0
}

fn free_memory() -> u64 {
    sys_caps().expect("system info").ram_free_bytes
}

/// Starts a child and gives it a job.
fn start(port: usize, job: u64, argument: u32) -> usize {
    let pid = spawn_elf("selftest", CHILD).expect("child starts");
    let mut order = IpcMessage::new(job);
    order.flags = argument;
    port_reply(&next(port, ASK_JOB), &order).expect("child waits");
    pid
}

fn next(port: usize, tag: u64) -> IpcMessage {
    let msg = port_recv(port).expect("message from the child");
    assert_eq!(msg.tag, tag);
    msg
}

fn check(port: usize, job: u64, expected: usize) {
    assert_eq!(wait_pid(start(port, job, 0)), Ok(expected), "job {job}");
}

/// A server that dies must not leave its client waiting.
fn server_death(port: usize) {
    let pid = start(port, JOB_DIE_AS_SERVER, 0);
    let ready = next(port, READY);
    let child = service_lookup(SVC_TEST_CHILD).expect("child registered");
    port_reply(&ready, &IpcMessage::new(0)).expect("child waits");
    let answer = port_call(child, &IpcMessage::new(1));
    assert_eq!(answer.err(), Some(errno::EIO));
    assert_eq!(wait_pid(pid), Ok(OK));
    let gone = port_call(child, &IpcMessage::new(1));
    assert_eq!(gone.err(), Some(errno::ENOENT));
}

fn share(port: usize) {
    let (id, memory) = shm_create(SHARED_BYTES).expect("shared memory");
    // SAFETY: the region has this size, and the child does not touch it outside its turn.
    unsafe { memory.write_bytes(0x11, SHARED_BYTES) };
    let pid = start(port, JOB_SHARE, id as u32);
    let ready = next(port, READY);
    let child = service_lookup(SVC_TEST_CHILD).expect("child registered");
    shm_allow_port(id, child).expect("region is ours");
    port_reply(&ready, &IpcMessage::new(0)).expect("child waits");
    assert_eq!(wait_pid(pid), Ok(OK));
    for i in 0..SHARED_BYTES {
        // SAFETY: `i` is inside the region, and the child is gone.
        assert_eq!(unsafe { memory.add(i).read() }, 0x22);
    }
    // SAFETY: `memory` is not used after this.
    unsafe { shm_unmap(id) }.expect("region is mapped");
}
