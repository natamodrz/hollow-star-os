//! Loads ACPI tables from files, and shows the names, the batteries and all problems.

use libaml::battery::Batteries;
use libaml::{Aml, MEMORY, Machine, Memory, Node, Value};

/// Without hardware. `WINDOW=fe802000:<bytes in hex>` puts bytes at an address in memory, for
/// laptops whose controller has its data there.
struct Nothing(u64, Vec<u8>);

impl Machine for Nothing {
    fn read(&mut self, space: u8, address: u64) -> u8 {
        let place = address.wrapping_sub(self.0) as usize;
        let byte = self.1.get(place).filter(|_| space == MEMORY);
        byte.copied().unwrap_or(0)
    }
    fn write(&mut self, space: u8, address: u64, value: u8) {
        if std::env::var("ALL").is_ok() {
            println!("write {space} {address:x} = {value:x}");
        }
    }
    fn sleep(&mut self, _ms: u64) {}
    fn uptime_ms(&mut self) -> u64 {
        0
    }
}

fn main() {
    let mut code = Vec::new();
    let mut starts = Vec::new();
    for path in std::env::args().skip(1) {
        starts.push(code.len());
        code.extend(std::fs::read(path).expect("table"));
    }
    let memory = Memory {
        nodes: vec![Node::default(); 32768].leak(),
        bytes: vec![0; 256 << 10].leak(),
        values: vec![Value::None; 32768].leak(),
    };
    let window = std::env::var("WINDOW").unwrap_or_default();
    let (start, bytes) = window.split_once(':').unwrap_or(("0", ""));
    let byte = |i| u8::from_str_radix(&bytes[i..i + 2], 16).expect("hex");
    let machine = Nothing(
        u64::from_str_radix(start, 16).expect("address"),
        (0..bytes.len()).step_by(2).map(byte).collect(),
    );
    let mut aml = Aml::new(&code, memory, machine).expect("memory");
    for start in starts {
        println!("{start:x}: {:?}", aml.load(start));
    }
    println!("{} names, {} skipped", aml.nodes(), aml.skipped);
    let devices: Vec<u16> = aml.devices().collect();
    println!("{} devices", devices.len());
    for device in devices {
        for name in [b"_HID", b"_STA", b"_CRS"] {
            let result = aml.evaluate(device, name, &[]);
            if result.is_err_and(|error| error.problem != libaml::Problem::Missing || error.at != 0)
                || std::env::var("ALL").is_ok()
            {
                println!("{} {}: {result:x?}", aml.name(device), name.escape_ascii());
            }
            aml.forget();
        }
    }
    if let Some(batteries) = Batteries::find(&mut aml) {
        println!("{batteries:?}: {:?}", batteries.status(&mut aml));
    }
}
