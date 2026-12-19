//! Where buttons, movement and the wheel are in the reports of a mouse, read from its HID report
//! descriptor. Many wireless mice send a report number first and 12- or 16-bit movements, even
//! when they are asked for the simple boot reports. Tablets, also the one of QEMU, send positions.

use libdelta::delta_abi::POINTER_ABS_MAX;

/// Bits of one value in a report, after the report number.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Field {
    pub at: u16,
    /// Bits of the value, or the number of buttons. `0` = missing.
    pub size: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    /// Report number, `0` if the reports have none.
    pub id: u8,
    pub buttons: Field,
    pub x: Field,
    pub y: Field,
    pub wheel: Field,
    /// Largest position if x and y are positions, `0` if they are movements.
    pub most: u32,
}

/// What [`Layout::read`] finds in a report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    pub buttons: u8,
    /// Movement to the right and down, or the position from 0 to `POINTER_ABS_MAX`.
    pub x: i16,
    pub y: i16,
    pub wheel: i8,
    pub absolute: bool,
}

/// The boot report: buttons, then 8 bits each for x, y and the wheel.
pub const BOOT: Layout = Layout {
    id: 0,
    buttons: Field { at: 0, size: 3 },
    x: Field { at: 8, size: 8 },
    y: Field { at: 16, size: 8 },
    wheel: Field { at: 24, size: 8 },
    most: 0,
};

/// Usage of mice, and of tablets that act as a mouse.
const MOUSE: u32 = 0x1_0002;

const MAX_USAGES: usize = 16;

/// Reads a report descriptor. `None` if it has no movement to the side and down.
pub fn layout(descriptor: &[u8]) -> Option<Layout> {
    let mut layout = Layout::default();
    let mut largest = 0;
    let mut mouse = false;
    let (mut page, mut size, mut count, mut id) = (0u32, 0u32, 0u32, 0u8);
    let mut usages = [0u32; MAX_USAGES];
    let mut used = 0;
    let (mut minimum, mut maximum) = (None, None);
    let mut offset = 0u32;
    let mut rest = descriptor;
    while let [prefix, after @ ..] = rest {
        if *prefix == 0xFE {
            // Long item: its size, its tag, then the data.
            let length = usize::from(*after.first()?);
            rest = after.get(2 + length..)?;
            continue;
        }
        let length = [0, 1, 2, 4][usize::from(prefix & 3)];
        let data = after.get(..length)?;
        rest = &after[length..];
        let value = data
            .iter()
            .rev()
            .fold(0u32, |all, byte| all << 8 | u32::from(*byte));
        // With 4 bytes, a usage names its page itself.
        let usage = if length == 4 {
            value
        } else {
            page << 16 | value
        };
        match (prefix >> 2 & 3, prefix >> 4) {
            // Main items: input, output, feature. Only inputs take room in our reports.
            (0, 8) => {
                for i in 0..count {
                    let usage = match (used, minimum) {
                        (0, Some(first)) if maximum.is_none_or(|last| first + i <= last) => {
                            first + i
                        }
                        (0, _) => 0,
                        _ => usages[(i as usize).min(used - 1)],
                    };
                    let constant = value & 1 != 0;
                    let field = Field {
                        at: (offset + i * size).try_into().ok()?,
                        size: size.try_into().ok()?,
                    };
                    let is_ours = layout.x.size == 0 || layout.id == id;
                    if constant || !is_ours {
                        continue;
                    }
                    match usage {
                        0x9_0001..=0x9_00FF if size == 1 && layout.buttons.size == 0 => {
                            layout.buttons = Field {
                                at: field.at,
                                size: count.min(8) as u8,
                            };
                        }
                        0x1_0030 if layout.x.size == 0 => {
                            layout.x = field;
                            layout.id = id;
                            const RELATIVE: u32 = 1 << 2;
                            layout.most = if value & RELATIVE == 0 { largest } else { 0 };
                        }
                        0x1_0031 if layout.y.size == 0 => layout.y = field,
                        0x1_0038 if layout.wheel.size == 0 => layout.wheel = field,
                        _ => {}
                    }
                }
                offset += size * count;
                (used, minimum, maximum) = (0, None, None);
            }
            (0, _) => {
                mouse |= usages[..used].contains(&MOUSE);
                (used, minimum, maximum) = (0, None, None);
            }
            // Global items.
            (1, 0) => page = value,
            (1, 2) => largest = value,
            (1, 7) => size = value,
            (1, 8) => {
                id = value as u8;
                offset = 0;
            }
            (1, 9) => count = value,
            // Local items.
            (2, 0) if used < MAX_USAGES => {
                usages[used] = usage;
                used += 1;
            }
            (2, 1) => minimum = Some(usage),
            (2, 2) => maximum = Some(usage),
            _ => {}
        }
    }
    // Sticks of game controllers also have positions.
    let usable = layout.most == 0 || mouse;
    (usable && layout.x.size > 0 && layout.y.size > 0).then_some(layout)
}

impl Layout {
    /// `None` for other reports.
    pub fn read(&self, report: &[u8]) -> Option<Moved> {
        let report = match self.id {
            0 => report,
            id => report.strip_prefix(&[id])?,
        };
        let bits = |field: Field| -> u32 {
            (0..u16::from(field.size.min(32))).fold(0, |all, bit| {
                let at = field.at + bit;
                let byte = report.get(usize::from(at / 8)).copied().unwrap_or(0);
                all | u32::from(byte >> (at % 8) & 1) << bit
            })
        };
        let signed = |field: Field| -> i32 {
            match field.size {
                0 => 0,
                size => {
                    let shift = 32 - u32::from(size.min(32));
                    ((bits(field) << shift) as i32) >> shift
                }
            }
        };
        let clamp = |value: i32, limit: i32| value.clamp(-limit, limit - 1);
        let way = |field: Field| -> i16 {
            match u64::from(self.most) {
                0 => clamp(signed(field), 1 << 15) as i16,
                most => (u64::from(bits(field)).min(most) * POINTER_ABS_MAX as u64 / most) as i16,
            }
        };
        Some(Moved {
            buttons: bits(self.buttons) as u8,
            x: way(self.x),
            y: way(self.y),
            wheel: clamp(signed(self.wheel), 1 << 7) as i8,
            absolute: self.most > 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2.4 GHz mouse: report 1, 5 buttons, 16-bit x and y, wheel.
    const WIRELESS: [u8; 52] = [
        0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x85, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19,
        0x01, 0x29, 0x05, 0x15, 0x00, 0x25, 0x01, 0x95, 0x05, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01,
        0x75, 0x03, 0x81, 0x01, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x75, 0x10, 0x95, 0x02, 0x81,
        0x06, 0x09, 0x38, 0x75, 0x08, 0x95, 0x01,
    ];

    #[test]
    fn reads_a_wireless_mouse() {
        let mut descriptor = WIRELESS.to_vec();
        descriptor.extend([0x81, 0x06, 0xC0, 0xC0]);
        let layout = layout(&descriptor).unwrap();
        assert_eq!(layout.id, 1);
        assert_eq!(layout.buttons, Field { at: 0, size: 5 });
        assert_eq!(layout.x, Field { at: 8, size: 16 });
        assert_eq!(layout.y, Field { at: 24, size: 16 });
        assert_eq!(layout.wheel, Field { at: 40, size: 8 });
        // Left button, 3 to the right, 2 up, wheel down.
        let report = [1, 1, 3, 0, 0xFE, 0xFF, 0xFF];
        let moved = Moved {
            buttons: 1,
            x: 3,
            y: -2,
            wheel: -1,
            absolute: false,
        };
        assert_eq!(layout.read(&report), Some(moved));
        assert_eq!(layout.read(&[2, 1, 3]), None, "another report number");
    }

    /// 3 buttons, 16-bit positions up to 0x7FFF, wheel, as the tablet of QEMU describes itself.
    #[test]
    fn reads_a_tablet() {
        let mut descriptor = [
            0x05, 0x01, 0x09, 0x02, 0xA1, 0x01, 0x09, 0x01, 0xA1, 0x00, 0x05, 0x09, 0x19, 0x01,
            0x29, 0x03, 0x15, 0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01, 0x81, 0x02, 0x95, 0x01,
            0x75, 0x05, 0x81, 0x01, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x00, 0x26, 0xFF,
            0x7F, 0x35, 0x00, 0x46, 0xFF, 0x7F, 0x75, 0x10, 0x95, 0x02, 0x81, 0x02, 0x05, 0x01,
            0x09, 0x38, 0x15, 0x81, 0x25, 0x7F, 0x35, 0x00, 0x45, 0x00, 0x75, 0x08, 0x95, 0x01,
            0x81, 0x06, 0xC0, 0xC0,
        ];
        let tablet = layout(&descriptor).unwrap();
        assert_eq!(tablet.most, 0x7FFF);
        let moved = tablet.read(&[2, 0xFF, 0x7F, 0x00, 0x40, 1]).unwrap();
        assert_eq!((moved.x, moved.y), (0x7FFF, 0x4000));
        assert_eq!((moved.buttons, moved.wheel, moved.absolute), (2, 1, true));
        // The same as a joystick.
        descriptor[3] = 0x04;
        assert_eq!(layout(&descriptor), None);
    }

    #[test]
    fn reads_boot_reports() {
        let moved = BOOT.read(&[2, 0xFF, 5, 1]).unwrap();
        assert_eq!(
            (moved.buttons, moved.x, moved.y, moved.wheel),
            (2, -1, 5, 1)
        );
    }
}
