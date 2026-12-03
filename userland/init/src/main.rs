#![no_std]
#![no_main]

//! First process. Checks that the kernel keeps programs apart, then keeps the shell running.

mod checks;

use libdelta::delta_abi::SVC_UART;
use libdelta::{println, spawn_elf, sys_caps, wait_for_service, wait_pid};

static SHELL: &[u8] = include_bytes!(env!("PROGRAM_SHELL"));

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    wait_for_service(SVC_UART);
    println!("[init]   Serial driver is running in Ring 3");
    checks::run();
    let cpus = sys_caps().map_or(0, |caps| caps.cpu_count);
    println!("[status] Milestone M4 OK ({cpus} CPUs)");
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
