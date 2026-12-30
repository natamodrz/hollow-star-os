#![no_std]
#![no_main]

//! `drivers`: command-line driver manager sharing the engine of `Drivers.hsapp`.

#[path = "../../drivers/src/engine.rs"]
#[allow(dead_code, reason = "shared with Drivers.hsapp")]
mod engine;
#[path = "../../nettools/src/https.rs"]
#[allow(dead_code, reason = "shared with nettools and update")]
mod https;
#[path = "../../packages/src/install.rs"]
#[allow(dead_code, reason = "shared with Packages and hspkg")]
mod install;

use engine::{DriverItem, Hardware, InstalledDriver, MAX_ENTRIES, MAX_INSTALLED, ProgressSink};
use guardian_core::command::Command;
use libdelta::{println, start_info};
use libdelta_ui::i18n::tr;

const HELP: &str = "\
drivers detect [--url <url>]           scan PCI/USB hardware and match catalog
drivers list [--url <url>]             list all drivers in catalog for this arch
drivers installed                      list installed .dkex drivers
drivers install <id> [--url <url>]     download, verify and install a driver
drivers remove <package>               remove an installed driver package";

const HELP_PL: &str = "\
drivers detect [--url <url>]           wykryj sprzęt PCI/USB i dopasuj z katalogu
drivers list [--url <url>]             pokaż wszystkie sterowniki w katalogu
drivers installed                      pokaż zainstalowane sterowniki .dkex
drivers install <id> [--url <url>]     pobierz, zweryfikuj i zainstaluj sterownik
drivers remove <paczka>                usuń zainstalowaną paczkę sterownika";

struct CliProgress {
    last_pct: usize,
}

impl ProgressSink for CliProgress {
    fn update(&mut self, status: &str, percent: usize) {
        if percent == 100 || percent >= self.last_pct + 20 || self.last_pct == 0 {
            println!("  [{percent:3}%] {status}");
            self.last_pct = percent;
        }
    }
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    libdelta_ui::settings::load();
    let Some(cmd) = Command::read(start_info()) else {
        println!("{}", tr(HELP, HELP_PL));
        return 1;
    };
    let mut words = cmd.rest();
    let Some(sub) = words.next() else {
        println!("{}", tr(HELP, HELP_PL));
        return 1;
    };

    let mut arg: Option<&str> = None;
    let mut url: Option<&str> = None;
    while let Some(w) = words.next() {
        if w == "--url" {
            url = words.next();
        } else if arg.is_none() {
            arg = Some(w);
        }
    }

    match sub {
        "detect" => cmd_detect(url),
        "list" => cmd_list(url),
        "installed" => cmd_installed(),
        "install" => match arg {
            Some(id) => cmd_install(id, url),
            None => {
                println!("{}", tr(HELP, HELP_PL));
                1
            }
        },
        "remove" => match arg {
            Some(pkg) => cmd_remove(pkg),
            None => {
                println!("{}", tr(HELP, HELP_PL));
                1
            }
        },
        _ => {
            println!("{}", tr(HELP, HELP_PL));
            1
        }
    }
}

fn cmd_detect(url: Option<&str>) -> usize {
    let hw = Hardware::scan();
    println!(
        "{}: {} PCI, {} USB",
        tr("Detected hardware", "Wykryty sprzęt"),
        hw.pci_count,
        hw.usb_count
    );
    for dev in hw.pci_slice() {
        let class = (dev.class >> 16) as u8;
        let subclass = (dev.class >> 8) as u8;
        println!(
            "  PCI {:04x}:{:04x} class {:02x}:{:02x}{}",
            dev.vendor,
            dev.product,
            class,
            subclass,
            if dev.owner != 0 { " [active]" } else { "" }
        );
    }
    for dev in hw.usb_slice() {
        println!(
            "  USB {:04x}:{:04x} class {:02x}",
            dev.vendor, dev.product, dev.class
        );
    }
    let mut items: [Option<DriverItem>; MAX_ENTRIES] = [const { None }; MAX_ENTRIES];
    match engine::load_catalog(url, &hw, &mut items) {
        Ok((count, trust)) => {
            println!("Catalog: {}", trust.label());
            let mut found = 0;
            for item in items[..count].iter().flatten() {
                if let Some(dev) = &item.matched_device {
                    println!(
                        "  [{}] {} v{} ({}) - {}{}",
                        &*item.id,
                        &*item.name,
                        &*item.version,
                        &**dev,
                        &*item.description,
                        if item.is_installed() {
                            " [installed]"
                        } else {
                            ""
                        }
                    );
                    found += 1;
                }
            }
            if found == 0 {
                println!(
                    "{}",
                    tr(
                        "No matching drivers in catalog.",
                        "Brak pasujących sterowników w katalogu."
                    )
                );
            }
            0
        }
        Err(err) => {
            println!("drivers: {err}");
            1
        }
    }
}

fn cmd_list(url: Option<&str>) -> usize {
    let hw = Hardware::scan();
    let mut items: [Option<DriverItem>; MAX_ENTRIES] = [const { None }; MAX_ENTRIES];
    match engine::load_catalog(url, &hw, &mut items) {
        Ok((count, trust)) => {
            println!("Catalog: {} ({count} entries)", trust.label());
            for item in items[..count].iter().flatten() {
                let (cat, _) = item.category.labels();
                println!(
                    "  {:<22} {:<10} v{:<8} {}",
                    &*item.id, cat, &*item.version, &*item.name
                );
            }
            0
        }
        Err(err) => {
            println!("drivers: {err}");
            1
        }
    }
}

fn cmd_installed() -> usize {
    let hw = Hardware::scan();
    let mut list: [Option<InstalledDriver>; MAX_INSTALLED] = [const { None }; MAX_INSTALLED];
    let count = engine::scan_installed(&hw, &mut list);
    if count == 0 {
        println!(
            "{}",
            tr(
                "No external .dkex drivers installed.",
                "Brak zainstalowanych sterowników .dkex."
            )
        );
        return 0;
    }
    for item in list[..count].iter().flatten() {
        println!(
            "  {}.dkex  pkg={}  ver={}  {}  {}",
            &*item.dkex_name,
            item.package_name.as_deref().unwrap_or("-"),
            item.version.as_deref().unwrap_or("-"),
            if item.active { "[active]" } else { "[standby]" },
            &*item.description
        );
    }
    0
}

fn cmd_install(id: &str, url: Option<&str>) -> usize {
    let hw = Hardware::scan();
    let mut items: [Option<DriverItem>; MAX_ENTRIES] = [const { None }; MAX_ENTRIES];
    let (count, trust) = match engine::load_catalog(url, &hw, &mut items) {
        Ok(res) => res,
        Err(err) => {
            println!("drivers: {err}");
            return 1;
        }
    };
    println!("Catalog: {}", trust.label());
    let Some(item) = items[..count]
        .iter()
        .flatten()
        .find(|i| &*i.id == id || &*i.package == id)
    else {
        println!(
            "drivers: {}: {id}",
            tr(
                "driver not found in catalog",
                "nie znaleziono sterownika w katalogu"
            )
        );
        return 1;
    };
    let mut progress = CliProgress { last_pct: 0 };
    match engine::install_driver(item, &mut progress) {
        Ok(()) => 0,
        Err(err) => {
            println!("drivers: {err}");
            1
        }
    }
}

fn cmd_remove(pkg: &str) -> usize {
    match engine::remove_driver(pkg) {
        Ok(()) => {
            println!(
                "{}",
                tr(
                    "Driver removed. Restart to apply.",
                    "Sterownik usunięty. Uruchom ponownie, aby zastosować."
                )
            );
            0
        }
        Err(err) => {
            println!("drivers: {err}");
            1
        }
    }
}
