//! Where buttons, movement and the wheel are in the reports of a mouse, read from its HID report
//! descriptor. Many wireless mice send a report number first and 12- or 16-bit movements, even
//! when they are asked for the simple boot reports. Tablets, also the one of QEMU, send positions.

use delta_abi::POINTER_ABS_MAX;

use crate::descriptor::{self, Part};
use crate::{Field, after_number};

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
/// Mice have fewer values of one kind.
const MOST_VALUES: u32 = 64;

/// Reads a report descriptor. `None` if it has no movement to the side and down.
pub fn layout(descriptor: &[u8]) -> Option<Layout> {
    let mut layout = Layout::default();
    let mut mouse = false;
    descriptor::read(descriptor, |part| {
        let input = match part {
            Part::Input(input) if !input.is_constant() => input,
            Part::Input(_) => return,
            Part::Group(usages) => {
                mouse |= usages.contains(MOUSE);
                return;
            }
        };
        for i in 0..input.count.min(MOST_VALUES) {
            let Some(field) = input.field(i) else { return };
            let is_ours = layout.x.size == 0 || layout.id == input.id;
            if !is_ours {
                return;
            }
            match input.usages.get(i) {
                0x9_0001..=0x9_00FF if input.size == 1 && layout.buttons.size == 0 => {
                    layout.buttons = Field {
                        at: field.at,
                        size: input.count.min(8) as u8,
                    };
                }
                0x1_0030 if layout.x.size == 0 => {
                    layout.x = field;
                    layout.id = input.id;
                    layout.most = if input.is_relative() { 0 } else { input.most };
                }
                0x1_0031 if layout.y.size == 0 => layout.y = field,
                0x1_0038 if layout.wheel.size == 0 => layout.wheel = field,
                _ => {}
            }
        }
    })?;
    // Sticks of game controllers also have positions.
    let usable = layout.most == 0 || mouse;
    (usable && layout.x.size > 0 && layout.y.size > 0).then_some(layout)
}

impl Layout {
    /// `None` for other reports.
    pub fn read(&self, report: &[u8]) -> Option<Moved> {
        let report = after_number(report, self.id)?;
        let bits = |field: Field| field.read(report);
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
pub(crate) mod tests {
    use super::*;

    /// A 2.4 GHz mouse: report 1, 5 buttons, 16-bit x and y, wheel.
    pub const WIRELESS: [u8; 52] = [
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
