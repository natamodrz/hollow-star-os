//! Microsoft I2C-HID 1.0 protocol helpers (descriptor parsing, commands, input report framing).
//!
//! Used by `drv-usb` on laptops/2-in-1s whose touchscreen or touchpad sits on an Intel LPSS I2C bus.

/// Expected length of an I2C-HID 1.0 descriptor (`wHIDDescLength`).
pub const HID_DESC_LEN: usize = 30;
/// I2C-HID 1.0 version (`bcdVersion`).
pub const HID_VERSION: u16 = 0x0100;

/// Parsed 30-byte I2C-HID descriptor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HidDescriptor {
    pub report_desc_len: u16,
    pub report_desc_reg: u16,
    pub input_reg: u16,
    pub max_input_len: u16,
    pub output_reg: u16,
    pub max_output_len: u16,
    pub command_reg: u16,
    pub data_reg: u16,
    pub vendor_id: u16,
    pub product_id: u16,
    pub version_id: u16,
}

impl HidDescriptor {
    /// Parses a 30-byte I2C-HID 1.0 descriptor. Returns `None` if the header or lengths are invalid.
    pub fn parse(bytes: &[u8; HID_DESC_LEN]) -> Option<Self> {
        let u16_at = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        let desc_len = u16_at(0);
        let bcd_version = u16_at(2);
        let report_desc_len = u16_at(4);
        let max_input_len = u16_at(10);
        if usize::from(desc_len) != HID_DESC_LEN
            || bcd_version != HID_VERSION
            || report_desc_len == 0
            || report_desc_len > 1024
            || !(4..=128).contains(&max_input_len)
        {
            return None;
        }
        Some(Self {
            report_desc_len,
            report_desc_reg: u16_at(6),
            input_reg: u16_at(8),
            max_input_len,
            output_reg: u16_at(12),
            max_output_len: u16_at(14),
            command_reg: u16_at(16),
            data_reg: u16_at(18),
            vendor_id: u16_at(20),
            product_id: u16_at(22),
            version_id: u16_at(24),
        })
    }

    /// 4-byte `SET_POWER` write payload (`[cmd_reg_lo, cmd_reg_hi, power_state, opcode = 0x08]`).
    pub fn set_power_cmd(&self, sleep: bool) -> [u8; 4] {
        let [lo, hi] = self.command_reg.to_le_bytes();
        [lo, hi, u8::from(sleep), 0x08]
    }

    /// 4-byte `RESET` write payload (`[cmd_reg_lo, cmd_reg_hi, 0x00, opcode = 0x01]`).
    pub fn reset_cmd(&self) -> [u8; 4] {
        let [lo, hi] = self.command_reg.to_le_bytes();
        [lo, hi, 0x00, 0x01]
    }
}

/// Extracts the HID report payload from a length-prefixed I2C-HID input frame.
/// Returns `None` for idle/reset frames (`len == 0`, `len == 0xFFFF`, or invalid length).
pub fn input_report(raw: &[u8]) -> Option<&[u8]> {
    if raw.len() < 3 {
        return None;
    }
    let total = usize::from(u16::from_le_bytes([raw[0], raw[1]]));
    if total <= 2 || total == 0xFFFF || total > raw.len() {
        return None;
    }
    Some(&raw[2..total])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_i2c_hid_descriptor_and_commands() {
        let mut raw = [0u8; HID_DESC_LEN];
        raw[0..2].copy_from_slice(&30u16.to_le_bytes());
        raw[2..4].copy_from_slice(&0x0100u16.to_le_bytes());
        raw[4..6].copy_from_slice(&128u16.to_le_bytes());
        raw[6..8].copy_from_slice(&0x0002u16.to_le_bytes());
        raw[8..10].copy_from_slice(&0x0003u16.to_le_bytes());
        raw[10..12].copy_from_slice(&64u16.to_le_bytes());
        raw[16..18].copy_from_slice(&0x0005u16.to_le_bytes());
        raw[18..20].copy_from_slice(&0x0006u16.to_le_bytes());
        raw[20..22].copy_from_slice(&0x04F3u16.to_le_bytes()); // ELAN
        raw[22..24].copy_from_slice(&0x2010u16.to_le_bytes());

        let desc = HidDescriptor::parse(&raw).unwrap();
        assert_eq!(desc.report_desc_len, 128);
        assert_eq!(desc.report_desc_reg, 0x0002);
        assert_eq!(desc.input_reg, 0x0003);
        assert_eq!(desc.vendor_id, 0x04F3);
        assert_eq!(desc.set_power_cmd(false), [0x05, 0x00, 0x00, 0x08]);
        assert_eq!(desc.reset_cmd(), [0x05, 0x00, 0x00, 0x01]);

        assert_eq!(input_report(&[0, 0, 1, 2]), None);
        assert_eq!(input_report(&[0xFF, 0xFF, 1, 2]), None);
        assert_eq!(
            input_report(&[6, 0, 1, 0x01, 0x50, 0x02, 0]),
            Some(&[1, 0x01, 0x50, 0x02][..])
        );
    }
}
