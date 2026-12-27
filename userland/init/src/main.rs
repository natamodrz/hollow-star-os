#![no_std]
#![no_main]

//! First process. Checks that the kernel keeps programs apart, then keeps the shell running.

mod checks;
mod drivers;

use libdelta::delta_abi::{
    DesktopPacket, IpcMessage, MSG_DESKTOP_CONNECT, MSG_DESKTOP_REFRESH_CFG,
    MSG_DESKTOP_START_STEP, SVC_DESKTOP, SVC_GUARDIAN, SVC_UART, SVC_VFS, pack_msg,
};
use libdelta::{
    fs, port_call, println, service_lookup, sleep_ms, spawn_elf, sys_caps, wait_for_service,
    wait_pid,
};

static VFSD: &[u8] = include_bytes!(env!("PROGRAM_VFSD"));
static NETFS: &[u8] = include_bytes!(env!("PROGRAM_NETFS"));
static SWAPD: &[u8] = include_bytes!(env!("PROGRAM_SWAPD"));
static PIPES: &[u8] = include_bytes!(env!("PROGRAM_PIPES"));
static GUARDIAN: &[u8] = include_bytes!(env!("PROGRAM_GUARDIAN"));
static SHELL: &[u8] = include_bytes!(env!("PROGRAM_SHELL"));

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    wait_for_service(SVC_UART);
    println!("[init]   Serial driver is running in Ring 3");
    // Wait until the desktop has its memory, because the checks compare free memory.
    let desktop = service_lookup(SVC_DESKTOP);
    if let Ok(port) = desktop {
        let size = pack_msg(MSG_DESKTOP_CONNECT, &DesktopPacket::empty());
        let _ = port_call(port, &size);
    }
    show_step(1);
    start_files();
    show_step(2);
    checks::run();
    let cpus = sys_caps().map_or(0, |caps| caps.cpu_count);
    println!("[status] Milestone M5 OK ({cpus} CPUs)");
    drivers::start();
    // After the checks, which compare free memory. Without a swap file it waits until there is one.
    if let Err(code) = spawn_elf("swapd", SWAPD) {
        println!("[init]   Cannot start the pager: error {code}");
    }
    show_step(3);
    if let Ok(port) = desktop {
        let _ = port_call(port, &IpcMessage::new(MSG_DESKTOP_REFRESH_CFG));
    }
    loop {
        match spawn_elf("shell", SHELL).and_then(wait_pid) {
            Ok(code) => println!("[init]   Shell ended with code {code}, starting it again"),
            // Maybe there is memory later.
            Err(code) => println!("[init]   Cannot start the shell: error {code}"),
        }
        // Keeps the computer usable when the shell cannot work.
        sleep_ms(1000);
    }
}

/// Tells the user how far the start is.
fn show_step(step: u64) {
    if let Ok(port) = service_lookup(SVC_DESKTOP) {
        let mut packet = DesktopPacket::empty();
        packet.arg = step;
        let _ = port_call(port, &pack_msg(MSG_DESKTOP_START_STEP, &packet));
    }
}

/// Starts the file server and waits until it has checked all disks.
fn start_files() {
    // Pipes between programs in C, which nothing waits for.
    if let Err(code) = spawn_elf("pipes", PIPES) {
        println!("[init]   Cannot start the pipe server: error {code}");
    }
    if let Err(code) = spawn_elf("vfsd", VFSD) {
        println!("[init]   Cannot start the file server: error {code}");
        return;
    }
    // Connects to other computers only when the user asks for it.
    if let Err(code) = spawn_elf("netfs", NETFS) {
        println!("[init]   Cannot start the server of network drives: error {code}");
    }
    // Asks before a program gets the rights of the system.
    match spawn_elf("guardian", GUARDIAN) {
        // The checks after this look at the free memory.
        Ok(_) => _ = wait_for_service(SVC_GUARDIAN),
        Err(code) => println!("[init]   Cannot start Guardian: error {code}"),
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
