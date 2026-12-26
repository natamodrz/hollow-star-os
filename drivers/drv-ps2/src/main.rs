#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! Input server (`svc.kbd`) for keyboards, mice and touchpads on the PS/2 controller. Most BIOSes
//! also present USB keyboards and mice this way. Runs in Ring 3.

mod controller;
mod keyboard;
mod pointer;

use controller::{Controller, Device};
use keyboard::Keyboard;
use libdelta::delta_abi::{
    IpcMessage, KbdPacket, MSG_IRQ_NOTIFY, MSG_KBD_ACK, MSG_KBD_POINTER, MSG_KBD_READ,
    MSG_KBD_USB_KEY, MSG_KBD_USB_POINTER, SVC_KBD, pack_msg, unpack_msg,
};
use libdelta::{
    Result, irq_ack, irq_bind, port_create, port_recv, port_recv_timeout, port_reply, println,
    process_user, service_register, uptime_ms,
};
use pointer::Pointer;

const KEYBOARD_IRQ: u32 = 1;
const POINTER_IRQ: u32 = 12;

/// Events nobody has read yet. Drops new ones when full.
struct Queue<T, const N: usize> {
    items: [T; N],
    start: usize,
    len: usize,
}

impl<T: Copy, const N: usize> Queue<T, N> {
    const fn new(empty: T) -> Self {
        Self {
            items: [empty; N],
            start: 0,
            len: 0,
        }
    }

    fn push(&mut self, item: T) {
        if self.len < N {
            self.items[(self.start + self.len) % N] = item;
            self.len += 1;
        }
    }

    fn pop(&mut self) -> Option<T> {
        let item = self.items[self.start];
        self.len = self.len.checked_sub(1)?;
        self.start = (self.start + 1) % N;
        Some(item)
    }

    fn last(&mut self) -> Option<&mut T> {
        let last = self.len.checked_sub(1)?;
        Some(&mut self.items[(self.start + last) % N])
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    serve().map_or(1, |()| 0)
}

fn serve() -> Result<()> {
    let port = port_create(16)?;
    // Early requests wait until the devices are ready.
    service_register(SVC_KBD, port)?;
    let controller = Controller;
    let device = controller.start();
    let mut keyboard = Keyboard::default();
    let mut pointer = Pointer::new(device);
    println!(
        "[input]  PS/2 keyboard{}",
        match device {
            Some(Device::Touchpad) => " and Synaptics touchpad",
            Some(Device::Mouse(_)) => " and pointer",
            None => "",
        }
    );
    let mut usb_driver = None;
    irq_bind(port, KEYBOARD_IRQ)?;
    irq_bind(port, POINTER_IRQ)?;

    loop {
        let msg = if pointer.waits() {
            let msg = port_recv_timeout(port, 20);
            pointer.tick(uptime_ms());
            let Ok(msg) = msg else { continue };
            msg
        } else {
            port_recv(port)?
        };
        // Only the desktop reads keys and the pointer, and only the USB driver adds some. Other
        // programs could hear passwords, or answer Guardian in the place of the user.
        let system = |msg: &IpcMessage| process_user(msg.sender_pid as usize) == Ok(0);
        let reply = match msg.tag {
            MSG_IRQ_NOTIFY => {
                // Cap bytes drained per IRQ so a floating or wedged i8042 controller cannot
                // starve `irq_ack` and desktop IPC reads.
                for _ in 0..64 {
                    let Some((byte, from_pointer)) = controller.input() else {
                        break;
                    };
                    if from_pointer {
                        pointer.byte(byte, uptime_ms());
                    } else {
                        keyboard.byte(byte);
                    }
                }
                if pointer.is_confused() && device == Some(Device::Touchpad) {
                    println!("[input]  The touchpad becomes a mouse");
                    pointer = Pointer::new(Some(controller.start_mouse()));
                }
                irq_ack(msg.flags)?;
                continue;
            }
            _ if !system(&msg) => IpcMessage::new(MSG_KBD_ACK),
            MSG_KBD_READ => {
                let none = KbdPacket {
                    kind: 0,
                    ch: 0,
                    _pad: [0; 2],
                };
                pack_msg(MSG_KBD_ACK, &keyboard.events.pop().unwrap_or(none))
            }
            MSG_KBD_USB_KEY | MSG_KBD_USB_POINTER => {
                // The USB driver starts before all programs that could imitate it.
                if *usb_driver.get_or_insert(msg.sender_pid) == msg.sender_pid {
                    if msg.tag == MSG_KBD_USB_POINTER {
                        unpack_msg(&msg).inspect(|event| pointer.add(*event));
                    } else if let [code, pressed, ..] = *msg.payload() {
                        keyboard.key(code & 0x7F, pressed != 0, code & 0x80 != 0);
                    }
                }
                IpcMessage::new(MSG_KBD_ACK)
            }
            MSG_KBD_POINTER => pack_msg(MSG_KBD_ACK, &pointer.next()),
            _ => IpcMessage::new(MSG_KBD_ACK),
        };
        let _ = port_reply(&msg, &reply);
    }
}
