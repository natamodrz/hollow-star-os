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
mod xhci;

use bus::Bus;
use core::fmt::{self, Write};

use ehci::Ehci;
use libdelta::delta_abi::{
    IpcMessage, KbdDiagPacket, MSG_KBD_ACK, SVC_USB, USB_EHCI, USB_OHCI, USB_UHCI, USB_XHCI,
    pack_msg, unpack_msg,
};
use libdelta::{
    Result, port_create, port_recv_timeout, port_reply, println, service_register, sleep,
    usb_controller,
};
use libdelta_ui::Text;
use ohci::Ohci;
use uhci::Uhci;
use xhci::Xhci;

const MAX_BUSES: usize = 8;
const TICK_MS: usize = 10;

#[expect(
    clippy::large_enum_variant,
    reason = "there are only a few and no heap"
)]
enum AnyBus {
    Uhci(Bus<Uhci>),
    Ohci(Bus<Ohci>),
    Ehci(Bus<Ehci>),
    Xhci(Bus<Xhci>),
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let mut buses = [const { None }; MAX_BUSES];
    // Programs can ask here what is connected.
    let port = port_create(8).and_then(|port| service_register(SVC_USB, port).map(|()| port));
    let controllers = || (0..).map_while(|index| usb_controller(index).ok());
    // All memory is allocated first, because `init` compares free memory.
    let mut free = buses.iter_mut();
    for controller in controllers() {
        match open(controller.kind, controller.virt_base) {
            Ok(None) => {}
            Ok(opened) => {
                if let Some(bus) = free.next() {
                    *bus = opened;
                }
            }
            Err(code) => println!("[usb]    Controller failed: error {code}"),
        }
    }
    println!("[usb]    {} controllers", buses.iter().flatten().count());
    // Devices need time after they got power.
    sleep(100);
    loop {
        for bus in buses.iter_mut().flatten() {
            match bus {
                AnyBus::Uhci(bus) => bus.tick(),
                AnyBus::Ohci(bus) => bus.tick(),
                AnyBus::Ehci(bus) => bus.tick(),
                AnyBus::Xhci(bus) => bus.tick(),
            }
        }
        match port {
            Ok(port) => {
                if let Ok(msg) = port_recv_timeout(port, TICK_MS) {
                    answer(&msg, &buses);
                }
            }
            Err(_) => sleep(TICK_MS),
        }
    }
}

/// Sends one line about the controllers and their devices.
fn answer(msg: &IpcMessage, buses: &[Option<AnyBus>]) {
    let mut reply = KbdDiagPacket::empty();
    if let Some(request) = unpack_msg::<KbdDiagPacket>(msg) {
        let mut text = Text::<80>::default();
        let mut line = |args: fmt::Arguments| {
            if reply.count == request.line {
                let _ = text.write_fmt(args);
            }
            reply.count = reply.count.saturating_add(1);
        };
        for bus in buses.iter().flatten() {
            match bus {
                AnyBus::Uhci(bus) => bus.describe("UHCI", &mut line),
                AnyBus::Ohci(bus) => bus.describe("OHCI", &mut line),
                AnyBus::Ehci(bus) => bus.describe("EHCI", &mut line),
                AnyBus::Xhci(bus) => bus.describe("xHCI", &mut line),
            }
        }
        reply.line = request.line;
        reply.len = text.len() as u8;
        reply.text[..text.len()].copy_from_slice(text.as_bytes());
    }
    let _ = port_reply(msg, &pack_msg(MSG_KBD_ACK, &reply));
}

fn open(kind: u32, registers: usize) -> Result<Option<AnyBus>> {
    Ok(match kind {
        USB_UHCI => Some(AnyBus::Uhci(Bus::new(Uhci::open(registers)?))),
        USB_OHCI => Some(AnyBus::Ohci(Bus::new(Ohci::open(registers)?))),
        USB_EHCI => Ehci::open(registers)?.map(|host| AnyBus::Ehci(Bus::new(host))),
        USB_XHCI => Some(AnyBus::Xhci(Bus::new(Xhci::open(registers)?))),
        _ => None,
    })
}
