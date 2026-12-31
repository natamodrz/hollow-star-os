//! USB networking & smartphone tethering driver for `drv-usb`.
//!
//! Supports Android RNDIS, Android/generic CDC-NCM, standard CDC-ECM (including USB-Ethernet
//! adapters and QEMU `usb-net`), and Apple iOS `ipheth` (iPhone/iPad Personal Hotspot).

use libdelta::delta_abi::{IpcMessage, MSG_USB_WAKE, SVC_NET, errno};
use libdelta::{Result, port_try_send, println, service_lookup, sleep, uptime_ms};
use netstack::usb::{
    self, Descriptor, IPHETH_CARRIER_ON, IPHETH_CMD_CARRIER_CHECK, IPHETH_CMD_GET_MACADDR,
    MIN_ETHERNET, NCM_TX_HEADER, OID_802_3_CURRENT_ADDRESS, OID_802_3_PERMANENT_ADDRESS,
    OID_GEN_CURRENT_PACKET_FILTER, Protocol, RNDIS_HEADER, RNDIS_MSG_INIT_C, RNDIS_PACKET_FILTER,
};

use crate::frames::{FRAME, Shared};
use crate::host::{Endpoint, FRAME_ROOM, Host, Token};

const TO_ENDPOINT: u8 = 2;
const CLASS_TO_INTERFACE: u8 = 0x21;
const CLASS_FROM_INTERFACE: u8 = 0xA1;
const VENDOR_FROM_DEVICE: u8 = 0xC0;
const CLEAR_FEATURE: u8 = 1;
const GET_DESCRIPTOR: u8 = 6;
const SET_INTERFACE: u8 = 11;
const STRING: u8 = 3;

const SEND_ENCAPSULATED: u8 = 0x00;
const GET_ENCAPSULATED: u8 = 0x01;
const SET_PACKET_FILTER: u8 = 0x43;

const CARRIER_POLL_MS: u64 = 2000;
const CARRIER_MAX_BACKOFF_MS: u64 = 15_000;
const IPHETH_CTRL_INDEX: u8 = 0x02;
const AT_ONCE: usize = 24;
const MAX_ERRORS: u8 = 10;
const TX_BUF: usize = FRAME + RNDIS_HEADER + NCM_TX_HEADER;

/// Shared link to `svc.net` (`drv-net`).
pub struct Link {
    pub frames: Shared,
    fallback_mac: [u8; 6],
    server: Option<usize>,
}

impl Link {
    pub fn new(frames: Shared, fallback_mac: [u8; 6]) -> Self {
        Self {
            frames,
            fallback_mac,
            server: None,
        }
    }

    fn wake(&mut self) {
        if self.server.is_none() {
            self.server = service_lookup(SVC_NET).ok();
        }
        if let Some(server) = self.server {
            let _ = port_try_send(server, &IpcMessage::new(MSG_USB_WAKE));
        }
    }

    pub fn set_adapter(&mut self, adapter: Option<([u8; 6], bool)>) {
        if self.frames.adapter() != adapter {
            self.frames.set_adapter(adapter);
            self.wake();
        }
    }
}

pub struct Adapter {
    desc: Descriptor,
    commands: Endpoint,
    from: Endpoint,
    to: Endpoint,
    from_toggle: bool,
    to_toggle: bool,
    listening: bool,
    errors: u8,
    mac: Option<[u8; 6]>,
    ncm_seq: u16,
    rndis_req: u32,
    carrier: bool,
    carrier_backoff_ms: u64,
    next_carrier_ms: u64,
}

impl Adapter {
    pub fn new(desc: Descriptor, commands: Endpoint, from: Endpoint, to: Endpoint) -> Self {
        Self {
            desc,
            commands,
            from,
            to,
            from_toggle: false,
            to_toggle: false,
            listening: false,
            errors: 0,
            mac: None,
            ncm_seq: 0,
            rndis_req: 1,
            carrier: desc.protocol != Protocol::AppleIpheth,
            carrier_backoff_ms: CARRIER_POLL_MS,
            next_carrier_ms: 0,
        }
    }

    pub fn device(&self) -> u8 {
        self.commands.address
    }

    pub fn exchange(&mut self, host: &mut impl Host, link: &mut Link) {
        if self.errors > MAX_ERRORS {
            return;
        }
        let mac = match self.mac {
            Some(mac) => mac,
            None => match self.start(host, link.fallback_mac) {
                Ok(mac) => {
                    self.mac = Some(mac);
                    let [a, b, c, d, e, f] = mac;
                    println!(
                        "[usb]    {} ({a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x})",
                        self.desc.protocol.name()
                    );
                    mac
                }
                Err(_) => {
                    self.errors += MAX_ERRORS / 3;
                    return;
                }
            },
        };
        let connected = self.check_carrier(host);
        link.set_adapter(Some((mac, connected)));
        if connected {
            self.send(host, link);
            self.receive(host, link);
        }
    }

    fn start(&mut self, host: &mut impl Host, fallback: [u8; 6]) -> Result<[u8; 6]> {
        if self.desc.alt != 0 {
            let req = [1, SET_INTERFACE, self.desc.alt, 0, self.desc.data, 0, 0, 0];
            host.request(&self.commands, req, &mut [])?;
        }
        match self.desc.protocol {
            Protocol::CdcEcm | Protocol::CdcNcm => {
                // Packet filter: directed + multicast + broadcast.
                const FILTER: u8 = (1 << 1) | (1 << 2) | (1 << 3);
                let req = [
                    CLASS_TO_INTERFACE,
                    SET_PACKET_FILTER,
                    FILTER,
                    0,
                    self.desc.control,
                    0,
                    0,
                    0,
                ];
                let _ = host.request(&self.commands, req, &mut []);
                Ok(self
                    .read_mac_string(host, self.desc.mac_string)
                    .unwrap_or(fallback))
            }
            Protocol::Rndis => self.start_rndis(host, fallback),
            Protocol::AppleIpheth => {
                let mut mac = [0u8; 6];
                let req = [
                    VENDOR_FROM_DEVICE,
                    IPHETH_CMD_GET_MACADDR,
                    IPHETH_CTRL_INDEX,
                    0,
                    IPHETH_CTRL_INDEX,
                    0,
                    6,
                    0,
                ];
                if host.request(&self.commands, req, &mut mac).is_ok() && usb::valid_mac(mac) {
                    Ok(mac)
                } else {
                    Ok(fallback)
                }
            }
        }
    }

    fn next_rndis_id(&mut self) -> u32 {
        let id = self.rndis_req;
        self.rndis_req = self.rndis_req.wrapping_add(1).max(1);
        id
    }

    fn rndis_command(
        &mut self,
        host: &mut impl Host,
        cmd: &mut [u8],
        resp: &mut [u8],
    ) -> Result<()> {
        let [lo, hi] = (cmd.len() as u16).to_le_bytes();
        let send_req = [
            CLASS_TO_INTERFACE,
            SEND_ENCAPSULATED,
            0,
            0,
            self.desc.control,
            0,
            lo,
            hi,
        ];
        host.request(&self.commands, send_req, cmd)?;

        let [rlo, rhi] = (resp.len() as u16).to_le_bytes();
        let recv_req = [
            CLASS_FROM_INTERFACE,
            GET_ENCAPSULATED,
            0,
            0,
            self.desc.control,
            0,
            rlo,
            rhi,
        ];
        for _ in 0..20 {
            sleep(5);
            resp.fill(0);
            if host.request(&self.commands, recv_req, resp).is_ok()
                && u32::from_le_bytes([resp[0], resp[1], resp[2], resp[3]]) != 0
            {
                return Ok(());
            }
        }
        Err(errno::EIO)
    }

    fn start_rndis(&mut self, host: &mut impl Host, fallback: [u8; 6]) -> Result<[u8; 6]> {
        let mut resp = [0u8; 64];
        let mut init = usb::rndis_init_msg(self.next_rndis_id(), FRAME_ROOM as u32);
        self.rndis_command(host, &mut init, &mut resp[..52])?;
        if u32::from_le_bytes([resp[0], resp[1], resp[2], resp[3]]) != RNDIS_MSG_INIT_C {
            return Err(errno::EIO);
        }

        let mut mac = fallback;
        for oid in [OID_802_3_CURRENT_ADDRESS, OID_802_3_PERMANENT_ADDRESS] {
            let mut q = usb::rndis_query_msg(self.next_rndis_id(), oid);
            if self.rndis_command(host, &mut q, &mut resp[..48]).is_ok()
                && let Some(parsed) = usb::rndis_parse_mac(&resp[..48])
            {
                mac = parsed;
                break;
            }
        }

        let mut set = usb::rndis_set_u32_msg(
            self.next_rndis_id(),
            OID_GEN_CURRENT_PACKET_FILTER,
            RNDIS_PACKET_FILTER,
        );
        let _ = self.rndis_command(host, &mut set, &mut resp[..24]);
        Ok(mac)
    }

    fn check_carrier(&mut self, host: &mut impl Host) -> bool {
        if self.desc.protocol != Protocol::AppleIpheth {
            return true;
        }
        let now = uptime_ms();
        if now < self.next_carrier_ms {
            return self.carrier;
        }
        let mut state = [0u8; 1];
        let req = [
            VENDOR_FROM_DEVICE,
            IPHETH_CMD_CARRIER_CHECK,
            IPHETH_CTRL_INDEX,
            0,
            IPHETH_CTRL_INDEX,
            0,
            1,
            0,
        ];
        if host.request(&self.commands, req, &mut state).is_ok() {
            self.carrier = state[0] == IPHETH_CARRIER_ON;
            self.carrier_backoff_ms = CARRIER_POLL_MS;
        } else {
            self.carrier = false;
            self.carrier_backoff_ms = (self.carrier_backoff_ms * 2).min(CARRIER_MAX_BACKOFF_MS);
        }
        self.next_carrier_ms = uptime_ms() + self.carrier_backoff_ms;
        self.carrier
    }

    fn receive(&mut self, host: &mut impl Host, link: &mut Link) {
        let mut data = [0u8; FRAME_ROOM];
        let mut wake = false;
        for _ in 0..AT_ONCE {
            if !self.listening {
                if link.frames.received.is_full() {
                    break;
                }
                if host.listen(&self.from, self.from_toggle).is_err() {
                    self.errors = MAX_ERRORS + 1;
                    link.set_adapter(None);
                    break;
                }
                self.listening = true;
            }
            let Some(result) = host.heard(&mut data) else {
                break;
            };
            self.listening = false;
            let Ok(bytes) = result else {
                self.errors += 1;
                self.from_toggle = false;
                self.clear_halt(host, self.from.number | 0x80);
                break;
            };
            self.errors = 0;
            let packets = bytes / usize::from(self.from.packet) + usize::from(bytes < FRAME_ROOM);
            self.from_toggle ^= packets % 2 == 1;
            let payload = &data[..bytes];
            match self.desc.protocol {
                Protocol::CdcEcm => {
                    if payload.len() >= MIN_ETHERNET {
                        wake |= link.frames.received.put(payload);
                    }
                }
                Protocol::Rndis => {
                    usb::rndis_unwrap_rx(payload, |frame| {
                        wake |= link.frames.received.put(frame);
                    });
                }
                Protocol::CdcNcm => {
                    usb::ncm_unwrap_rx(payload, |frame| {
                        wake |= link.frames.received.put(frame);
                    });
                }
                Protocol::AppleIpheth => {
                    if let Some(frame) = usb::ipheth_unwrap_rx(payload) {
                        wake |= link.frames.received.put(frame);
                    }
                }
            }
        }
        if wake {
            link.wake();
        }
    }

    fn send(&mut self, host: &mut impl Host, link: &Link) {
        let mut raw = [0u8; FRAME];
        let mut wire = [0u8; TX_BUF];
        for _ in 0..AT_ONCE {
            let Some(length) = link.frames.to_send.take(&mut raw) else {
                break;
            };
            let frame = &raw[..length];
            let tx_len = match self.desc.protocol {
                Protocol::CdcEcm => {
                    wire[..length].copy_from_slice(frame);
                    Some(length)
                }
                Protocol::Rndis => usb::rndis_wrap_tx(frame, &mut wire),
                Protocol::CdcNcm => {
                    let seq = self.ncm_seq;
                    self.ncm_seq = self.ncm_seq.wrapping_add(1);
                    usb::ncm_wrap_tx(seq, frame, &mut wire)
                }
                Protocol::AppleIpheth => usb::ipheth_wrap_tx(frame, &mut wire),
            };
            let Some(tx_len) = tx_len else {
                continue;
            };
            if self.send_one(host, &mut wire[..tx_len]).is_err() {
                self.errors += 1;
                self.to_toggle = false;
                self.clear_halt(host, self.to.number);
                break;
            }
        }
    }

    fn send_one(&mut self, host: &mut impl Host, data: &mut [u8]) -> Result<()> {
        host.transfer(&self.to, Token::Out, &mut self.to_toggle, data)?;
        if data.len().is_multiple_of(self.to.packet.into()) {
            host.transfer(&self.to, Token::Out, &mut self.to_toggle, &mut [])?;
        }
        Ok(())
    }

    fn clear_halt(&self, host: &mut impl Host, endpoint: u8) {
        let req = [TO_ENDPOINT, CLEAR_FEATURE, 0, 0, endpoint, 0, 0, 0];
        let _ = host.request(&self.commands, req, &mut []);
    }

    fn read_mac_string(&self, host: &mut impl Host, index: u8) -> Option<[u8; 6]> {
        const ENGLISH: [u8; 2] = 0x0409u16.to_le_bytes();
        const BYTES: usize = 2 + 12 * 2;
        if index == 0 {
            return None;
        }
        let mut data = [0u8; BYTES];
        let [lo, hi] = ENGLISH;
        let req = [0x80, GET_DESCRIPTOR, index, STRING, lo, hi, BYTES as u8, 0];
        host.request(&self.commands, req, &mut data).ok()?;
        let mut mac = [0u8; 6];
        for (byte, digits) in mac.iter_mut().zip(data[2..].as_chunks::<4>().0) {
            let digit = |letter: u8| char::from(letter).to_digit(16).map(|d| d as u8);
            *byte = digit(digits[0])? << 4 | digit(digits[2])?;
        }
        usb::valid_mac(mac).then_some(mac)
    }
}
