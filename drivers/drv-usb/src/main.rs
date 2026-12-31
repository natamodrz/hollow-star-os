#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! USB keyboards, mice, disks and hubs. Sends input to `svc.kbd`. The file server asks for disks.

mod bus;
mod ehci;
#[path = "../../drv-net/src/frames.rs"]
mod frames;
mod host;
mod i2c_hid;
mod input;
mod network;
mod ohci;
mod storage;
mod uhci;
mod xhci;

use bus::Bus;
use core::fmt::{self, Write};

use ehci::Ehci;
use libdelta::delta_abi::{
    I2C_DW, IpcMessage, KbdDiagPacket, MSG_KBD_ACK, MSG_SD_ACK, MSG_SD_FLUSH, MSG_SD_INFO,
    MSG_SD_READ, MSG_SD_WRITE, MSG_USB_FRAMES, MSG_USB_WAKE, SVC_USB, SdIoPacket, USB_EHCI,
    USB_OHCI, USB_UHCI, USB_XHCI, errno, pack_msg, unpack_msg,
};
use libdelta::{
    Result, Shm, may_use_sectors, port_create, port_recv_timeout, port_reply, println,
    process_user, service_register, sleep, usb_controller,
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

/// Does the same with a bus of any kind.
macro_rules! with {
    ($bus:expr, $name:ident => $action:expr) => {
        match $bus {
            AnyBus::Uhci($name) => $action,
            AnyBus::Ohci($name) => $action,
            AnyBus::Ehci($name) => $action,
            AnyBus::Xhci($name) => $action,
        }
    };
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let mut buses = [const { None }; MAX_BUSES];
    let mut i2c_buses = [const { None }; MAX_BUSES];
    // Programs can ask here what is connected.
    let port = port_create(8).and_then(|port| service_register(SVC_USB, port).map(|()| port));
    let controllers = || (0..).map_while(|index| usb_controller(index).ok());
    // All memory is allocated first, because `init` compares free memory.
    let mut free = buses.iter_mut();
    let mut free_i2c = i2c_buses.iter_mut();
    for controller in controllers() {
        if controller.kind == I2C_DW {
            if let Ok(Some(dev)) = i2c_hid::Bus::open(controller.virt_base)
                && let Some(slot) = free_i2c.next()
            {
                *slot = Some(dev);
            }
            continue;
        }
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
    let mut link: Option<network::Link> = None;
    loop {
        let mut net_active = false;
        for bus in buses.iter_mut().flatten() {
            with!(bus, bus => {
                bus.tick(&mut link);
                net_active |= bus.has_active_network();
            });
        }
        for i2c in i2c_buses.iter_mut().flatten() {
            i2c.tick();
        }
        let wait_ms = if net_active { 2 } else { TICK_MS };
        match port {
            Ok(port) => {
                if let Ok(msg) = port_recv_timeout(port, wait_ms) {
                    match msg.tag {
                        MSG_USB_WAKE => {}
                        MSG_USB_FRAMES => attach_network_frames(&msg, &mut link),
                        MSG_SD_INFO | MSG_SD_READ | MSG_SD_WRITE | MSG_SD_FLUSH => {
                            use_disk(&msg, &mut buses);
                        }
                        _ => answer(&msg, &buses),
                    }
                }
            }
            Err(_) => sleep(wait_ms),
        }
    }
}

fn attach_network_frames(msg: &IpcMessage, link: &mut Option<network::Link>) {
    let mut reply = IpcMessage::new(MSG_USB_FRAMES);
    reply.flags = 1;
    if process_user(msg.sender_pid as usize) == Ok(0)
        && let Some(bytes) = msg.payload().get(..14)
        && let Ok(id_bytes) = bytes[..8].try_into()
        && let Ok(mac) = bytes[8..14].try_into()
    {
        let shm_id = u64::from_le_bytes(id_bytes) as usize;
        if let Ok(memory) = Shm::open(shm_id)
            && let Ok(shared) = frames::Shared::new(memory)
        {
            *link = Some(network::Link::new(shared, mac));
            reply.flags = 0;
        }
    }
    let _ = port_reply(msg, &reply);
}

fn use_disk(msg: &IpcMessage, buses: &mut [Option<AnyBus>]) {
    let mut reply = IpcMessage::new(MSG_SD_ACK);
    if let Some(mut request) = unpack_msg::<SdIoPacket>(msg) {
        let mut buses = buses.iter_mut().flatten();
        let allowed = msg.tag == MSG_SD_INFO || may_use_sectors(msg.sender_pid);
        let result = if !allowed {
            Err(errno::EPERM)
        } else if request.status < 0 {
            // The number of a disk in the list of all disks.
            let mut left = -1 - request.status;
            let mut found = Err(errno::ENODEV);
            for bus in buses {
                with!(bus, bus => for number in bus.disks() {
                    if left == 0 {
                        request.count = number;
                        found = Ok(());
                    }
                    left -= 1;
                });
            }
            found
        } else {
            let answer = |bus: &mut AnyBus| with!(bus, bus => bus.use_disk(msg.tag, &mut request));
            buses.find_map(answer).unwrap_or(Err(errno::ENODEV))
        };
        request.status = result.err().unwrap_or(0) as i32;
        reply = pack_msg(MSG_SD_ACK, &request);
    }
    let _ = port_reply(msg, &reply);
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
    Ok(Some(match kind {
        USB_UHCI => AnyBus::Uhci(Bus::new(Uhci::open(registers)?)),
        USB_OHCI => AnyBus::Ohci(Bus::new(Ohci::open(registers)?)),
        USB_EHCI => AnyBus::Ehci(Bus::new(Ehci::open(registers)?)),
        USB_XHCI => AnyBus::Xhci(Bus::new(Xhci::open(registers)?)),
        _ => return Ok(None),
    }))
}
