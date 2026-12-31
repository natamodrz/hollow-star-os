//! USB network & smartphone tethering card for `drv-net` (`NET_USB`).
//!
//! Shares lock-free Ethernet frame rings (`frames::Shared`) with `svc.usb` via `MSG_USB_FRAMES`
//! and wakes `svc.usb` on TX with `MSG_USB_WAKE`.

use libdelta::delta_abi::{IpcMessage, MSG_USB_FRAMES, MSG_USB_WAKE, NET_USB, SVC_USB};
use libdelta::{Result, Shm, port_call, port_try_send, service_lookup, uptime_ms};

use crate::card::{Card, FRAME};
use crate::frames::Shared;

/// Locally administered fallback MAC ("HS") for USB adapters that do not report one.
const FALLBACK_MAC: [u8; 6] = [0x02, 0x48, 0x53, 0x00, 0x00, 0x01];
const ATTACH_RETRY_MS: u64 = 500;

/// Hot-pluggable USB Ethernet / Android & iOS tethering adapter backed by `svc.usb`.
pub struct Usb {
    frames: Shared,
    shm_id: usize,
    driver: Option<usize>,
    next_try_ms: u64,
}

impl Usb {
    /// Allocates the shared ring upfront (before `init` records free memory) and attaches lazily
    /// to `svc.usb` as soon as it registers.
    pub fn open() -> Result<Self> {
        let memory = Shm::new(Shared::BYTES)?;
        let shm_id = memory.id();
        let frames = Shared::new(memory)?;
        let mut usb = Self {
            frames,
            shm_id,
            driver: None,
            next_try_ms: 0,
        };
        usb.try_attach();
        Ok(usb)
    }

    pub fn try_attach(&mut self) {
        if self.driver.is_some() {
            return;
        }
        let now = uptime_ms();
        if now < self.next_try_ms {
            return;
        }
        self.next_try_ms = now + ATTACH_RETRY_MS;
        let Ok(port) = service_lookup(SVC_USB) else {
            return;
        };
        if libdelta::shm_allow_port(self.shm_id, port).is_err() {
            return;
        }
        let mut data = [0u8; 14];
        data[..8].copy_from_slice(&(self.shm_id as u64).to_le_bytes());
        data[8..14].copy_from_slice(&FALLBACK_MAC);
        if let Ok(reply) = port_call(port, &IpcMessage::from_bytes(MSG_USB_FRAMES, &data))
            && reply.tag == MSG_USB_FRAMES
            && reply.flags == 0
        {
            self.driver = Some(port);
        }
    }

    fn wake(&self) {
        if let Some(driver) = self.driver {
            let _ = port_try_send(driver, &IpcMessage::new(MSG_USB_WAKE));
        }
    }
}

impl Card for Usb {
    fn mac(&self) -> [u8; 6] {
        self.frames.adapter().map_or([0; 6], |(mac, _)| mac)
    }

    fn link(&mut self) -> bool {
        self.try_attach();
        self.frames.adapter().is_some_and(|(_, linked)| linked)
    }

    fn send(&mut self, frame: &[u8]) {
        if self.link() && self.frames.to_send.put(frame) {
            self.wake();
        }
    }

    fn receive(&mut self, out: &mut [u8; FRAME]) -> Option<usize> {
        self.try_attach();
        let was_full = self.frames.received.is_full();
        let len = self.frames.received.take(out)?;
        if was_full {
            self.wake();
        }
        Some(len)
    }

    fn active_kind(&mut self, _default: u32) -> u32 {
        NET_USB
    }
}

/// Uses a PCI Ethernet card when its cable is connected, and seamlessly falls back to a hot-plugged
/// USB tethering / Ethernet adapter (`Usb`) whenever PCI has no link.
pub struct Combo<P: Card> {
    pci: P,
    usb: Option<Usb>,
    using_usb: bool,
}

impl<P: Card> Combo<P> {
    pub fn new(pci: P) -> Self {
        Self {
            pci,
            usb: Usb::open().ok(),
            using_usb: false,
        }
    }

    fn refresh(&mut self) -> bool {
        if self.pci.link() {
            self.using_usb = false;
            return false;
        }
        if let Some(usb) = &mut self.usb
            && usb.link()
        {
            self.using_usb = true;
            return true;
        }
        self.using_usb = false;
        false
    }
}

impl<P: Card> Card for Combo<P> {
    fn mac(&self) -> [u8; 6] {
        if self.using_usb
            && let Some(usb) = &self.usb
        {
            return usb.mac();
        }
        self.pci.mac()
    }

    fn link(&mut self) -> bool {
        if self.refresh() {
            true
        } else {
            self.pci.link()
        }
    }

    fn send(&mut self, frame: &[u8]) {
        if self.refresh() {
            if let Some(usb) = &mut self.usb {
                usb.send(frame);
            }
        } else {
            self.pci.send(frame);
        }
    }

    fn receive(&mut self, out: &mut [u8; FRAME]) -> Option<usize> {
        if self.refresh() {
            self.usb.as_mut()?.receive(out)
        } else {
            self.pci.receive(out)
        }
    }

    fn active_kind(&mut self, default: u32) -> u32 {
        if self.using_usb { NET_USB } else { default }
    }
}
