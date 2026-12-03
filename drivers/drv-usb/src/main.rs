#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! USB keyboards, mice and hubs. Sends their input to `svc.kbd`.

mod bus;
mod ehci;
mod host;
mod input;
mod ohci;
mod uhci;

use bus::Bus;
use libdelta::delta_abi::{USB_EHCI, USB_OHCI, USB_UHCI};
use libdelta::{Result, println, sleep, usb_controller};
use ohci::Ohci;
use uhci::Uhci;

const MAX_BUSES: usize = 8;
const TICK_MS: usize = 10;

enum AnyBus {
    Uhci(Bus<Uhci>),
    Ohci(Bus<Ohci>),
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let mut buses = [const { None }; MAX_BUSES];
    let controllers = || (0..).map_while(|index| usb_controller(index).ok());
    // All memory is allocated first, because `init` compares free memory.
    let slow = controllers().filter(|controller| controller.kind != USB_EHCI);
    for (bus, controller) in buses.iter_mut().zip(slow) {
        match open(controller.kind, controller.virt_base) {
            Ok(opened) => *bus = opened,
            Err(code) => println!("[usb]    Controller failed: error {code}"),
        }
    }
    for controller in controllers().filter(|controller| controller.kind == USB_EHCI) {
        ehci::give_ports_away(controller.virt_base);
    }
    println!("[usb]    {} controllers", buses.iter().flatten().count());
    // Devices need time after they got power.
    sleep(100);
    loop {
        for bus in buses.iter_mut().flatten() {
            match bus {
                AnyBus::Uhci(bus) => bus.tick(),
                AnyBus::Ohci(bus) => bus.tick(),
            }
        }
        sleep(TICK_MS);
    }
}

fn open(kind: u32, registers: usize) -> Result<Option<AnyBus>> {
    Ok(match kind {
        USB_UHCI => Some(AnyBus::Uhci(Bus::new(Uhci::open(registers)?))),
        USB_OHCI => Some(AnyBus::Ohci(Bus::new(Ohci::open(registers)?))),
        _ => None,
    })
}
