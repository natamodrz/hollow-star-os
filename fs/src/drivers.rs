//! Driver catalog parser and hardware matcher for `hollow-star-drivers`.
//!
//! `catalog.txt` is a plain-text, Ed25519-signed index (`Kind::Catalog`) listing downloadable
//! `.hspkg` driver packages from GitHub Releases:
//!
//! ```text
//! [qemu-edu]
//! name = QEMU EDU Test Device
//! category = other
//! vendor = QEMU
//! version = 0.1.0
//! arch = x86_64
//! match = pci:1234:11e8
//! description = Example driver for QEMU -device edu
//! package = drv-edu-x86_64
//! dkex = Edu
//! url = https://github.com/natamodrz/hollow-star-drivers/releases/download/qemu-edu-0.1.0/Edu-x86_64.hspkg
//! sha256 = 0123...
//! size = 24576
//! licence = GPL-3.0-or-later
//!
//! signature=<public key> <ed25519 signature>
//! ```

/// Hardware category shown as a filter in the Drivers app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Gpu,
    Wifi,
    Modem,
    Bluetooth,
    Other,
}

impl Category {
    pub fn parse(text: &str) -> Self {
        match text.trim() {
            "gpu" | "GPU" | "graphics" | "display" => Self::Gpu,
            "wifi" | "wi-fi" | "Wi-Fi" | "wireless" | "wlan" => Self::Wifi,
            "modem" | "gsm" | "cellular" | "wwan" => Self::Modem,
            "bluetooth" | "bt" => Self::Bluetooth,
            _ => Self::Other,
        }
    }

    pub const fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Gpu => ("GPU", "Grafika"),
            Self::Wifi => ("Wi-Fi", "Wi-Fi"),
            Self::Modem => ("Modem / GSM", "Modem / GSM"),
            Self::Bluetooth => ("Bluetooth", "Bluetooth"),
            Self::Other => ("Other", "Inne"),
        }
    }
}

/// One driver entry parsed from `catalog.txt`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogEntry<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub category: Category,
    pub vendor: &'a str,
    pub version: &'a str,
    pub arch: &'a str,
    pub description: &'a str,
    pub package: &'a str,
    pub dkex: &'a str,
    pub url: &'a str,
    pub sha256: &'a str,
    pub size: u64,
    pub licence: &'a str,
    pub matches: &'a str,
}

impl<'a> CatalogEntry<'a> {
    const fn empty(id: &'a str) -> Self {
        Self {
            id,
            name: id,
            category: Category::Other,
            vendor: "",
            version: "",
            arch: "any",
            description: "",
            package: "",
            dkex: "",
            url: "",
            sha256: "",
            size: 0,
            licence: "",
            matches: "",
        }
    }

    /// Whether this entry can be installed on `target_arch` (`"x86"` or `"x86_64"`).
    pub fn supports_arch(&self, target_arch: &str) -> bool {
        self.arch == "any" || self.arch == target_arch
    }

    /// Whether any rule in `matches` matches the given PCI device.
    pub fn matches_pci(&self, vendor: u16, device: u16, class: u8, subclass: u8) -> bool {
        matches_pci(self.matches, vendor, device, class, subclass)
    }

    /// Whether any rule in `matches` matches the given USB device.
    pub fn matches_usb(&self, vendor: u16, product: u16, class: u8) -> bool {
        matches_usb(self.matches, vendor, product, class)
    }
}

/// Iterates over valid `[id]` sections in `catalog.txt`.
pub struct CatalogIter<'a> {
    rest: &'a str,
}

impl<'a> Iterator for CatalogIter<'a> {
    type Item = CatalogEntry<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        // Find the next `[section]` header.
        let id = loop {
            let line = next_line(&mut self.rest)?;
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("signature=") {
                continue;
            }
            if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                let inner = inner.trim();
                if !inner.is_empty() {
                    break inner;
                }
            }
        };

        let mut entry = CatalogEntry::empty(id);
        while !self.rest.is_empty() {
            // Peek at the next line; stop before the next `[section]` or `signature=`.
            let peek = self.rest.lines().next().unwrap_or("").trim();
            if peek.starts_with('[') || peek.starts_with("signature=") {
                break;
            }
            let Some(line) = next_line(&mut self.rest) else {
                break;
            };
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let Some((key, value)) = trimmed.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim(), value.trim());
            match key {
                "name" => entry.name = value,
                "category" => entry.category = Category::parse(value),
                "vendor" => entry.vendor = value,
                "version" => entry.version = value,
                "arch" => entry.arch = value,
                "description" => entry.description = value,
                "package" => entry.package = value,
                "dkex" => entry.dkex = value,
                "url" => entry.url = value,
                "sha256" => entry.sha256 = value,
                "size" => entry.size = value.parse().unwrap_or(0),
                "licence" | "license" => entry.licence = value,
                "match" => entry.matches = value,
                _ => {}
            }
        }
        Some(entry)
    }
}

/// Parses `catalog.txt` into an iterator of [`CatalogEntry`] items.
pub fn parse_catalog(text: &str) -> CatalogIter<'_> {
    CatalogIter { rest: text }
}

fn next_line<'a>(rest: &mut &'a str) -> Option<&'a str> {
    if rest.is_empty() {
        return None;
    }
    match rest.find('\n') {
        Some(pos) => {
            let line = rest[..pos].trim_end_matches('\r');
            *rest = &rest[pos + 1..];
            Some(line)
        }
        None => {
            let line = rest.trim_end_matches('\r');
            *rest = "";
            Some(line)
        }
    }
}

fn match_tokens(rules: &str) -> impl Iterator<Item = &str> {
    rules
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|tok| !tok.is_empty())
}

/// Returns `true` if any token in `rules` matches the PCI device.
///
/// Supported token forms:
/// - `pci:<vvvv>:<dddd>` (exact vendor & device ID in hex)
/// - `pci:<vvvv>:*` (any device from vendor)
/// - `pci:class:<cc><ss>` (4 hex digits: class + subclass)
/// - `pci:class:<cc>` (2 hex digits: class only)
pub fn matches_pci(rules: &str, vendor: u16, device: u16, class: u8, subclass: u8) -> bool {
    for token in match_tokens(rules) {
        let Some(rest) = token.strip_prefix("pci:") else {
            continue;
        };
        if let Some(cls) = rest.strip_prefix("class:") {
            if cls.len() == 4
                && let Ok(c) = u8::from_str_radix(&cls[..2], 16)
                && let Ok(s) = u8::from_str_radix(&cls[2..4], 16)
                && c == class
                && s == subclass
            {
                return true;
            }
            if cls.len() == 2
                && let Ok(c) = u8::from_str_radix(cls, 16)
                && c == class
            {
                return true;
            }
            continue;
        }
        let Some((v, d)) = rest.split_once(':') else {
            continue;
        };
        let Ok(v) = u16::from_str_radix(v, 16) else {
            continue;
        };
        if v != vendor {
            continue;
        }
        if d == "*" {
            return true;
        }
        if let Ok(d) = u16::from_str_radix(d, 16)
            && d == device
        {
            return true;
        }
    }
    false
}

/// Returns `true` if any token in `rules` matches the USB device.
///
/// Supported token forms:
/// - `usb:<vvvv>:<pppp>` (exact vendor & product ID in hex)
/// - `usb:<vvvv>:*` (any product from vendor)
/// - `usb:class:<cc>` (2 hex digits: USB class)
pub fn matches_usb(rules: &str, vendor: u16, product: u16, class: u8) -> bool {
    for token in match_tokens(rules) {
        let Some(rest) = token.strip_prefix("usb:") else {
            continue;
        };
        if let Some(cls) = rest.strip_prefix("class:") {
            if let Ok(c) = u8::from_str_radix(cls, 16)
                && c == class
            {
                return true;
            }
            continue;
        }
        let Some((v, p)) = rest.split_once(':') else {
            continue;
        };
        let Ok(v) = u16::from_str_radix(v, 16) else {
            continue;
        };
        if v != vendor {
            continue;
        }
        if p == "*" {
            return true;
        }
        if let Ok(p) = u16::from_str_radix(p, 16)
            && p == product
        {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
# Hollow Star OS driver catalog
[qemu-edu-x86_64]
name = QEMU EDU Test Device
category = other
vendor = QEMU
version = 0.1.0
arch = x86_64
match = pci:1234:11e8
description = Example PCI driver
package = drv-edu-x86_64
dkex = Edu
url = https://github.com/natamodrz/hollow-star-drivers/releases/download/edu-0.1.0/Edu-x86_64.hspkg
sha256 = aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
size = 12345
licence = GPL-3.0-or-later

[rtl-wifi-usb]
name = Realtek USB Wi-Fi
category = wifi
vendor = Realtek
version = 0.2.0
arch = any
match = usb:0bda:8812 usb:0bda:b812
description = USB Wi-Fi adapter
package = rtl-wifi
dkex = RtlWifi
url = https://example.com/RtlWifi.hspkg
size = 98765
licence = MIT + Realtek firmware

signature=3164c567ce52e20fa047d4c44d04e9c8c062b61d1faee359adc7e6df4718729a 00
";

    #[test]
    fn parses_catalog_sections() {
        let mut iter = parse_catalog(SAMPLE);
        let first = iter.next().unwrap();
        assert_eq!(first.id, "qemu-edu-x86_64");
        assert_eq!(first.name, "QEMU EDU Test Device");
        assert_eq!(first.category, Category::Other);
        assert_eq!(first.vendor, "QEMU");
        assert_eq!(first.version, "0.1.0");
        assert_eq!(first.arch, "x86_64");
        assert_eq!(first.package, "drv-edu-x86_64");
        assert_eq!(first.dkex, "Edu");
        assert_eq!(first.size, 12345);
        assert!(first.supports_arch("x86_64"));
        assert!(!first.supports_arch("x86"));
        assert!(first.matches_pci(0x1234, 0x11e8, 0x00, 0xFF));
        assert!(!first.matches_pci(0x10de, 0x2b85, 0x03, 0x00));

        let second = iter.next().unwrap();
        assert_eq!(second.id, "rtl-wifi-usb");
        assert_eq!(second.category, Category::Wifi);
        assert!(second.supports_arch("x86"));
        assert!(second.supports_arch("x86_64"));
        assert!(second.matches_usb(0x0bda, 0x8812, 0x00));
        assert!(second.matches_usb(0x0bda, 0xb812, 0x00));
        assert!(!second.matches_usb(0x0bda, 0x1234, 0x00));

        assert!(iter.next().is_none());
    }

    #[test]
    fn matches_wildcards_and_classes() {
        assert!(matches_pci("pci:10de:*", 0x10de, 0x2b85, 0x03, 0x00));
        assert!(!matches_pci("pci:10de:*", 0x8086, 0x0f31, 0x03, 0x00));
        assert!(matches_pci("pci:class:0280", 0x14e4, 0x4365, 0x02, 0x80));
        assert!(!matches_pci("pci:class:0280", 0x8086, 0x100e, 0x02, 0x00));
        assert!(matches_pci("pci:class:03", 0x10de, 0x2b85, 0x03, 0x00));
        assert!(matches_usb("usb:0bda:*", 0x0bda, 0x8179, 0xFF));
        assert!(matches_usb("usb:class:02", 0x12d1, 0x1506, 0x02));
    }
}
