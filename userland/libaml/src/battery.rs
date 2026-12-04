//! Charge of all batteries together.

use crate::{Aml, EMBEDDED_CONTROLLER, Error, Machine, Problem, Value};

/// Numbers in front are the short form of these names.
const BATTERY: (u64, &[u8]) = (0x0A0C_D041, b"PNP0C0A");
const CONTROLLER: (u64, &[u8]) = (0x090C_D041, b"PNP0C09");
const POWER_SUPPLY: (u64, &[u8]) = (0, b"ACPI0003");

const PRESENT: u64 = 1 << 4;
const CHARGING: u64 = 1 << 1;
const UNKNOWN: u64 = 0xFFFF_FFFF;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Status {
    pub present: bool,
    pub percent: u8,
    pub charging: bool,
    /// Connected to the mains.
    pub external: bool,
    pub millivolts: u16,
    /// Method that did not work, and why.
    pub trouble: Option<(&'static [u8; 4], Error)>,
}

/// Batteries and power supplies of the computer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Batteries {
    batteries: [Option<u16>; 4],
    supplies: [Option<u16>; 4],
}

impl Batteries {
    /// Finds them and prepares the code for questions. `None` if this computer has no battery.
    pub fn find(aml: &mut Aml<impl Machine>) -> Option<Self> {
        let found = Self {
            batteries: aml.find_devices(BATTERY),
            supplies: aml.find_devices(POWER_SUPPLY),
        };
        let mut node = found.batteries[0]?;
        // Code for the parents comes first.
        let mut parents = [0; 8];
        for parent in &mut parents {
            node = aml.parent(node);
            *parent = node;
        }
        for parent in parents.into_iter().rev().filter(|parent| *parent != 0) {
            let _ = aml.evaluate(parent, b"_INI", &[]);
        }
        for controller in aml.find_devices(CONTROLLER).into_iter().flatten() {
            // Tells that the controller can be used.
            let _ = aml.evaluate(controller, b"_REG", &[EMBEDDED_CONTROLLER.into(), 1]);
        }
        aml.forget();
        Some(found)
    }

    pub fn status(&self, aml: &mut Aml<impl Machine>) -> Status {
        let mut status = Status::default();
        let (mut charge, mut capacity) = (0, 0);
        for battery in self.batteries.into_iter().flatten() {
            let here = match aml.evaluate(battery, b"_STA", &[]) {
                Ok(value) => aml.number(value).is_ok_and(|state| state & PRESENT != 0),
                // Without this method, it is always there.
                Err(Error {
                    problem: Problem::Missing,
                    at: 0,
                }) => true,
                Err(error) => {
                    status.trouble = Some((b"_STA", error));
                    true
                }
            };
            if !here {
                continue;
            }
            // The new list has its version in front.
            let (list, first) = match aml.evaluate(battery, b"_BIF", &[]) {
                Ok(list) => (list, 1),
                Err(_) => match aml.evaluate(battery, b"_BIX", &[]) {
                    Ok(list) => (list, 2),
                    Err(error) => {
                        status.trouble = Some((b"_BIF", error));
                        continue;
                    }
                },
            };
            let sizes = [aml.field(list, first + 1), aml.field(list, first)];
            let full = sizes.into_iter().flatten().find(|size| *size > 0);
            let now = match aml.evaluate(battery, b"_BST", &[]) {
                Ok(now) => now,
                Err(error) => {
                    status.trouble = Some((b"_BST", error));
                    continue;
                }
            };
            if let (Some(full), Some(left)) = (full, aml.field(now, 2)) {
                status.present = true;
                charge += left;
                capacity += full;
                let state = aml.field(now, 0).unwrap_or(0);
                status.charging |= state & CHARGING != 0;
                let voltage = aml.field(now, 3).unwrap_or(0);
                status.millivolts = voltage.try_into().unwrap_or(0);
            }
        }
        let percent = (charge * 100).checked_div(capacity);
        status.percent = percent.map_or(0, |percent| percent.min(100) as u8);
        for supply in self.supplies.into_iter().flatten() {
            match aml.evaluate(supply, b"_PSR", &[]) {
                Ok(value) => status.external |= aml.number(value).is_ok_and(|on| on != 0),
                Err(error) => status.trouble = Some((b"_PSR", error)),
            }
        }
        aml.forget();
        status
    }
}

impl<M: Machine> Aml<'_, M> {
    fn find_devices(&mut self, id: (u64, &[u8])) -> [Option<u16>; 4] {
        let (mut found, mut last) = ([None; 4], 0);
        for place in &mut found {
            *place = loop {
                let Some(next) = self.devices().find(|device| *device > last) else {
                    break None;
                };
                last = next;
                if self.is(next, id) {
                    break Some(next);
                }
            };
        }
        self.forget();
        found
    }

    fn is(&mut self, device: u16, id: (u64, &[u8])) -> bool {
        // Only other devices need a method for this.
        let fixed = self
            .child(device, b"_HID")
            .is_some_and(|node| !self.is_method(node));
        match fixed.then(|| self.evaluate(device, b"_HID", &[])) {
            Some(Ok(Value::Number(number))) => number == id.0,
            Some(Ok(value)) => self.bytes(value) == Some(id.1),
            _ => false,
        }
    }

    fn field(&mut self, package: Value, index: usize) -> Option<u64> {
        let value = self.entry(package, index)?;
        // Some BIOSes extend 16 bits to more.
        let number = self.number(value).ok()? & 0xFFFF_FFFF;
        (number != UNKNOWN).then_some(number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Memory, Node, sample};

    /// Memory of the embedded controller.
    struct Laptop([u8; 256]);

    impl Machine for Laptop {
        fn read(&mut self, space: u8, address: u64) -> u8 {
            assert_eq!(space, EMBEDDED_CONTROLLER);
            self.0[address as usize]
        }
        fn write(&mut self, _space: u8, address: u64, value: u8) {
            self.0[address as usize] = value;
        }
        fn sleep(&mut self, _ms: u64) {}
        fn uptime_ms(&mut self) -> u64 {
            0
        }
    }

    #[test]
    fn reads_a_battery() {
        let table = sample::table(None);
        let memory = Memory {
            nodes: &mut [Node::default(); 100],
            bytes: &mut [0; 1000],
            values: &mut [Value::None; 400],
        };
        let mut laptop = Laptop([0; 256]);
        // 3000 of 4000 mAh, 11.1 V, charging.
        laptop.0[0x40..0x45].copy_from_slice(&[0xB8, 0x0B, 0x5C, 0x2B, 0b111]);
        let mut aml = Aml::new(&table, memory, laptop).unwrap();
        aml.load(0).unwrap();
        assert_eq!(aml.skipped, 0);
        let batteries = Batteries::find(&mut aml).unwrap();
        let full = Status {
            present: true,
            percent: 75,
            charging: true,
            external: true,
            millivolts: 11_100,
            trouble: None,
        };
        // The memory must not run out.
        for _ in 0..100 {
            assert_eq!(batteries.status(&mut aml), full);
        }
        aml.machine.0[0x44] = 0;
        assert_eq!(batteries.status(&mut aml), Status::default());
    }
}
