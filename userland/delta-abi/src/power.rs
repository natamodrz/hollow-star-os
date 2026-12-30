//! UPS / battery fuel-gauge ABI (`svc.power`, served by `drv-power`) and register decoders.
//!
//! `drv-power` probes the HAT I2C bus for common UPS fuel gauges at boot. Clients send
//! `MSG_POWER_STATUS` with an empty [`PowerStatusPacket`] and get the current state back.
//! `present == 0` means no gauge answered: the Topbar hides its battery icon.

/// Request / reply: current battery state ([`PowerStatusPacket`]).
pub const MSG_POWER_STATUS: u64 = 0x801;
/// Standard only: part of the ACPI code of the BIOS from [`PowerCodePacket::offset`] on, for the
/// automatic tests. An empty part means the end.
pub const MSG_POWER_CODE: u64 = 0x880;
/// Standard only: the brightness of the built-in screen. Request and reply: [`BrightnessPacket`].
/// The driver also sends it to `svc.desktop` after every change.
pub const MSG_POWER_BRIGHTNESS: u64 = 0x881;
/// Standard only: individual status of up to [`MAX_BATTERIES`] ACPI batteries (for dual-battery
/// and hot-plug detachable laptops). Reply: [`PowerBatteriesPacket`].
pub const MSG_POWER_BATTERIES: u64 = 0x882;
/// Reply tag from `drv-power`.
pub const MSG_POWER_ACK: u64 = 0x8FF;

/// Maximum individual batteries reported in [`PowerBatteriesPacket`].
pub const MAX_BATTERIES: usize = 4;

/// [`PowerStatusPacket::flags`]: the battery is charging.
pub const POWER_FLAG_CHARGING: u8 = 1 << 0;
/// [`PowerStatusPacket::flags`]: external power (USB / mains) is connected.
pub const POWER_FLAG_EXTERNAL: u8 = 1 << 1;

/// Fuel gauge families recognised by `drv-power` ([`PowerStatusPacket::gauge`]).
pub mod gauge {
    pub const NONE: u8 = 0;
    /// Maxim MAX17040/17043/17048 @ `0x36` (Geekworm X7xx, UPS-Lite, many UPS HATs).
    pub const MAX1704X: u8 = 1;
    /// TI BQ27441 @ `0x55` (LiPo "babysitter" boards).
    pub const BQ27441: u8 = 2;
    /// CellWise CW2015 @ `0x62`.
    pub const CW2015: u8 = 3;
    /// PiSugar 3 @ `0x57`.
    pub const PISUGAR3: u8 = 4;
    /// TI INA219 power monitor @ `0x40..=0x45` (Waveshare UPS HATs): percent from voltage.
    pub const INA219: u8 = 5;
}

/// Human-readable gauge name for diagnostics.
pub fn gauge_name(g: u8) -> &'static str {
    match g {
        gauge::MAX1704X => "MAX1704x",
        gauge::BQ27441 => "BQ27441",
        gauge::CW2015 => "CW2015",
        gauge::PISUGAR3 => "PiSugar 3",
        gauge::INA219 => "INA219",
        _ => "-",
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerStatusPacket {
    /// `1` when a fuel gauge answered on the I2C bus.
    pub present: u8,
    /// [`gauge`] family.
    pub gauge: u8,
    /// State of charge `0..=100`.
    pub percent: u8,
    /// `POWER_FLAG_*`.
    pub flags: u8,
    /// Battery / pack voltage in mV (`0` = unknown).
    pub millivolts: u16,
    /// 7-bit I2C address of the gauge.
    pub i2c_addr: u8,
    pub _pad: u8,
}

/// Request and reply of [`MSG_POWER_CODE`].
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PowerCodePacket {
    pub offset: u32,
    pub len: u32,
    pub bytes: [u8; 80],
}

impl PowerCodePacket {
    pub const fn at(offset: u32) -> Self {
        Self {
            offset,
            len: 0,
            bytes: [0; 80],
        }
    }
}

const _: () = assert!(core::mem::size_of::<PowerCodePacket>() <= crate::IPC_MAX_DATA);

/// [`BrightnessPacket::change`]: nothing changes.
pub const BRIGHTNESS_ASK: u8 = 0;
/// [`BrightnessPacket::change`]: the next darker level.
pub const BRIGHTNESS_DOWN: u8 = 1;
/// [`BrightnessPacket::change`]: the next brighter level.
pub const BRIGHTNESS_UP: u8 = 2;
/// [`BrightnessPacket::change`]: the nearest level to [`BrightnessPacket::percent`].
pub const BRIGHTNESS_SET: u8 = 3;

/// Request, reply and message of [`MSG_POWER_BRIGHTNESS`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BrightnessPacket {
    /// `BRIGHTNESS_*`, only in requests.
    pub change: u8,
    /// `1..=100`. In replies, `0` means that the brightness of this screen cannot be changed.
    pub percent: u8,
    pub _pad: [u8; 2],
}

const _: () = assert!(core::mem::size_of::<BrightnessPacket>() == 4);

/// Status of one battery inside [`PowerBatteriesPacket`].
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BatteryEntry {
    pub present: u8,
    pub percent: u8,
    /// `POWER_FLAG_*`.
    pub flags: u8,
    pub _pad: u8,
    pub millivolts: u16,
    pub _pad2: u16,
}

/// Reply of [`MSG_POWER_BATTERIES`] (Standard only).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PowerBatteriesPacket {
    /// Number of batteries currently present (`0..=4`).
    pub count: u8,
    /// `1` if external power (AC / USB-C) is connected.
    pub external: u8,
    pub _pad: [u8; 2],
    pub entries: [BatteryEntry; MAX_BATTERIES],
}

const _: () = assert!(core::mem::size_of::<PowerBatteriesPacket>() <= crate::IPC_MAX_DATA);

/// MAX1704x `SOC` register (`0x04`, big-endian): high byte = whole percent.
pub fn max1704x_percent(soc: u16) -> u8 {
    ((soc >> 8) as u8).min(100)
}

/// CW2015 `SOC` register (`0x04`, big-endian): high byte = whole percent.
pub fn cw2015_percent(soc: u16) -> u8 {
    ((soc >> 8) as u8).min(100)
}

/// CW2015 `VCELL` register (`0x02`, big-endian, 14 bits of 305 uV).
pub fn cw2015_millivolts(vcell: u16) -> u16 {
    ((u32::from(vcell & 0x3FFF) * 305) / 1000) as u16
}

/// INA219 bus-voltage register (`0x02`, big-endian): bits `15:3` in 4 mV steps.
pub fn ina219_bus_millivolts(raw: u16) -> u16 {
    (raw >> 3).saturating_mul(4)
}

/// Li-ion state of charge estimated from pack voltage (linear 3.0 V .. 4.2 V per cell, the
/// curve the Waveshare UPS HAT tools use). Packs above 5.5 V are treated as 2S.
pub fn liion_percent_from_mv(mv: u16) -> u8 {
    let cells: u32 = if mv > 5_500 { 2 } else { 1 };
    let per_cell = u32::from(mv) / cells;
    (per_cell.saturating_sub(3_000) * 100 / 1_200).min(100) as u8
}

/// `true` when an INA219 bus voltage looks like a 1S or 2S Li-ion pack (not a bare 5 V rail).
pub fn ina219_plausible_battery(mv: u16) -> bool {
    (2_800..=4_400).contains(&mv) || (5_600..=8_800).contains(&mv)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max1704x_and_cw2015_soc() {
        assert_eq!(max1704x_percent(0x5780), 87);
        assert_eq!(max1704x_percent(0x6700), 100); // gauges can overshoot slightly
        assert_eq!(cw2015_percent(0x3200), 50);
        assert_eq!(cw2015_millivolts(0x3333), 3997);
    }

    #[test]
    fn ina219_voltage_and_estimate() {
        // 7.8 V on a 2S pack -> 3.9 V per cell -> 75 %.
        let raw = (7_800 / 4) << 3;
        assert_eq!(ina219_bus_millivolts(raw), 7_800);
        assert_eq!(liion_percent_from_mv(7_800), 75);
        assert_eq!(liion_percent_from_mv(4_200), 100);
        assert_eq!(liion_percent_from_mv(2_900), 0);
        assert!(ina219_plausible_battery(3_700));
        assert!(ina219_plausible_battery(8_100));
        assert!(!ina219_plausible_battery(5_100)); // a 5 V rail, not a battery
        assert!(!ina219_plausible_battery(0));
    }

    #[test]
    fn packet_fits_ipc() {
        assert!(core::mem::size_of::<PowerStatusPacket>() <= crate::IPC_MAX_DATA);
    }
}
