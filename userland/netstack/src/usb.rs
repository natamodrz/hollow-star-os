//! Pure `#![no_std]` USB networking & smartphone tethering protocol helpers.
//!
//! Supports:
//! - **Android RNDIS** (`02/02/FF`, `E0/01/03`, `EF/04/01` + CDC Data `0A`)
//! - **Android 11+ / Samsung / Pixel CDC-NCM** (`02/0D/00` + CDC Data `0A/00/01`)
//! - **Standard CDC-ECM** (`02/06/00` + CDC Data `0A/00/00`, including QEMU `usb-net` and dongles)
//! - **Apple iOS / iPhone / iPad `ipheth`** (Vendor `0x05AC`, interface `FF/FD/01`)

/// Apple Inc. USB Vendor ID.
pub const APPLE_VENDOR: u16 = 0x05AC;
/// Minimum valid Ethernet frame length (6 dst + 6 src + 2 ethertype).
pub const MIN_ETHERNET: usize = 14;
/// Maximum Ethernet frame without FCS.
pub const MAX_ETHERNET: usize = 1514;

/// RNDIS packet message header size (`RNDIS_MSG_PACKET`).
pub const RNDIS_HEADER: usize = 44;
/// CDC-NCM16 transmit wrapper size (12-byte NTH16 + 16-byte NDP16).
pub const NCM_TX_HEADER: usize = 28;
/// Apple `ipheth` RX alignment header size.
pub const IPHETH_RX_HEADER: usize = 2;
/// Apple `ipheth` fixed TX buffer size (Ethernet frame zero-padded to 1514 B).
pub const IPHETH_TX_BUF: usize = 1514;

// RNDIS message types.
pub const RNDIS_MSG_PACKET: u32 = 0x0000_0001;
pub const RNDIS_MSG_INIT: u32 = 0x0000_0002;
pub const RNDIS_MSG_INIT_C: u32 = 0x8000_0002;
pub const RNDIS_MSG_QUERY: u32 = 0x0000_0004;
pub const RNDIS_MSG_QUERY_C: u32 = 0x8000_0004;
pub const RNDIS_MSG_SET: u32 = 0x0000_0005;
pub const RNDIS_MSG_SET_C: u32 = 0x8000_0005;

// RNDIS OIDs and packet filter flags.
pub const OID_GEN_CURRENT_PACKET_FILTER: u32 = 0x0001_010E;
pub const OID_802_3_PERMANENT_ADDRESS: u32 = 0x0101_0101;
pub const OID_802_3_CURRENT_ADDRESS: u32 = 0x0101_0102;
/// DIRECTED (0x01) | MULTICAST (0x02) | ALL_MULTICAST (0x04) | BROADCAST (0x08).
pub const RNDIS_PACKET_FILTER: u32 = 0x0000_000F;

/// Apple `ipheth` vendor control requests (`bmRequestType = 0xC0`, `wValue = 0`, `wIndex = 2`).
pub const IPHETH_CMD_GET_MACADDR: u8 = 0x00;
pub const IPHETH_CMD_CARRIER_CHECK: u8 = 0x45;
pub const IPHETH_CARRIER_ON: u8 = 0x04;
pub const IPHETH_CTRL_BUF_SIZE: usize = 64;

/// USB CDC-NCM 1.0 class control requests.
pub const CDC_GET_NTB_PARAMETERS: u8 = 0x80;
pub const CDC_SET_NTB_FORMAT: u8 = 0x84;
pub const CDC_SET_NTB_INPUT_SIZE: u8 = 0x86;

/// Negotiated CDC-NCM16 transmit framing alignment from `GET_NTB_PARAMETERS`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NcmParams {
    pub tx_divisor: u16,
    pub tx_remainder: u16,
    pub tx_ndp_align: u16,
    pub max_tx: u32,
}

impl NcmParams {
    pub const DEFAULT: Self = Self {
        tx_divisor: 4,
        tx_remainder: 0,
        tx_ndp_align: 4,
        max_tx: 4096,
    };

    /// Parses the 28-byte USB CDC-NCM `NTB Parameters` structure returned by `GET_NTB_PARAMETERS`.
    pub fn from_ntb_params(buf: &[u8]) -> Option<Self> {
        if buf.len() < 28 {
            return None;
        }
        let max_tx = u32::from_le_bytes([buf[16], buf[17], buf[18], buf[19]]).max(2048);
        let raw_div = u16::from_le_bytes([buf[20], buf[21]]);
        let tx_divisor = if raw_div.is_power_of_two() && (1..=64).contains(&raw_div) {
            raw_div
        } else {
            4
        };
        let tx_remainder = u16::from_le_bytes([buf[22], buf[23]]) % tx_divisor;
        let raw_align = u16::from_le_bytes([buf[24], buf[25]]);
        let tx_ndp_align = if raw_align.is_power_of_two() && (4..=64).contains(&raw_align) {
            raw_align
        } else {
            4
        };
        Some(Self {
            tx_divisor,
            tx_remainder,
            tx_ndp_align,
            max_tx,
        })
    }
}

impl Default for NcmParams {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Supported USB networking protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    CdcEcm,
    CdcNcm,
    Rndis,
    AppleIpheth,
}

impl Protocol {
    pub const fn name(self) -> &'static str {
        match self {
            Self::CdcEcm => "USB Ethernet (CDC-ECM)",
            Self::CdcNcm => "USB Tethering (CDC-NCM)",
            Self::Rndis => "Android USB Tethering (RNDIS)",
            Self::AppleIpheth => "iOS USB Tethering (ipheth)",
        }
    }
}

/// Decoded USB network interface tuple from a Configuration Descriptor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub protocol: Protocol,
    /// Control interface number (or same as `data` for `AppleIpheth`).
    pub control: u8,
    /// Data interface number holding the Bulk IN and Bulk OUT endpoints.
    pub data: u8,
    /// Alternate setting of `data` that exposes the Bulk endpoints.
    pub alt: u8,
    /// Optional USB string descriptor index for MAC address (CDC Ethernet functional descriptor).
    pub mac_string: u8,
    /// Bulk IN endpoint number (1..=15) and max packet size.
    pub bulk_in: (u8, u16),
    /// Bulk OUT endpoint number (1..=15) and max packet size.
    pub bulk_out: (u8, u16),
}

/// Iterates over raw USB descriptor chunks inside a configuration descriptor.
fn descriptors(mut rest: &[u8]) -> impl Iterator<Item = &[u8]> {
    core::iter::from_fn(move || {
        let len = usize::from(*rest.first()?);
        let (part, next) = rest.split_at_checked(len).filter(|_| len >= 2)?;
        rest = next;
        Some(part)
    })
}

/// Inspects a USB Configuration Descriptor for any supported USB tethering / Ethernet interface.
///
/// Priority when multiple exist in the same configuration (e.g. composite smartphones):
/// CDC-ECM / CDC-NCM / RNDIS / Apple `ipheth`.
pub fn find_adapter(vendor: u16, configuration: &[u8]) -> Option<Descriptor> {
    let mut best: Option<Descriptor> = None;

    let mut pending_proto: Option<Protocol> = None;
    let mut pending_ctrl: u8 = 0;
    let mut pending_mac: u8 = 0;
    let mut in_data = false;
    let mut cur_iface: u8 = 0;
    let mut cur_alt: u8 = 0;
    let mut cur_in: Option<(u8, u16)> = None;
    let mut cur_out: Option<(u8, u16)> = None;

    let commit = |best: &mut Option<Descriptor>,
                  proto: Option<Protocol>,
                  control: u8,
                  data: u8,
                  alt: u8,
                  mac: u8,
                  bulk_in: Option<(u8, u16)>,
                  bulk_out: Option<(u8, u16)>| {
        if let (Some(protocol), Some(bulk_in), Some(bulk_out)) = (proto, bulk_in, bulk_out) {
            let cand = Descriptor {
                protocol,
                control,
                data,
                alt,
                mac_string: mac,
                bulk_in,
                bulk_out,
            };
            // Prefer CDC-ECM / NCM / RNDIS over earlier incomplete matches; first valid wins.
            if best.is_none() {
                *best = Some(cand);
            }
        }
    };

    for part in descriptors(configuration) {
        match *part {
            // Interface descriptor (bDescriptorType == 4, length >= 9).
            [_, 4, num, alt, _eps, class, subclass, protocol, ..] => {
                if in_data {
                    commit(
                        &mut best,
                        pending_proto,
                        pending_ctrl,
                        cur_iface,
                        cur_alt,
                        pending_mac,
                        cur_in,
                        cur_out,
                    );
                }
                cur_iface = num;
                cur_alt = alt;
                cur_in = None;
                cur_out = None;
                in_data = false;

                if vendor == APPLE_VENDOR && (class, subclass, protocol) == (0xFF, 0xFD, 0x01) {
                    pending_proto = Some(Protocol::AppleIpheth);
                    pending_ctrl = num;
                    pending_mac = 0;
                    in_data = true;
                } else if (class, subclass) == (0x02, 0x06) {
                    pending_proto = Some(Protocol::CdcEcm);
                    pending_ctrl = num;
                    pending_mac = 0;
                } else if (class, subclass) == (0x02, 0x0D) {
                    pending_proto = Some(Protocol::CdcNcm);
                    pending_ctrl = num;
                    pending_mac = 0;
                } else if matches!(
                    (class, subclass, protocol),
                    (0x02, 0x02, 0xFF) | (0xE0, 0x01, 0x03) | (0xEF, 0x04, 0x01)
                ) {
                    pending_proto = Some(Protocol::Rndis);
                    pending_ctrl = num;
                    pending_mac = 0;
                } else if class == 0x0A && pending_proto.is_some() {
                    in_data = true;
                } else {
                    pending_proto = None;
                }
            }
            // CDC Ethernet Networking Functional Descriptor (CS_INTERFACE = 0x24, subtype = 0x0F).
            [_, 0x24, 0x0F, mac_str, ..] if pending_proto.is_some() => {
                pending_mac = mac_str;
            }
            // Bulk Endpoint descriptor (bDescriptorType == 5, bmAttributes & 3 == 2).
            [_, 5, addr, attrs, low, high, ..] if in_data && (attrs & 3) == 2 => {
                let ep = addr & 0x0F;
                // Allow up to 1024 B for USB 3.0 SuperSpeed Bulk endpoints.
                let max_pkt = (u16::from_le_bytes([low, high]) & 0x7FF).clamp(8, 1024);
                if ep > 0 {
                    if addr & 0x80 != 0 {
                        cur_in.get_or_insert((ep, max_pkt));
                    } else {
                        cur_out.get_or_insert((ep, max_pkt));
                    }
                }
            }
            _ => {}
        }
    }
    if in_data {
        commit(
            &mut best,
            pending_proto,
            pending_ctrl,
            cur_iface,
            cur_alt,
            pending_mac,
            cur_in,
            cur_out,
        );
    }
    best
}

/// Returns `true` if `mac` is a usable non-zero unicast MAC address.
pub const fn valid_mac(mac: [u8; 6]) -> bool {
    (mac[0] | mac[1] | mac[2] | mac[3] | mac[4] | mac[5]) != 0 && (mac[0] & 1) == 0
}

/// Builds a 24-byte `RNDIS_MSG_INIT` request.
pub fn rndis_init_msg(req_id: u32, max_xfer: u32) -> [u8; 24] {
    let mut buf = [0u8; 24];
    buf[0..4].copy_from_slice(&RNDIS_MSG_INIT.to_le_bytes());
    buf[4..8].copy_from_slice(&24u32.to_le_bytes());
    buf[8..12].copy_from_slice(&req_id.to_le_bytes());
    buf[12..16].copy_from_slice(&1u32.to_le_bytes()); // MajorVersion = 1
    buf[16..20].copy_from_slice(&0u32.to_le_bytes()); // MinorVersion = 0
    buf[20..24].copy_from_slice(&max_xfer.to_le_bytes());
    buf
}

/// Builds a 28-byte `RNDIS_MSG_QUERY` request for `oid`.
pub fn rndis_query_msg(req_id: u32, oid: u32) -> [u8; 28] {
    let mut buf = [0u8; 28];
    buf[0..4].copy_from_slice(&RNDIS_MSG_QUERY.to_le_bytes());
    buf[4..8].copy_from_slice(&28u32.to_le_bytes());
    buf[8..12].copy_from_slice(&req_id.to_le_bytes());
    buf[12..16].copy_from_slice(&oid.to_le_bytes());
    buf
}

/// Builds a 32-byte `RNDIS_MSG_SET` request setting a 32-bit value for `oid`.
pub fn rndis_set_u32_msg(req_id: u32, oid: u32, value: u32) -> [u8; 32] {
    let mut buf = [0u8; 32];
    buf[0..4].copy_from_slice(&RNDIS_MSG_SET.to_le_bytes());
    buf[4..8].copy_from_slice(&32u32.to_le_bytes());
    buf[8..12].copy_from_slice(&req_id.to_le_bytes());
    buf[12..16].copy_from_slice(&oid.to_le_bytes());
    buf[16..20].copy_from_slice(&4u32.to_le_bytes()); // InformationBufferLength
    buf[20..24].copy_from_slice(&20u32.to_le_bytes()); // InformationBufferOffset (from byte 8 -> 28)
    buf[28..32].copy_from_slice(&value.to_le_bytes());
    buf
}

/// Extracts a 6-byte MAC address from an `RNDIS_MSG_QUERY_C` response.
pub fn rndis_parse_mac(resp: &[u8]) -> Option<[u8; 6]> {
    if resp.len() < 24 {
        return None;
    }
    let msg_type = u32::from_le_bytes(resp[0..4].try_into().ok()?);
    let status = u32::from_le_bytes(resp[12..16].try_into().ok()?);
    let info_len = u32::from_le_bytes(resp[16..20].try_into().ok()?) as usize;
    let info_off = u32::from_le_bytes(resp[20..24].try_into().ok()?) as usize;
    if msg_type != RNDIS_MSG_QUERY_C || status != 0 || info_len < 6 {
        return None;
    }
    let start = 8usize.checked_add(info_off)?;
    let slice = resp.get(start..start + 6)?;
    let mac: [u8; 6] = slice.try_into().ok()?;
    valid_mac(mac).then_some(mac)
}

/// Wraps an Ethernet `frame` into `out` as an `RNDIS_MSG_PACKET`. Returns total bytes written.
pub fn rndis_wrap_tx(frame: &[u8], out: &mut [u8]) -> Option<usize> {
    let total = RNDIS_HEADER.checked_add(frame.len())?;
    if frame.len() < MIN_ETHERNET || total > out.len() {
        return None;
    }
    out[..RNDIS_HEADER].fill(0);
    out[0..4].copy_from_slice(&RNDIS_MSG_PACKET.to_le_bytes());
    out[4..8].copy_from_slice(&(total as u32).to_le_bytes());
    out[8..12].copy_from_slice(&36u32.to_le_bytes()); // DataOffset from byte 8 -> 44
    out[12..16].copy_from_slice(&(frame.len() as u32).to_le_bytes());
    out[RNDIS_HEADER..total].copy_from_slice(frame);
    Some(total)
}

/// Unwraps one or more concatenated `RNDIS_MSG_PACKET`s from a Bulk IN transfer.
pub fn rndis_unwrap_rx<'a>(mut buf: &'a [u8], mut on_frame: impl FnMut(&'a [u8])) {
    while buf.len() >= RNDIS_HEADER {
        let msg_type = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
        let msg_len = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]) as usize;
        if msg_type != RNDIS_MSG_PACKET || msg_len < RNDIS_HEADER || msg_len > buf.len() {
            break;
        }
        let data_off = u32::from_le_bytes([buf[8], buf[9], buf[10], buf[11]]) as usize;
        let data_len = u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]) as usize;
        if let Some(start) = 8usize.checked_add(data_off)
            && let Some(end) = start.checked_add(data_len)
            && end <= msg_len
            && (MIN_ETHERNET..=MAX_ETHERNET).contains(&data_len)
        {
            on_frame(&buf[start..end]);
        }
        buf = &buf[msg_len..];
    }
}

/// Wraps a single Ethernet `frame` into `out` as a CDC-NCM16 NTB (`NCMH` + `NCM0`)
/// using the device's negotiated `GET_NTB_PARAMETERS` alignment.
pub fn ncm_wrap_tx_aligned(
    seq: u16,
    frame: &[u8],
    params: NcmParams,
    out: &mut [u8],
) -> Option<usize> {
    let ndp_align = usize::from(params.tx_ndp_align).max(4);
    let ndp_off = 12usize.next_multiple_of(ndp_align);
    let div = usize::from(params.tx_divisor).max(1);
    let rem = usize::from(params.tx_remainder) % div;
    let base = ndp_off + 16;
    let pad = (div + rem - (base % div)) % div;
    let data_off = base + pad;
    let total = data_off.checked_add(frame.len())?;
    if frame.len() < MIN_ETHERNET
        || total > out.len()
        || total > usize::from(u16::MAX)
        || total as u32 > params.max_tx
    {
        return None;
    }
    out[..data_off].fill(0);
    // NTH16 (12 bytes): signature, wHeaderLength=12, wSequence, wBlockLength, wNdpIndex.
    out[0..4].copy_from_slice(b"NCMH");
    out[4..6].copy_from_slice(&12u16.to_le_bytes());
    out[6..8].copy_from_slice(&seq.to_le_bytes());
    out[8..10].copy_from_slice(&(total as u16).to_le_bytes());
    out[10..12].copy_from_slice(&(ndp_off as u16).to_le_bytes());
    // NDP16 (16 bytes): signature, wLength=16, wNextNdpIndex=0, dgram0=(data_off, len), dgram1=(0, 0).
    out[ndp_off..ndp_off + 4].copy_from_slice(b"NCM0");
    out[ndp_off + 4..ndp_off + 6].copy_from_slice(&16u16.to_le_bytes());
    out[ndp_off + 6..ndp_off + 8].copy_from_slice(&0u16.to_le_bytes());
    out[ndp_off + 8..ndp_off + 10].copy_from_slice(&(data_off as u16).to_le_bytes());
    out[ndp_off + 10..ndp_off + 12].copy_from_slice(&(frame.len() as u16).to_le_bytes());
    out[data_off..total].copy_from_slice(frame);
    Some(total)
}

/// Wraps a single Ethernet `frame` into `out` as a CDC-NCM16 NTB (`NCMH` + `NCM0`) with default alignment.
pub fn ncm_wrap_tx(seq: u16, frame: &[u8], out: &mut [u8]) -> Option<usize> {
    ncm_wrap_tx_aligned(seq, frame, NcmParams::DEFAULT, out)
}

/// Unwraps Ethernet frames from a CDC-NCM16 NTB (`NCMH` + one or more `NCM0`/`NCM1` NDPs).
pub fn ncm_unwrap_rx<'a>(buf: &'a [u8], mut on_frame: impl FnMut(&'a [u8])) {
    if buf.len() < 12 || &buf[0..4] != b"NCMH" {
        return;
    }
    let block_len = usize::from(u16::from_le_bytes([buf[8], buf[9]])).min(buf.len());
    let mut ndp = usize::from(u16::from_le_bytes([buf[10], buf[11]]));
    for _ in 0..8 {
        if ndp == 0 || ndp + 12 > block_len {
            break;
        }
        let sig = &buf[ndp..ndp + 4];
        if sig != b"NCM0" && sig != b"NCM1" {
            break;
        }
        let ndp_len = usize::from(u16::from_le_bytes([buf[ndp + 4], buf[ndp + 5]]));
        let next_ndp = usize::from(u16::from_le_bytes([buf[ndp + 6], buf[ndp + 7]]));
        if ndp_len < 12 || ndp + ndp_len > block_len {
            break;
        }
        let mut at = ndp + 8;
        while at + 4 <= ndp + ndp_len {
            let idx = usize::from(u16::from_le_bytes([buf[at], buf[at + 1]]));
            let len = usize::from(u16::from_le_bytes([buf[at + 2], buf[at + 3]]));
            at += 4;
            if idx == 0 && len == 0 {
                break;
            }
            if let Some(end) = idx.checked_add(len)
                && end <= block_len
                && (MIN_ETHERNET..=MAX_ETHERNET).contains(&len)
            {
                on_frame(&buf[idx..end]);
            }
        }
        ndp = next_ndp;
    }
}

/// Wraps an Ethernet `frame` into `out` for Apple `ipheth` (zero-padded to `IPHETH_TX_BUF = 1514`).
pub fn ipheth_wrap_tx(frame: &[u8], out: &mut [u8]) -> Option<usize> {
    if !(MIN_ETHERNET..=MAX_ETHERNET).contains(&frame.len()) || out.len() < IPHETH_TX_BUF {
        return None;
    }
    out[..frame.len()].copy_from_slice(frame);
    out[frame.len()..IPHETH_TX_BUF].fill(0);
    Some(IPHETH_TX_BUF)
}

/// Strips the 2-byte Apple `ipheth` RX header and returns the inner Ethernet frame.
pub fn ipheth_unwrap_rx(buf: &[u8]) -> Option<&[u8]> {
    let inner = buf.get(IPHETH_RX_HEADER..)?;
    (MIN_ETHERNET..=MAX_ETHERNET)
        .contains(&inner.len())
        .then_some(inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    extern crate alloc;
    use alloc::vec::Vec;

    #[test]
    fn detects_android_rndis_config() {
        let cfg = [
            9, 2, 67, 0, 2, 1, 0, 0xC0, 50, // Config
            9, 4, 0, 0, 1, 0xE0, 0x01, 0x03, 0, // Wireless RNDIS Control
            7, 5, 0x81, 3, 8, 0, 9, // Interrupt IN
            9, 4, 1, 0, 2, 0x0A, 0x00, 0x00, 0, // CDC Data
            7, 5, 0x82, 2, 0x00, 0x02, 0, // Bulk IN (ep 2, 512)
            7, 5, 0x01, 2, 0x00, 0x02, 0, // Bulk OUT (ep 1, 512)
        ];
        let desc = find_adapter(0x18D1, &cfg).unwrap();
        assert_eq!(desc.protocol, Protocol::Rndis);
        assert_eq!((desc.control, desc.data, desc.alt), (0, 1, 0));
        assert_eq!(desc.bulk_in, (2, 512));
        assert_eq!(desc.bulk_out, (1, 512));
    }

    #[test]
    fn detects_android_cdc_ncm_config() {
        let cfg = [
            9, 2, 80, 0, 2, 1, 0, 0xC0, 50, // Config
            9, 4, 0, 0, 1, 0x02, 0x0D, 0x00, 0, // CDC NCM Control
            13, 0x24, 0x0F, 5, 0, 0, 0, 0, 0xEA, 0x05, 0, 0,
            0, // Ethernet functional (MAC str 5)
            9, 4, 1, 0, 0, 0x0A, 0x00, 0x01, 0, // CDC Data alt 0 (no endpoints)
            9, 4, 1, 1, 2, 0x0A, 0x00, 0x01, 0, // CDC Data alt 1 (with Bulk endpoints)
            7, 5, 0x83, 2, 0x00, 0x02, 0, // Bulk IN
            7, 5, 0x02, 2, 0x00, 0x02, 0, // Bulk OUT
        ];
        let desc = find_adapter(0x04E8, &cfg).unwrap();
        assert_eq!(desc.protocol, Protocol::CdcNcm);
        assert_eq!(
            (desc.control, desc.data, desc.alt, desc.mac_string),
            (0, 1, 1, 5)
        );
        assert_eq!(desc.bulk_in, (3, 512));
        assert_eq!(desc.bulk_out, (2, 512));
    }

    #[test]
    fn detects_apple_ipheth_config() {
        let cfg = [
            9, 2, 60, 0, 3, 4, 0, 0xC0, 250, // Config 4
            9, 4, 0, 0, 2, 0x06, 0x01, 0x01, 0, // PTP Photos (ignored)
            9, 4, 2, 0, 0, 0xFF, 0xFD, 0x01, 0, // ipheth alt 0 (no endpoints)
            9, 4, 2, 1, 2, 0xFF, 0xFD, 0x01, 0, // ipheth alt 1 (with Bulk endpoints)
            7, 5, 0x85, 2, 0x00, 0x02, 0, // Bulk IN
            7, 5, 0x04, 2, 0x00, 0x02, 0, // Bulk OUT
        ];
        let desc = find_adapter(APPLE_VENDOR, &cfg).unwrap();
        assert_eq!(desc.protocol, Protocol::AppleIpheth);
        assert_eq!((desc.control, desc.data, desc.alt), (2, 2, 1));
        assert_eq!(desc.bulk_in, (5, 512));
        assert_eq!(desc.bulk_out, (4, 512));
        // Non-Apple vendor with same class is not treated as ipheth.
        assert!(find_adapter(0x1234, &cfg).is_none());
    }

    #[test]
    fn rndis_round_trip_and_coalesced_rx() {
        let f1 = [0xAAu8; 60];
        let f2 = [0xBBu8; 42];
        let mut wire = [0u8; 512];
        let n1 = rndis_wrap_tx(&f1, &mut wire).unwrap();
        let n2 = rndis_wrap_tx(&f2, &mut wire[n1..]).unwrap();

        let mut got: Vec<Vec<u8>> = Vec::new();
        rndis_unwrap_rx(&wire[..n1 + n2], |frame| got.push(frame.to_vec()));
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], f1);
        assert_eq!(got[1], f2);

        // Parse MAC from RNDIS_MSG_QUERY_C.
        let mut resp = [0u8; 32];
        resp[0..4].copy_from_slice(&RNDIS_MSG_QUERY_C.to_le_bytes());
        resp[4..8].copy_from_slice(&30u32.to_le_bytes());
        resp[16..20].copy_from_slice(&6u32.to_le_bytes());
        resp[20..24].copy_from_slice(&16u32.to_le_bytes()); // offset 16 from byte 8 -> 24
        resp[24..30].copy_from_slice(&[0x02, 0x11, 0x22, 0x33, 0x44, 0x55]);
        assert_eq!(
            rndis_parse_mac(&resp),
            Some([0x02, 0x11, 0x22, 0x33, 0x44, 0x55])
        );
    }

    #[test]
    fn ncm_and_ipheth_round_trip() {
        let frame = [0x55u8; 64];
        let mut ncm_buf = [0u8; 256];
        let n = ncm_wrap_tx(7, &frame, &mut ncm_buf).unwrap();
        let mut got: Vec<Vec<u8>> = Vec::new();
        ncm_unwrap_rx(&ncm_buf[..n], |f| got.push(f.to_vec()));
        assert_eq!(got, alloc::vec![frame.to_vec()]);

        let mut iph_tx = [0xFFu8; 1600];
        let tn = ipheth_wrap_tx(&frame, &mut iph_tx).unwrap();
        assert_eq!(tn, IPHETH_TX_BUF);
        assert_eq!(&iph_tx[..64], &frame);
        assert!(iph_tx[64..IPHETH_TX_BUF].iter().all(|&b| b == 0));

        let mut iph_rx = [0u8; 66];
        iph_rx[2..66].copy_from_slice(&frame);
        assert_eq!(ipheth_unwrap_rx(&iph_rx), Some(&frame[..]));

        // Verify NCM alignment with remainder=2 (Samsung/Qualcomm Android gadgets) & SuperSpeed 1024 B.
        let mut raw_params = [0u8; 28];
        raw_params[16..20].copy_from_slice(&16384u32.to_le_bytes());
        raw_params[20..22].copy_from_slice(&4u16.to_le_bytes()); // divisor = 4
        raw_params[22..24].copy_from_slice(&2u16.to_le_bytes()); // remainder = 2
        raw_params[24..26].copy_from_slice(&8u16.to_le_bytes()); // ndp align = 8
        let params = NcmParams::from_ntb_params(&raw_params).unwrap();
        let n2 = ncm_wrap_tx_aligned(9, &frame, params, &mut ncm_buf).unwrap();
        let ndp_idx = u16::from_le_bytes([ncm_buf[10], ncm_buf[11]]) as usize;
        assert_eq!(ndp_idx % 8, 0);
        let dgram_idx = u16::from_le_bytes([ncm_buf[ndp_idx + 8], ncm_buf[ndp_idx + 9]]) as usize;
        assert_eq!(dgram_idx % 4, 2);
        got.clear();
        ncm_unwrap_rx(&ncm_buf[..n2], |f| got.push(f.to_vec()));
        assert_eq!(got, alloc::vec![frame.to_vec()]);
    }
}
