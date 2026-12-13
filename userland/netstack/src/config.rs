//! Settings of the network for the whole computer, from `delta_abi::NET_CONFIG`.

use delta_abi::{NET_AUTO, NET_MANUAL, NET_OFF};

use crate::{Ip, NO_ADDRESS};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Config {
    /// `NET_AUTO`, `NET_MANUAL` or `NET_OFF`.
    pub mode: u8,
    pub address: Ip,
    pub mask: Ip,
    pub gateway: Ip,
    pub dns: Ip,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: NET_AUTO,
            address: NO_ADDRESS,
            mask: NO_ADDRESS,
            gateway: NO_ADDRESS,
            dns: NO_ADDRESS,
        }
    }
}

impl Config {
    /// Reads `key=value` lines. A fixed address that cannot be used means DHCP.
    pub fn parse(text: &str) -> Self {
        let mut config = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            let ip = parse_ip(value).unwrap_or(NO_ADDRESS);
            match key {
                "mode" => {
                    config.mode = match value {
                        "manual" => NET_MANUAL,
                        "off" => NET_OFF,
                        _ => NET_AUTO,
                    }
                }
                "address" => config.address = ip,
                "mask" => config.mask = ip,
                "gateway" => config.gateway = ip,
                "dns" => config.dns = ip,
                _ => {}
            }
        }
        if config.mode == NET_MANUAL && !config.usable() {
            config.mode = NET_AUTO;
        }
        config
    }

    /// Whether a fixed address and its mask make sense.
    pub fn usable(&self) -> bool {
        let mask = u32::from_be_bytes(self.mask);
        // The ones of a mask come first.
        let mask_ok = mask != 0 && mask.leading_ones() + mask.trailing_zeros() == 32;
        let host = u32::from_be_bytes(self.address) & !mask;
        mask_ok
            && self.address != NO_ADDRESS
            && self.address[0] != 127
            && self.address[0] < 224
            && host != 0
            && host != !mask
    }

    /// The text of the file.
    pub fn write(&self, out: &mut [u8; 128]) -> usize {
        let mut len = 0;
        let mut put = |text: &[u8]| {
            out[len..len + text.len()].copy_from_slice(text);
            len += text.len();
        };
        put(match self.mode {
            NET_MANUAL => b"mode=manual\n",
            NET_OFF => b"mode=off\n",
            _ => b"mode=auto\n",
        });
        if self.mode == NET_MANUAL {
            for (key, ip) in [
                (&b"address="[..], self.address),
                (b"mask=", self.mask),
                (b"gateway=", self.gateway),
                (b"dns=", self.dns),
            ] {
                put(key);
                for (i, byte) in ip.iter().enumerate() {
                    if i > 0 {
                        put(b".");
                    }
                    let digits = [b'0' + byte / 100, b'0' + byte / 10 % 10, b'0' + byte % 10];
                    let skip = match byte {
                        100.. => 0,
                        10.. => 1,
                        _ => 2,
                    };
                    put(&digits[skip..]);
                }
                put(b"\n");
            }
        }
        len
    }
}

/// `a.b.c.d` as an address.
pub fn parse_ip(text: &str) -> Option<Ip> {
    let mut parts = text.split('.');
    let mut ip = [0; 4];
    for byte in &mut ip {
        let part = parts.next()?;
        if part.is_empty() || part.len() > 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *byte = part.parse().ok()?;
    }
    parts.next().is_none().then_some(ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_a_fixed_address() {
        let config = Config::parse(
            "mode=manual\naddress=192.0.2.10\nmask=255.255.255.0\ngateway=192.0.2.1\ndns=9.9.9.9\n",
        );
        assert_eq!(config.mode, NET_MANUAL);
        assert_eq!(config.address, [192, 0, 2, 10]);
        assert_eq!(config.dns, [9, 9, 9, 9]);
        let mut out = [0; 128];
        let len = config.write(&mut out);
        let text = core::str::from_utf8(&out[..len]).unwrap();
        assert_eq!(Config::parse(text), config);
    }

    #[test]
    fn bad_addresses_mean_dhcp() {
        for text in [
            "mode=manual\naddress=10.0.0.5\nmask=255.0.255.0",
            "mode=manual\naddress=10.0.0.0\nmask=255.255.255.0",
            "mode=manual\naddress=10.0.0.255\nmask=255.255.255.0",
            "mode=manual\naddress=127.0.0.2\nmask=255.0.0.0",
            "mode=manual\naddress=10.0.0.300\nmask=255.255.255.0",
            "mode=manual",
        ] {
            assert_eq!(Config::parse(text).mode, NET_AUTO, "{text}");
        }
        assert_eq!(Config::parse("mode=off").mode, NET_OFF);
        assert_eq!(Config::parse("").mode, NET_AUTO);
    }
}
