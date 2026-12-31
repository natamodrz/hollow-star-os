//! USB networking & smartphone tethering driver for `drv-usb`.
//!
//! Supports Android RNDIS, Android/generic CDC-NCM, standard CDC-ECM (including USB-Ethernet
//! adapters and QEMU `usb-net`), and Apple iOS `ipheth` (iPhone/iPad Personal Hotspot).

use libdelta::delta_abi::{IpcMessage, MSG_USB_WAKE, SVC_NET, errno};
use libdelta::{Result, port_try_send, println, service_lookup, sleep, uptime_ms};
use netstack::usb::{
    self, CDC_GET_NTB_PARAMETERS, CDC_SET_NTB_FORMAT, CDC_SET_NTB_INPUT_SIZE, Descriptor,
    IPHETH_CARRIER_ON, IPHETH_CMD_CARRIER_CHECK, IPHETH_CMD_GET_MACADDR, IPHETH_CTRL_BUF_SIZE,
    MIN_ETHERNET, NcmParams, OID_802_3_CURRENT_ADDRESS, OID_802_3_PERMANENT_ADDRESS,
    OID_GEN_CURRENT_PACKET_FILTER, Protocol, RNDIS_MSG_INIT_C, RNDIS_PACKET_FILTER,
};

use crate::frames::{FRAME, Shared};
use crate::host::{Endpoint, FRAME_ROOM, Host};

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
const START_RETRY_MS: u64 = 2000;
const TX_TIMEOUT_MS: u64 = 250;
/// Short control-request timeout for periodic/recovery queries so HID mouse/touchpad input
/// on the same USB controller never stutters.
const CTRL_TIMEOUT_MS: u64 = 50;
const IPHETH_CTRL_INDEX: u8 = 0x02;
const AT_ONCE: usize = 24;
const MAX_ERRORS: u8 = 10;
const TX_BUF: usize = FRAME + 256;

/// Negotiates CDC-NCM parameters and selects the active data alternate setting *before* xHCI
/// `CONFIGURE_ENDPOINT` (`open_disk`), as required by xHCI 4.6.6 and Android `f_ncm`.
pub fn prepare_interface(
    host: &mut impl Host,
    commands: &Endpoint,
    desc: Descriptor,
) -> Result<NcmParams> {
    let mut ncm_params = NcmParams::DEFAULT;
    if desc.protocol == Protocol::CdcNcm {
        // Place data interface in alt 0 (idle) so Android `f_ncm` accepts NTB parameters.
        let idle = [1, SET_INTERFACE, 0, 0, desc.data, 0, 0, 0];
        let _ = host.request_timeout(commands, idle, &mut [], CTRL_TIMEOUT_MS);

        let mut raw = [0u8; 28];
        let get_params = [
            CLASS_FROM_INTERFACE,
            CDC_GET_NTB_PARAMETERS,
            0,
            0,
            desc.control,
            0,
            28,
            0,
        ];
        if host
            .request_timeout(commands, get_params, &mut raw, CTRL_TIMEOUT_MS)
            .is_ok()
            && let Some(parsed) = NcmParams::from_ntb_params(&raw)
        {
            ncm_params = parsed;
        }

        // Select 16-bit NTB format (NCMH/NCM0) and cap device->host NTB size to our 4 KiB page.
        let set_fmt = [
            CLASS_TO_INTERFACE,
            CDC_SET_NTB_FORMAT,
            0,
            0,
            desc.control,
            0,
            0,
            0,
        ];
        let _ = host.request_timeout(commands, set_fmt, &mut [], CTRL_TIMEOUT_MS);

        let mut size_le = (FRAME_ROOM as u32).to_le_bytes();
        let set_size = [
            CLASS_TO_INTERFACE,
            CDC_SET_NTB_INPUT_SIZE,
            0,
            0,
            desc.control,
            0,
            4,
            0,
        ];
        let _ = host.request_timeout(commands, set_size, &mut size_le, CTRL_TIMEOUT_MS);
    }
    if desc.alt != 0 {
        let req = [1, SET_INTERFACE, desc.alt, 0, desc.data, 0, 0, 0];
        host.request_timeout(commands, req, &mut [], 150)?;
    }
    Ok(ncm_params)
}

#[derive(Clone, Copy)]
struct TxPending {
    bytes: usize,
    need_zlp: bool,
    deadline_ms: u64,
}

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
    ncm_params: NcmParams,
    commands: Endpoint,
    from: Endpoint,
    to: Endpoint,
    from_toggle: bool,
    to_toggle: bool,
    listening: bool,
    tx_pending: Option<TxPending>,
    errors: u8,
    mac: Option<[u8; 6]>,
    next_start_ms: u64,
    ncm_seq: u16,
    rndis_req: u32,
    carrier: bool,
    carrier_known: bool,
    carrier_backoff_ms: u64,
    next_carrier_ms: u64,
}

impl Adapter {
    pub fn new(
        desc: Descriptor,
        ncm_params: NcmParams,
        commands: Endpoint,
        from: Endpoint,
        to: Endpoint,
    ) -> Self {
        Self {
            desc,
            ncm_params,
            commands,
            from,
            to,
            from_toggle: false,
            to_toggle: false,
            listening: false,
            tx_pending: None,
            errors: 0,
            mac: None,
            next_start_ms: 0,
            ncm_seq: 0,
            rndis_req: 1,
            carrier: desc.protocol != Protocol::AppleIpheth,
            carrier_known: false,
            carrier_backoff_ms: CARRIER_POLL_MS,
            next_carrier_ms: 0,
        }
    }

    pub fn device(&self) -> u8 {
        self.commands.address
    }

    pub fn is_active(&self) -> bool {
        self.mac.is_some() && self.carrier && self.errors <= MAX_ERRORS
    }

    pub fn exchange(&mut self, host: &mut impl Host, link: &mut Link) {
        if self.errors > MAX_ERRORS {
            return;
        }
        let mac = match self.mac {
            Some(mac) => mac,
            None => {
                let now = uptime_ms();
                if now < self.next_start_ms {
                    return;
                }
                match self.start(host, link.fallback_mac) {
                    Ok(mac) => {
                        self.mac = Some(mac);
                        let [a, b, c, d, e, f] = mac;
                        println!(
                            "[usb]    {} ({a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x})",
                            self.desc.protocol.name()
                        );
                        mac
                    }
                    Err(code) => {
                        println!(
                            "[usb]    {} init failed: error {code}",
                            self.desc.protocol.name()
                        );
                        self.errors += 3;
                        self.next_start_ms = uptime_ms() + START_RETRY_MS;
                        return;
                    }
                }
            }
        };
        let connected = self.check_carrier(host);
        link.set_adapter(Some((mac, connected)));
        if connected {
            self.send(host, link);
            self.receive(host, link);
        }
    }

    fn start(&mut self, host: &mut impl Host, fallback: [u8; 6]) -> Result<[u8; 6]> {
        match self.desc.protocol {
            Protocol::CdcEcm | Protocol::CdcNcm => {
                // Packet filter: directed + multicast + broadcast (optional on NCM).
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
                let _ = host.request_timeout(&self.commands, req, &mut [], CTRL_TIMEOUT_MS);
                Ok(self
                    .read_mac_string(host, self.desc.mac_string)
                    .unwrap_or(fallback))
            }
            Protocol::Rndis => self.start_rndis(host, fallback),
            Protocol::AppleIpheth => {
                let mut buf = [0u8; IPHETH_CTRL_BUF_SIZE];
                let req = [
                    VENDOR_FROM_DEVICE,
                    IPHETH_CMD_GET_MACADDR,
                    0,
                    0,
                    IPHETH_CTRL_INDEX,
                    0,
                    IPHETH_CTRL_BUF_SIZE as u8,
                    0,
                ];
                if host
                    .request_timeout(&self.commands, req, &mut buf, CTRL_TIMEOUT_MS)
                    .is_ok()
                {
                    let mac: [u8; 6] = [buf[0], buf[1], buf[2], buf[3], buf[4], buf[5]];
                    if usb::valid_mac(mac) {
                        return Ok(mac);
                    }
                }
                Ok(fallback)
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
        host.request_timeout(&self.commands, send_req, cmd, 80)?;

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
        for _ in 0..8 {
            sleep(5);
            resp.fill(0);
            if host
                .request_timeout(&self.commands, recv_req, resp, 60)
                .is_ok()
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
        self.rndis_command(host, &mut init, &mut resp)?;
        if u32::from_le_bytes([resp[0], resp[1], resp[2], resp[3]]) != RNDIS_MSG_INIT_C {
            return Err(errno::EIO);
        }

        let mut mac = fallback;
        for oid in [OID_802_3_CURRENT_ADDRESS, OID_802_3_PERMANENT_ADDRESS] {
            let mut q = usb::rndis_query_msg(self.next_rndis_id(), oid);
            if self.rndis_command(host, &mut q, &mut resp).is_ok()
                && let Some(parsed) = usb::rndis_parse_mac(&resp)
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
        let _ = self.rndis_command(host, &mut set, &mut resp);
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
        let mut buf = [0u8; IPHETH_CTRL_BUF_SIZE];
        let req = [
            VENDOR_FROM_DEVICE,
            IPHETH_CMD_CARRIER_CHECK,
            0,
            0,
            IPHETH_CTRL_INDEX,
            0,
            IPHETH_CTRL_BUF_SIZE as u8,
            0,
        ];
        let prev = self.carrier;
        if host
            .request_timeout(&self.commands, req, &mut buf, CTRL_TIMEOUT_MS)
            .is_ok()
        {
            self.carrier = buf[0] == IPHETH_CARRIER_ON;
            self.carrier_backoff_ms = CARRIER_POLL_MS;
            if !self.carrier_known || self.carrier != prev {
                self.carrier_known = true;
                println!(
                    "[usb]    ipheth carrier {} (0x{:02x})",
                    if self.carrier { "on" } else { "off" },
                    buf[0]
                );
            }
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
            if let Some(pending) = self.tx_pending {
                match host.sent() {
                    Some(Ok(_)) => {
                        self.tx_pending = None;
                        self.errors = 0;
                        let packets = if pending.bytes == 0 {
                            1
                        } else {
                            pending.bytes.div_ceil(usize::from(self.to.packet)).max(1)
                        };
                        self.to_toggle ^= packets % 2 == 1;
                        if pending.need_zlp {
                            if host.start_send(&self.to, self.to_toggle, &[]).is_ok() {
                                self.tx_pending = Some(TxPending {
                                    bytes: 0,
                                    need_zlp: false,
                                    deadline_ms: uptime_ms() + TX_TIMEOUT_MS,
                                });
                            } else {
                                self.errors += 1;
                                break;
                            }
                            continue;
                        }
                    }
                    Some(Err(_)) => {
                        self.tx_pending = None;
                        self.errors += 1;
                        self.to_toggle = false;
                        self.clear_halt(host, self.to.number);
                        break;
                    }
                    None => {
                        if uptime_ms() >= pending.deadline_ms {
                            host.stop_sending();
                            self.tx_pending = None;
                            self.errors += 1;
                            self.to_toggle = false;
                            self.clear_halt(host, self.to.number);
                        }
                        break;
                    }
                }
            }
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
                    usb::ncm_wrap_tx_aligned(seq, frame, self.ncm_params, &mut wire)
                }
                Protocol::AppleIpheth => usb::ipheth_wrap_tx(frame, &mut wire),
            };
            let Some(tx_len) = tx_len else {
                continue;
            };
            let need_zlp = tx_len.is_multiple_of(self.to.packet.into());
            if host
                .start_send(&self.to, self.to_toggle, &wire[..tx_len])
                .is_err()
            {
                self.errors += 1;
                break;
            }
            self.tx_pending = Some(TxPending {
                bytes: tx_len,
                need_zlp,
                deadline_ms: uptime_ms() + TX_TIMEOUT_MS,
            });
        }
    }

    fn clear_halt(&self, host: &mut impl Host, endpoint: u8) {
        let req = [TO_ENDPOINT, CLEAR_FEATURE, 0, 0, endpoint, 0, 0, 0];
        let _ = host.request_timeout(&self.commands, req, &mut [], CTRL_TIMEOUT_MS);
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
        host.request_timeout(&self.commands, req, &mut data, CTRL_TIMEOUT_MS)
            .ok()?;
        let mut mac = [0u8; 6];
        for (byte, digits) in mac.iter_mut().zip(data[2..].as_chunks::<4>().0) {
            let digit = |letter: u8| char::from(letter).to_digit(16).map(|d| d as u8);
            *byte = digit(digits[0])? << 4 | digit(digits[2])?;
        }
        usb::valid_mac(mac).then_some(mac)
    }
}
