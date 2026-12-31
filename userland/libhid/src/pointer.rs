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

/// Decoded HID Precision Touchpad (`Usage Page 0x0D`, `Usage 0x05 Touch Pad`) input layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TouchpadLayout {
    pub id: u8,
    pub tip: Field,
    pub x: Field,
    pub y: Field,
    /// Optional second finger tip switch in parallel multi-touch reports.
    pub tip2: Field,
    /// Optional `Contact Count` (`0x0D_0054`) field.
    pub contact_count: Field,
    /// Physical clickpad / left+right buttons (`Usage Page 0x09`).
    pub buttons: Field,
    pub least_x: u32,
    pub most_x: u32,
    pub least_y: u32,
    pub most_y: u32,
}

/// Decoded frame from a HID Touch Pad report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PadFrame {
    /// Active finger count (`0`, `1`, `2`, ...).
    pub fingers: u8,
    /// Primary finger coordinates normalized to `0..=max_x` / `0..=max_y`.
    pub x: i32,
    pub y: i32,
    pub max_x: i32,
    pub max_y: i32,
    /// Physical button bitmask (bit 0 = left/clickpad, bit 1 = right, bit 2 = middle).
    pub buttons: u8,
    /// `true` when the pad exposes only a single clickpad button (bottom-right area = right-click).
    pub single_button: bool,
}

/// All pointer layouts found in a single HID report descriptor.
///
/// Touchpads such as Synaptics USB/I2C HID (`06cb:2239`) commonly advertise both a relative
/// `Mouse` top-level collection (active by default) and an absolute `Touch Pad` collection in
/// the same report descriptor, using different Report IDs. Keeping both lets the driver decode
/// whichever mode the hardware is currently sending.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Layouts {
    pub mouse: Option<Layout>,
    pub touchpad: Option<TouchpadLayout>,
}

impl Layouts {
    pub const fn is_empty(&self) -> bool {
        self.mouse.is_none() && self.touchpad.is_none()
    }

    pub const fn is_touchscreen(&self) -> bool {
        matches!(self.mouse, Some(l) if l.is_touch) && self.touchpad.is_none()
    }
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

/// Usage of mice, tablets that act as a mouse, touchscreens, and precision touchpads.
const POINTER: u32 = 0x1_0001;
const MOUSE: u32 = 0x1_0002;
const DIGITIZER: u32 = 0xD_0001;
const PEN: u32 = 0xD_0002;
const TOUCH_SCREEN: u32 = 0xD_0004;
const TOUCH_PAD: u32 = 0xD_0005;
const FINGER: u32 = 0xD_0022;
const TIP_SWITCH: u32 = 0xD_0042;
const CONTACT_COUNT: u32 = 0xD_0054;
/// Mice have fewer values of one kind.
const MOST_VALUES: u32 = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tlc {
    None,
    Mouse,
    Touchscreen,
    Touchpad,
    Other,
}

/// Reads all pointer and touchpad layouts from a HID report descriptor.
/// Returns `None` if neither a valid mouse/touchscreen nor a valid touchpad collection exists.
pub fn layouts(descriptor: &[u8]) -> Option<Layouts> {
    let mut mouse = Layout::default();
    let mut mouse_btn_id = 0u8;
    let mut touch = Layout {
        is_touch: true,
        ..Layout::default()
    };
    let mut touch_btn_id = 0u8;
    let mut pad = TouchpadLayout::default();
    let mut pad_btn_id = 0u8;
    let mut pad_tip_id = 0u8;

    let mut depth = 0usize;
    let mut tlc = Tlc::None;

    descriptor::read(descriptor, |part| match part {
        Part::Open(usages) => {
            if depth == 0 {
                tlc = if usages.contains(TOUCH_PAD) {
                    Tlc::Touchpad
                } else if usages.contains(TOUCH_SCREEN)
                    || usages.contains(DIGITIZER)
                    || usages.contains(PEN)
                {
                    Tlc::Touchscreen
                } else if usages.contains(MOUSE) || usages.contains(POINTER) {
                    Tlc::Mouse
                } else {
                    Tlc::Other
                };
            } else if tlc == Tlc::None && usages.contains(FINGER) {
                tlc = Tlc::Touchscreen;
            }
            depth += 1;
        }
        Part::Close => {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                tlc = Tlc::None;
            }
        }
        Part::Input(input) if input.is_constant() => {}
        Part::Input(input) => match tlc {
            Tlc::Mouse => {
                for i in 0..input.count.min(MOST_VALUES) {
                    let Some(field) = input.field(i) else { return };
                    if mouse.x.size > 0 && mouse.id != input.id {
                        return;
                    }
                    match input.usages.get(i) {
                        0x9_0001..=0x9_00FF if input.size == 1 && mouse.buttons.size == 0 => {
                            mouse.buttons = Field {
                                at: field.at,
                                size: input.count.min(8) as u8,
                            };
                            mouse_btn_id = input.id;
                        }
                        0x1_0030 if mouse.x.size == 0 => {
                            if mouse.buttons.size > 0 && mouse_btn_id != input.id {
                                mouse.buttons = Field::default();
                            }
                            mouse.x = field;
                            mouse.id = input.id;
                            if !input.is_relative() {
                                mouse.most = input.most;
                                mouse.least_x = input.least;
                            }
                        }
                        0x1_0031 if mouse.y.size == 0 => {
                            mouse.y = field;
                            if !input.is_relative() {
                                mouse.most_y = input.most;
                                mouse.least_y = input.least;
                            }
                        }
                        0x1_0038 if mouse.wheel.size == 0 => mouse.wheel = field,
                        _ => {}
                    }
                }
            }
            Tlc::Touchscreen => {
                for i in 0..input.count.min(MOST_VALUES) {
                    let Some(field) = input.field(i) else { return };
                    if touch.x.size > 0 && touch.id != input.id {
                        return;
                    }
                    match input.usages.get(i) {
                        0x9_0001..=0x9_00FF if input.size == 1 && touch.buttons.size == 0 => {
                            touch.buttons = Field {
                                at: field.at,
                                size: input.count.min(8) as u8,
                            };
                            touch_btn_id = input.id;
                        }
                        TIP_SWITCH if input.size == 1 && touch.buttons.size == 0 => {
                            touch.buttons = Field {
                                at: field.at,
                                size: 1,
                            };
                            touch_btn_id = input.id;
                        }
                        0x1_0030 if touch.x.size == 0 => {
                            if touch.buttons.size > 0 && touch_btn_id != input.id {
                                touch.buttons = Field::default();
                            }
                            touch.x = field;
                            touch.id = input.id;
                            if !input.is_relative() {
                                touch.most = input.most;
                                touch.least_x = input.least;
                            }
                        }
                        0x1_0031 if touch.y.size == 0 => {
                            touch.y = field;
                            if !input.is_relative() {
                                touch.most_y = input.most;
                                touch.least_y = input.least;
                            }
                        }
                        _ => {}
                    }
                }
            }
            Tlc::Touchpad => {
                for i in 0..input.count.min(MOST_VALUES) {
                    let Some(field) = input.field(i) else { return };
                    if pad.x.size > 0 && pad.id != input.id {
                        return;
                    }
                    match input.usages.get(i) {
                        TIP_SWITCH if input.size == 1 => {
                            if pad.tip.size == 0 {
                                pad.tip = field;
                                pad_tip_id = input.id;
                            } else if pad.tip2.size == 0 && pad_tip_id == input.id {
                                pad.tip2 = field;
                            }
                        }
                        0x1_0030 if pad.x.size == 0 && !input.is_relative() => {
                            if pad.tip.size > 0 && pad_tip_id != input.id {
                                pad.tip = Field::default();
                                pad.tip2 = Field::default();
                            }
                            if pad.buttons.size > 0 && pad_btn_id != input.id {
                                pad.buttons = Field::default();
                            }
                            pad.x = field;
                            pad.id = input.id;
                            pad.least_x = input.least;
                            pad.most_x = input.most;
                        }
                        0x1_0031 if pad.y.size == 0 && !input.is_relative() => {
                            pad.y = field;
                            pad.least_y = input.least;
                            pad.most_y = input.most;
                        }
                        CONTACT_COUNT if pad.contact_count.size == 0 => {
                            pad.contact_count = field;
                        }
                        0x9_0001..=0x9_00FF if input.size == 1 && pad.buttons.size == 0 => {
                            pad.buttons = Field {
                                at: field.at,
                                size: input.count.min(8) as u8,
                            };
                            pad_btn_id = input.id;
                        }
                        _ => {}
                    }
                }
            }
            Tlc::None | Tlc::Other => {}
        },
    })?;

    let valid_mouse = (mouse.x.size > 0 && mouse.y.size > 0).then_some(mouse);
    let valid_touch = (touch.x.size > 0 && touch.y.size > 0 && touch.most > 0).then_some(touch);
    let valid_pad =
        (pad.x.size > 0 && pad.y.size > 0 && pad.most_x > 0 && pad.most_y > 0).then_some(pad);

    let out = Layouts {
        mouse: valid_mouse.or(valid_touch),
        touchpad: valid_pad,
    };
    (!out.is_empty()).then_some(out)
}

/// Reads a single mouse/touchscreen report layout. `None` if none is present.
pub fn layout(descriptor: &[u8]) -> Option<Layout> {
    layouts(descriptor)?.mouse
}

impl TouchpadLayout {
    /// Decodes a HID Touch Pad report. Returns `None` for reports with another Report ID.
    pub fn read(&self, report: &[u8]) -> Option<PadFrame> {
        let report = after_number(report, self.id)?;
        let tip1 = if self.tip.size > 0 {
            self.tip.read(report) != 0
        } else {
            false
        };
        let tip2 = if self.tip2.size > 0 {
            self.tip2.read(report) != 0
        } else {
            false
        };
        let count = if self.contact_count.size > 0 {
            self.contact_count.read(report) as u8
        } else {
            u8::from(tip1) + u8::from(tip2)
        };
        let fingers = if tip1 {
            count.max(1 + u8::from(tip2))
        } else if tip2 {
            count.max(1)
        } else {
            0
        };
        let span_x = self.most_x.saturating_sub(self.least_x).max(1);
        let span_y = self.most_y.saturating_sub(self.least_y).max(1);
        let x = self.x.read(report).saturating_sub(self.least_x).min(span_x) as i32;
        let y = self.y.read(report).saturating_sub(self.least_y).min(span_y) as i32;
        let buttons = if self.buttons.size > 0 {
            (self.buttons.read(report) & 0b111) as u8
        } else {
            0
        };
        Some(PadFrame {
            fingers,
            x,
            y,
            max_x: span_x as i32,
            max_y: span_y as i32,
            buttons,
            single_button: self.buttons.size == 1,
        })
    }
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

    /// Dual-collection Synaptics USB HID TouchPad (Touch Pad TLC Report ID 4 with interleaved
    /// Feature Report ID 5 + Mouse TLC Report ID 1). Both collections must decode cleanly.
    #[test]
    fn reads_dual_collection_hid_touchpad_and_mouse() {
        let descriptor = [
            // TLC 1: Touch Pad (Usage Page 0x0D, Usage 0x05)
            0x05, 0x0D, // Usage Page (Digitizers)
            0x09, 0x05, // Usage (Touch Pad)
            0xA1, 0x01, // Collection (Application)
            0x85, 0x04, //   Report ID (4)
            0x09, 0x22, //   Usage (Finger)
            0xA1, 0x02, //   Collection (Logical)
            0x09, 0x42, //     Usage (Tip Switch)
            0x15, 0x00, //     Logical Min (0)
            0x25, 0x01, //     Logical Max (1)
            0x75, 0x01, //     Report Size (1)
            0x95, 0x01, //     Report Count (1)
            0x81, 0x02, //     Input (Data, Var, Abs)
            0x95, 0x07, //     Report Count (7) padding
            0x81, 0x03, //     Input (Const)
            0x05, 0x01, //     Usage Page (Generic Desktop)
            0x09, 0x30, //     Usage (X)
            0x26, 0xB0, 0x04, // Logical Max (1200)
            0x75, 0x10, //     Report Size (16)
            0x95, 0x01, //     Report Count (1)
            0x81, 0x02, //     Input (Data, Var, Abs)
            0x09, 0x31, //     Usage (Y)
            0x26, 0x20, 0x03, // Logical Max (800)
            0x81, 0x02, //     Input (Data, Var, Abs)
            0xC0, //   End Collection (Finger)
            // Interleaved Feature report on Report ID 5 (must not reset Report ID 4 bit offset!)
            0x85, 0x05, //   Report ID (5)
            0x05, 0x0D, //   Usage Page (Digitizers)
            0x09, 0x55, //   Usage (Contact Count Maximum)
            0x75, 0x08, 0x95, 0x01, 0xB1, 0x02, // Feature
            // Back to Report ID 4: Contact Count + Clickpad Button 1
            0x85, 0x04, //   Report ID (4)
            0x09, 0x54, //   Usage (Contact Count)
            0x75, 0x08, 0x95, 0x01, 0x81, 0x02, // Input (8 bits at bit 40)
            0x05, 0x09, //   Usage Page (Button)
            0x09, 0x01, //   Usage (Button 1)
            0x75, 0x01, 0x95, 0x01, 0x81, 0x02, // Input (1 bit at bit 48)
            0x95, 0x07, 0x81, 0x03, // padding
            0xC0, // End Collection (Touch Pad)
            // TLC 2: Mouse (Usage Page 0x01, Usage 0x02, Report ID 1)
            0x05, 0x01, // Usage Page (Generic Desktop)
            0x09, 0x02, // Usage (Mouse)
            0xA1, 0x01, // Collection (Application)
            0x85, 0x01, //   Report ID (1)
            0x09, 0x01, //   Usage (Pointer)
            0xA1, 0x00, //   Collection (Physical)
            0x05, 0x09, 0x19, 0x01, 0x29, 0x03, 0x15, 0x00, 0x25, 0x01, 0x95, 0x03, 0x75, 0x01,
            0x81, 0x02, 0x95, 0x01, 0x75, 0x05, 0x81, 0x01, 0x05, 0x01, 0x09, 0x30, 0x09, 0x31,
            0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x02, 0x81, 0x06, 0xC0, 0xC0,
        ];
        let found = layouts(&descriptor).unwrap();
        let mouse = found.mouse.unwrap();
        assert!(!mouse.is_touch);
        assert_eq!(mouse.id, 1);
        assert_eq!(mouse.most, 0);
        let moved = mouse.read(&[1, 0x01, 5, 0xFE]).unwrap();
        assert_eq!(
            (moved.buttons, moved.x, moved.y, moved.absolute),
            (1, 5, -2, false)
        );

        let pad = found.touchpad.unwrap();
        assert_eq!(pad.id, 4);
        assert_eq!((pad.most_x, pad.most_y), (1200, 800));
        // Report ID 4: tip=1, x=600 (0x0258), y=400 (0x0190), contact_count=2, button=1.
        let frame = pad
            .read(&[4, 0x01, 0x58, 0x02, 0x90, 0x01, 2, 0x01])
            .unwrap();
        assert_eq!(
            frame,
            PadFrame {
                fingers: 2,
                x: 600,
                y: 400,
                max_x: 1200,
                max_y: 800,
                buttons: 1,
                single_button: true,
            }
        );
        assert_eq!(pad.read(&[1, 0, 5, 5]), None);
    }

    #[test]
    fn ignores_sensor_hub_collection() {
        let sensor = [
            0x05, 0x20, // Usage Page (Sensors)
            0x09, 0x01, // Usage (Sensor)
            0xA1, 0x01, // Collection (Application)
            0x05, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F, 0x75, 0x08, 0x95, 0x02,
            0x81, 0x06, 0xC0,
        ];
        assert!(layouts(&sensor).is_none());
    }
}
