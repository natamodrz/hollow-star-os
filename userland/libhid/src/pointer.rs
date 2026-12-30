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
    /// Largest X position if x and y are positions, `0` if they are movements.
    pub most: u32,
    /// Largest Y position when different from `most` (common on 16:9 touchscreens).
    pub most_y: u32,
    /// Smallest X and Y logical values (non-zero on some digitizers).
    pub least_x: u32,
    pub least_y: u32,
    /// `true` for HID Digitizers / Touchscreens (Usage Page `0x0D`).
    pub is_touch: bool,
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
    pub is_touch: bool,
}

/// The boot report: buttons, then 8 bits each for x, y and the wheel.
pub const BOOT: Layout = Layout {
    id: 0,
    buttons: Field { at: 0, size: 3 },
    x: Field { at: 8, size: 8 },
    y: Field { at: 16, size: 8 },
    wheel: Field { at: 24, size: 8 },
    most: 0,
    most_y: 0,
    least_x: 0,
    least_y: 0,
    is_touch: false,
};

/// Usage of mice, tablets that act as a mouse, and USB HID touchscreens / digitizers.
const MOUSE: u32 = 0x1_0002;
const DIGITIZER: u32 = 0xD_0001;
const PEN: u32 = 0xD_0002;
const TOUCH_SCREEN: u32 = 0xD_0004;
const FINGER: u32 = 0xD_0022;
const TIP_SWITCH: u32 = 0xD_0042;
/// Mice have fewer values of one kind.
const MOST_VALUES: u32 = 64;

/// Reads a report descriptor. `None` if it has no movement to the side and down.
pub fn layout(descriptor: &[u8]) -> Option<Layout> {
    let mut layout = Layout::default();
    let mut pointer_device = false;
    let mut btn_id = 0u8;
    descriptor::read(descriptor, |part| {
        let input = match part {
            Part::Input(input) if !input.is_constant() => input,
            Part::Input(_) => return,
            Part::Group(usages) => {
                let digitizer = usages.contains(DIGITIZER)
                    || usages.contains(PEN)
                    || usages.contains(TOUCH_SCREEN)
                    || usages.contains(FINGER);
                layout.is_touch |= digitizer;
                pointer_device |= usages.contains(MOUSE) || digitizer;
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
                    btn_id = input.id;
                }
                TIP_SWITCH if input.size == 1 && layout.buttons.size == 0 => {
                    layout.buttons = Field {
                        at: field.at,
                        size: 1,
                    };
                    layout.is_touch = true;
                    btn_id = input.id;
                }
                0x1_0030 if layout.x.size == 0 => {
                    if layout.buttons.size > 0 && btn_id != input.id {
                        layout.buttons = Field::default();
                    }
                    layout.x = field;
                    layout.id = input.id;
                    if !input.is_relative() {
                        layout.most = input.most;
                        layout.least_x = input.least;
                    }
                }
                0x1_0031 if layout.y.size == 0 => {
                    layout.y = field;
                    if !input.is_relative() {
                        layout.most_y = input.most;
                        layout.least_y = input.least;
                    }
                }
                0x1_0038 if layout.wheel.size == 0 => layout.wheel = field,
                _ => {}
            }
        }
    })?;
    // Sticks of game controllers also have positions.
    let usable = layout.most == 0 || pointer_device;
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
        let way = |field: Field, least: u32, most: u32| -> i16 {
            let max = if most > 0 { most } else { self.most };
            match u64::from(max) {
                0 => clamp(signed(field), 1 << 15) as i16,
                most => {
                    let span = most.saturating_sub(u64::from(least)).max(1);
                    let pos = u64::from(bits(field))
                        .saturating_sub(u64::from(least))
                        .min(span);
                    (pos * POINTER_ABS_MAX as u64 / span) as i16
                }
            }
        };
        Some(Moved {
            buttons: bits(self.buttons) as u8,
            x: way(self.x, self.least_x, self.most),
            y: way(self.y, self.least_y, self.most_y),
            wheel: clamp(signed(self.wheel), 1 << 7) as i8,
            absolute: self.most > 0,
            is_touch: self.is_touch,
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
            is_touch: false,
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

    /// USB HID touchscreen (Usage Page 0x0D Digitizers, Touch Screen, Finger, Tip Switch,
    /// X 0..=1366, Y 0..=768 with independent logical maxima).
    #[test]
    fn reads_a_touchscreen() {
        let descriptor = [
            0x05, 0x0D, // Usage Page (Digitizers)
            0x09, 0x04, // Usage (Touch Screen)
            0xA1, 0x01, // Collection (Application)
            0x85, 0x01, //   Report ID (1)
            0x09, 0x22, //   Usage (Finger)
            0xA1, 0x02, //   Collection (Logical)
            0x09, 0x42, //     Usage (Tip Switch)
            0x15, 0x00, //     Logical Minimum (0)
            0x25, 0x01, //     Logical Maximum (1)
            0x75, 0x01, //     Report Size (1)
            0x95, 0x01, //     Report Count (1)
            0x81, 0x02, //     Input (Data, Var, Abs)
            0x95, 0x07, //     Report Count (7) padding
            0x81, 0x03, //     Input (Const, Var, Abs)
            0x05, 0x01, //     Usage Page (Generic Desktop)
            0x09, 0x30, //     Usage (X)
            0x15, 0x00, //     Logical Minimum (0)
            0x26, 0x56, 0x05, // Logical Maximum (1366)
            0x75, 0x10, //     Report Size (16)
            0x95, 0x01, //     Report Count (1)
            0x81, 0x02, //     Input (Data, Var, Abs)
            0x09, 0x31, //     Usage (Y)
            0x26, 0x00, 0x03, // Logical Maximum (768)
            0x81, 0x02, //     Input (Data, Var, Abs)
            0xC0, //   End Collection
            0xC0, // End Collection
        ];
        let touch = layout(&descriptor).unwrap();
        assert!(touch.is_touch);
        assert_eq!(touch.id, 1);
        assert_eq!(touch.most, 1366);
        assert_eq!(touch.most_y, 768);
        // Touch down at exact center (683, 384).
        let report = [1, 0x01, 0xAB, 0x02, 0x80, 0x01];
        let moved = touch.read(&report).unwrap();
        assert_eq!(moved.buttons, 1);
        assert!(moved.absolute);
        let max = POINTER_ABS_MAX as i16;
        assert!((moved.x - max / 2).abs() <= 1);
        assert!((moved.y - max / 2).abs() <= 1);
        // Touch up at bottom-right (1366, 768).
        let up = touch.read(&[1, 0x00, 0x56, 0x05, 0x00, 0x03]).unwrap();
        assert_eq!((up.buttons, up.x, up.y), (0, max, max));
    }
}
