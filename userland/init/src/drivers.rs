//! Starts drivers from `/system/Library/Extensions/<Name>.dkex/` for PCI devices without a built-in
//! driver. Each bundle has `exec` (the program) and `Info`, lines of `key=value`:
//!
//! ```text
//! name=Edu
//! match=1234:11e8          vendor:product in hexadecimal, any number of lines
//! match=class:0300         class and subclass (also class:030000 with the interface)
//! ```
//!
//! A driver gets one device; a second matching device starts the driver again.

use libdelta::delta_abi::PciDeviceInfo;
use libdelta::{Result, fs, pci_devices, println, spawn_driver};

const FOLDER: &str = "/system/Library/Extensions";
const MOST: usize = 32;

pub fn start() {
    let mut devices = [PciDeviceInfo::default(); MOST];
    let count = pci_devices(&mut devices).unwrap_or(0);
    if count == 0 {
        return;
    }
    let Ok(list) = fs::list(FOLDER) else {
        return;
    };
    let text = core::str::from_utf8(&list).unwrap_or("");
    for line in text.lines() {
        let Some(bundle) = line
            .strip_prefix("[DIR]")
            .map(|name| name.trim().trim_end_matches('/'))
            .filter(|name| name.ends_with(".dkex"))
        else {
            continue;
        };
        for (index, place) in devices[..count].iter_mut().enumerate() {
            let device = *place;
            if device.owner != 0 {
                continue;
            }
            match matches(bundle, &device) {
                Ok(true) => {}
                _ => continue,
            }
            let name = bundle.trim_end_matches(".dkex");
            match start_one(bundle, name, index) {
                Ok(pid) => {
                    place.owner = pid as u64;
                    println!(
                        "[init]   Driver {name} started for PCI {:04x}:{:04x} (process {pid})",
                        device.vendor, device.product
                    );
                }
                Err(code) => println!("[init]   Driver {name} did not start: error {code}"),
            }
        }
    }
}

fn path<'a>(buffer: &'a mut [u8; 64], bundle: &str, file: &str) -> &'a str {
    let parts = [FOLDER, "/", bundle, "/", file];
    let mut at = 0;
    for part in parts {
        let end = (at + part.len()).min(buffer.len());
        buffer[at..end].copy_from_slice(&part.as_bytes()[..end - at]);
        at = end;
    }
    core::str::from_utf8(&buffer[..at]).unwrap_or("")
}

/// Whether `Info` of the bundle names the device.
fn matches(bundle: &str, device: &PciDeviceInfo) -> Result<bool> {
    let mut buffer = [0; 64];
    let info = fs::read(path(&mut buffer, bundle, "Info"))?;
    let text = core::str::from_utf8(&info).unwrap_or("");
    Ok(text
        .lines()
        .filter_map(|line| line.trim().strip_prefix("match="))
        .any(|rule| fits(rule.trim(), device)))
}

fn fits(rule: &str, device: &PciDeviceInfo) -> bool {
    let hex = |text: &str| u32::from_str_radix(text, 16).ok();
    if let Some(class) = rule.strip_prefix("class:") {
        return match (class.len(), hex(class)) {
            (4, Some(class)) => device.class >> 8 == class,
            (6, Some(class)) => device.class == class,
            _ => false,
        };
    }
    let Some((vendor, product)) = rule.split_once(':') else {
        return false;
    };
    hex(vendor) == Some(device.vendor.into()) && hex(product) == Some(device.product.into())
}

fn start_one(bundle: &str, name: &str, index: usize) -> Result<usize> {
    let mut buffer = [0; 64];
    let program = fs::read(path(&mut buffer, bundle, "exec"))?;
    spawn_driver(name, &program, index)
}
