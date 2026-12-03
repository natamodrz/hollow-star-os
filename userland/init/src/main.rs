#![no_std]
#![no_main]

//! First process. Checks that the kernel keeps programs apart, then keeps the shell running.

mod checks;

use libdelta::delta_abi::{SVC_UART, SVC_VFS};
use libdelta::{fs, println, spawn_elf, sys_caps, wait_for_service, wait_pid};

static VFSD: &[u8] = include_bytes!(env!("PROGRAM_VFSD"));
static SHELL: &[u8] = include_bytes!(env!("PROGRAM_SHELL"));

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    wait_for_service(SVC_UART);
    println!("[init]   Serial driver is running in Ring 3");
    start_files();
    checks::run();
    let cpus = sys_caps().map_or(0, |caps| caps.cpu_count);
    println!("[status] Milestone M5 OK ({cpus} CPUs)");
    loop {
        match spawn_elf("shell", SHELL).and_then(wait_pid) {
            Ok(code) => println!("[init]   Shell ended with code {code}, starting it again"),
            Err(code) => {
                println!("[init]   Cannot start the shell: error {code}");
                return 1;
            }
        }
    }
}

/// Starts the file server and waits until it has checked all disks.
fn start_files() {
    if let Err(code) = spawn_elf("vfsd", VFSD) {
        println!("[init]   Cannot start the file server: error {code}");
        return;
    }
    wait_for_service(SVC_VFS);
    let mut count = 0;
    let result = fs::partitions(|partition| {
        let mib = partition.total_bytes / (1024 * 1024);
        println!("[files]  {}: {}, {mib} MiB", partition.path, partition.kind);
        count += 1;
    });
    match result {
        Ok(()) if count == 0 => println!("[files]  No disk with a known file system"),
        Ok(()) => {}
        Err(code) => println!("[files]  The file server failed: error {code}"),
    }
}
