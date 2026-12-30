//! Charge of all batteries together.

use crate::{Aml, EMBEDDED_CONTROLLER, Error, Machine, Problem, Value};

/// Numbers in front are the short form of these names.
const BATTERY: (u64, &[u8]) = (0x0A0C_D041, b"PNP0C0A");
const CONTROLLER: (u64, &[u8]) = (0x090C_D041, b"PNP0C09");
const POWER_SUPPLY: (u64, &[u8]) = (0, b"ACPI0003");

const PRESENT: u64 = 1 << 4;
const CHARGING: u64 = 1 << 1;
const UNKNOWN: u64 = 0xFFFF_FFFF;
/// For code that prepares the hardware. Some BIOSes (ThinkPad) wait there for an answer that they
/// only give in ACPI mode, and the battery works without it.
const PREPARE_MS: u64 = 1_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BatterySlot {
    pub present: bool,
    pub percent: u8,
    pub charging: bool,
    pub millivolts: u16,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Status {
    pub present: bool,
    /// Number of batteries currently present (`0..=4`; changes on hot-plug docks).
    pub count: u8,
    pub percent: u8,
    pub charging: bool,
    /// Connected to the mains.
    pub external: bool,
    pub millivolts: u16,
    /// Individual status of each ACPI battery bay (`0..4`).
    pub slots: [BatterySlot; 4],
    /// Method that did not work, and why.
    pub trouble: Option<(&'static [u8; 4], Error)>,
}

/// Batteries and power supplies of the computer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Batteries {
    batteries: [Option<u16>; 4],
    supplies: [Option<u16>; 4],
    /// Code for the start that did not work, and why.
    pub trouble: Option<(&'static [u8; 4], Error)>,
}

impl Batteries {
    /// Finds them and prepares the code for questions. `None` if this computer has no battery.
    pub fn find(aml: &mut Aml<impl Machine>) -> Option<Self> {
        let mut found = Self {
            batteries: aml.find_devices(BATTERY),
            supplies: aml.find_devices(POWER_SUPPLY),
            trouble: None,
        };
        let _ = found.batteries[0]?;
        // Collect unique ancestors of all discovered batteries (including hot-plug dock bays).
        let mut parents = [0u16; 16];
        let mut parent_count = 0usize;
        for mut node in found.batteries.into_iter().flatten() {
            let mut chain = [0u16; 8];
            for slot in &mut chain {
                node = aml.parent(node);
                *slot = node;
            }
            for ancestor in chain.into_iter().rev().filter(|p| *p != 0) {
                if parent_count < parents.len() && !parents[..parent_count].contains(&ancestor) {
                    parents[parent_count] = ancestor;
                    parent_count += 1;
                }
            }
        }
        let controllers = aml.find_devices(CONTROLLER);
        let answer = core::mem::replace(&mut aml.limit, PREPARE_MS);
        // Tells that the controller can be used. Before the other code, which otherwise asks the
        // BIOS instead, and after it, because it may start from the beginning.
        let ready = |aml: &mut Aml<_>| {
            for controller in controllers.into_iter().flatten() {
                let _ = aml.evaluate(controller, b"_REG", &[EMBEDDED_CONTROLLER.into(), 1]);
            }
        };
        ready(aml);
        for parent in &parents[..parent_count] {
            match aml.evaluate(*parent, b"_INI", &[]) {
                Err(Error {
                    problem: Problem::Missing,
                    at: 0,
                })
                | Ok(_) => {}
                Err(error) => found.trouble = Some((b"_INI", error)),
            }
        }
        ready(aml);
        aml.limit = answer;
        aml.forget();
        Some(found)
    }

    pub fn status(&self, aml: &mut Aml<impl Machine>) -> Status {
        let mut status = Status::default();
        let (mut charge, mut capacity) = (0, 0);
        for (slot_index, battery) in self.batteries.into_iter().enumerate() {
            let Some(battery) = battery else {
                continue;
            };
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
            let unit = aml.field(list, first - 1).unwrap_or(0);
            let design_mv = aml.field(list, first + 3).unwrap_or(0);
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
                status.count = status.count.saturating_add(1);
                // Convert mAh (unit == 1) to mWh when design voltage is known so mixed batteries
                // (e.g. tablet + detachable dock battery) combine accurately.
                let (scaled_left, scaled_full) = if unit == 1 && design_mv > 0 {
                    (left * design_mv / 1000, full * design_mv / 1000)
                } else {
                    (left, full)
                };
                charge += scaled_left;
                capacity += scaled_full;
                let state = aml.field(now, 0).unwrap_or(0);
                let is_charging = state & CHARGING != 0;
                status.charging |= is_charging;
                let voltage: u16 = aml.field(now, 3).unwrap_or(0).try_into().unwrap_or(0);
                if voltage > 0 {
                    status.millivolts = voltage;
                }
                let own_percent = (left * 100)
                    .checked_div(full)
                    .map_or(0, |p| p.min(100) as u8);
                status.slots[slot_index] = BatterySlot {
                    present: true,
                    percent: own_percent,
                    charging: is_charging,
                    millivolts: voltage,
                };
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
    /// Runs the code for an event of the embedded controller.
    pub fn controller_event(&mut self, event: u8) {
        let digit = |value: u8| b"0123456789ABCDEF"[usize::from(value & 0xF)];
        let name = [b'_', b'Q', digit(event >> 4), digit(event)];
        for controller in self.find_devices(CONTROLLER).into_iter().flatten() {
            let _ = self.evaluate(controller, &name, &[]);
        }
        self.forget();
    }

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
pub(crate) mod tests {
    use super::*;
    use crate::{Memory, Node, sample};

    /// Memory of the embedded controller.
    pub struct Laptop(pub [u8; 256], pub u64, pub u32);

    impl Machine for Laptop {
        fn read(&mut self, space: u8, address: u64) -> u8 {
            assert_eq!(space, EMBEDDED_CONTROLLER);
            self.0[address as usize]
        }
        fn write(&mut self, _space: u8, address: u64, value: u8) {
            self.0[address as usize] = value;
            self.2 += 1;
        }
        fn sleep(&mut self, ms: u64) {
            self.1 += ms;
        }
        fn uptime_ms(&mut self) -> u64 {
            self.1
        }
        fn reached(&self) -> u32 {
            self.2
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
        let mut laptop = Laptop([0; 256], 0, 0);
        // 3000 of 4000 mAh, 11.1 V, charging.
        laptop.0[0x40..0x45].copy_from_slice(&[0xB8, 0x0B, 0x5C, 0x2B, 0b111]);
        let mut aml = Aml::new(&table, memory, laptop).unwrap();
        aml.load(0).unwrap();
        assert_eq!(aml.skipped, 0);
        let batteries = Batteries::find(&mut aml).unwrap();
        // The code for the start waits forever, which must not stop the battery.
        let (name, error) = batteries.trouble.unwrap();
        assert_eq!((name, error.problem), (b"_INI", Problem::Endless));
        assert!(aml.machine.1 < 2 * PREPARE_MS);
        let full = Status {
            present: true,
            count: 1,
            percent: 75,
            charging: true,
            external: true,
            millivolts: 11_100,
            slots: [
                BatterySlot {
                    present: true,
                    percent: 75,
                    charging: true,
                    millivolts: 11_100,
                },
                BatterySlot::default(),
                BatterySlot::default(),
                BatterySlot::default(),
            ],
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
