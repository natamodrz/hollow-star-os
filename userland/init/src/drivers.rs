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
//!
//! A driver can do everything with its device, and through it often with the whole computer. So only
//! drivers with a right signature start (`guardian_core::signed`): those of Hollow Star OS, and in
//! developer mode those of the keys that the owner of the computer trusts.

use guardian_core::signed::{self, Author, DRIVER_SIGNATURE, OWN_KEYS, Own};
use libdelta::delta_abi::PciDeviceInfo;
use libdelta::{Result, Shm, fs, pci_devices, println, spawn_driver};
use vfs_core::sha256;

const FOLDER: &str = "/system/Library/Extensions";
const MOST: usize = 32;
/// Bundle and digests of `Info` and `exec` of the drivers that were built with this program.
const OWN_DRIVERS: &[(&str, [u8; 32], [u8; 32])] =
    include!(concat!(env!("OUT_DIR"), "/drivers.rs"));

pub fn start() {
    let mut devices = [PciDeviceInfo::default(); MOST];
    let count = pci_devices(&mut devices).unwrap_or(0);
    if count == 0 {
        return;
    }
    let Ok(list) = fs::list(FOLDER) else {
        return;
    };
    let keys = fs::read(OWN_KEYS);
    let own = Own(keys.as_deref().map_or("", text_of));
    for line in text_of(&list).lines() {
        let Some(bundle) = line
            .strip_prefix("[DIR]")
            .map(|name| name.trim().trim_end_matches('/'))
            .filter(|name| name.ends_with(".dkex"))
        else {
            continue;
        };
        let mut wanted = None;
        for (index, place) in devices[..count].iter_mut().enumerate() {
            let device = *place;
            if device.owner != 0 {
                continue;
            }
            let info = match &wanted {
                Some(info) => info,
                None => wanted.insert(read(bundle, "Info")),
            };
            let Ok(info) = info else { break };
            if !matches(text_of(info), &device) {
                continue;
            }
            let name = bundle.trim_end_matches(".dkex");
            // What is checked is what starts: nothing is read again.
            let program = read(bundle, "exec");
            if let Ok(program) = &program
                && !is_trusted(bundle, info, program, own)
            {
                break;
            }
            match program.and_then(|program| spawn_driver(name, &program, index)) {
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

/// Whether the driver may start, with a line in the log if not.
fn is_trusted(bundle: &str, info: &[u8], program: &[u8], own: Own) -> bool {
    let digests = (sha256::digest(info), sha256::digest(program));
    let built_in = |(name, info, exec): &(&str, _, _)| *name == bundle && (*info, *exec) == digests;
    if OWN_DRIVERS.iter().any(built_in) {
        return true;
    }
    let signature = read(bundle, DRIVER_SIGNATURE);
    let signature = signature.as_deref().map_or("", text_of);
    let author = signed::driver(signature, bundle, info, program, own);
    match author {
        Author::System => println!("[init]   {bundle}: signed by Hollow Star OS"),
        Author::Own(name) => {
            println!("[init]   {bundle}: signed by {name}, a key of this computer")
        }
        Author::Unknown(key) => {
            println!("[init]   {bundle}: refused, signed by an unknown key {key}")
        }
        Author::Nobody => println!("[init]   {bundle}: refused, it has no signature"),
        Author::Forged => {
            println!("[init]   {bundle}: refused, it was changed or the signature is wrong")
        }
    }
    author.is_trusted()
}

fn read(bundle: &str, file: &str) -> Result<Shm> {
    let mut buffer = [0; 64];
    fs::read(path(&mut buffer, bundle, file))
}

fn text_of(bytes: &[u8]) -> &str {
    core::str::from_utf8(bytes).unwrap_or("")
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

/// Whether the text of `Info` names the device.
fn matches(info: &str, device: &PciDeviceInfo) -> bool {
    info.lines()
        .filter_map(|line| line.trim().strip_prefix("match="))
        .any(|rule| fits(rule.trim(), device))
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
