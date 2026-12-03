#![no_std]
#![no_main]

use libdelta::{getpid, println};

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    println!("Hello from Ring 3! I am process {}.", getpid());
    0
}
