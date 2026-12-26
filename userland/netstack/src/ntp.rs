//! SNTP client packet encoding, parsing and UTC date conversion (RFC 4330 / RFC 5905).

use delta_abi::ClockPacket;

use crate::wire::{be32, put32};

/// Standard UDP port for NTP / SNTP.
pub const PORT: u16 = 123;
/// Default pool server used when no server is specified.
pub const DEFAULT_SERVER: &str = "pool.ntp.org";
/// Minimum and standard size of an unauthenticated NTP packet.
pub const PACKET_LEN: usize = 48;
/// Seconds between the NTP epoch (1900-01-01) and the Unix epoch (1970-01-01).
pub const NTP_UNIX_OFFSET: u64 = 2_208_988_800;

const MODE_CLIENT: u8 = 3;
const MODE_SERVER: u8 = 4;
const VERSION_4: u8 = 4;
const LEAP_UNSYNC: u8 = 3;

/// Reasons an NTP reply is rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    TooShort,
    BadHeader,
    KissOfDeath,
    Unsynchronized,
    BadOrigin,
    BadTimestamp,
}

/// Decoded SNTP server response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NtpReply {
    pub leap: u8,
    pub version: u8,
    pub mode: u8,
    pub stratum: u8,
    pub poll: i8,
    pub precision: i8,
    pub origin_secs: u32,
    pub origin_frac: u32,
    pub rx_secs: u32,
    pub rx_frac: u32,
    pub tx_secs: u32,
    pub tx_frac: u32,
    /// UTC seconds since 1970-01-01 00:00:00, rounded to the nearest second.
    pub unix_seconds: u64,
}

/// Builds a 48-byte SNTPv4 client request packet with the given transmit timestamp (also used to
/// match the echoed originate timestamp in the server's reply).
pub fn build_request(tx_secs: u32, tx_frac: u32) -> [u8; PACKET_LEN] {
    let mut packet = [0u8; PACKET_LEN];
    packet[0] = (VERSION_4 << 3) | MODE_CLIENT;
    put32(&mut packet, 40, tx_secs);
    put32(&mut packet, 44, tx_frac);
    packet
}

/// Parses and validates an SNTP server reply packet.
///
/// When `expected_origin` is provided, the reply's originate timestamp (bytes `24..32`) must match
/// `(secs, frac)` exactly.
pub fn parse_reply(packet: &[u8], expected_origin: Option<(u32, u32)>) -> Result<NtpReply, Error> {
    if packet.len() < PACKET_LEN {
        return Err(Error::TooShort);
    }
    let first = packet[0];
    let leap = first >> 6;
    let version = (first >> 3) & 0x07;
    let mode = first & 0x07;
    let stratum = packet[1];
    let poll = packet[2] as i8;
    let precision = packet[3] as i8;

    if mode != MODE_SERVER || version == 0 || version > VERSION_4 {
        return Err(Error::BadHeader);
    }
    if stratum == 0 {
        return Err(Error::KissOfDeath);
    }
    if leap == LEAP_UNSYNC || stratum > 15 {
        return Err(Error::Unsynchronized);
    }

    let origin_secs = be32(packet, 24);
    let origin_frac = be32(packet, 28);
    if let Some(expected) = expected_origin
        && (origin_secs, origin_frac) != expected
    {
        return Err(Error::BadOrigin);
    }

    let rx_secs = be32(packet, 32);
    let rx_frac = be32(packet, 36);
    let tx_secs = be32(packet, 40);
    let tx_frac = be32(packet, 44);
    if (tx_secs, tx_frac) == (0, 0) {
        return Err(Error::BadTimestamp);
    }
    // The seconds start again at 0 on 7 February 2036. As RFC 4330 says, those without the highest
    // bit belong to the time after it. This is right from 1968 to 2104.
    let since_1900 = match tx_secs >> 31 {
        0 => u64::from(tx_secs) + (1 << 32),
        _ => u64::from(tx_secs),
    };
    let round = u64::from(tx_frac >= 0x8000_0000);
    let unix_seconds = since_1900
        .checked_sub(NTP_UNIX_OFFSET)
        .ok_or(Error::BadTimestamp)?
        + round;

    Ok(NtpReply {
        leap,
        version,
        mode,
        stratum,
        poll,
        precision,
        origin_secs,
        origin_frac,
        rx_secs,
        rx_frac,
        tx_secs,
        tx_frac,
        unix_seconds,
    })
}

/// Converts UTC seconds since 1970-01-01 00:00:00 into a [`ClockPacket`].
pub fn unix_to_clock(unix_secs: u64) -> ClockPacket {
    // Civil-from-days algorithm (Howard Hinnant, proleptic Gregorian calendar).
    let days = (unix_secs / 86_400) as i64 + 719_468;
    let rem = (unix_secs % 86_400) as u32;
    let era = days.div_euclid(146_097);
    let doe = (days - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);

    ClockPacket {
        year: year.clamp(0, i64::from(u16::MAX)) as u16,
        month: m as u8,
        day: d as u8,
        hour: (rem / 3600) as u8,
        minute: ((rem % 3600) / 60) as u8,
        second: (rem % 60) as u8,
        _pad: 0,
    }
}

/// Converts a UTC [`ClockPacket`] into seconds since 1970-01-01 00:00:00, if valid and `>= 1970`.
pub fn clock_to_unix(clock: &ClockPacket) -> Option<u64> {
    if clock.year < 1970 || !(1..=12).contains(&clock.month) {
        return None;
    }
    let days_in_month = match clock.month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let y = clock.year;
            if y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400)) {
                29
            } else {
                28
            }
        }
        _ => return None,
    };
    if !(1..=days_in_month).contains(&clock.day)
        || clock.hour >= 24
        || clock.minute >= 60
        || clock.second >= 60
    {
        return None;
    }
    let year = i64::from(clock.year);
    let month = i64::from(clock.month);
    let day = i64::from(clock.day);
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let of_era = y - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let of_era_days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    let days = era * 146_097 + of_era_days - 719_468;
    let secs = days * 86_400
        + i64::from(clock.hour) * 3600
        + i64::from(clock.minute) * 60
        + i64::from(clock.second);
    u64::try_from(secs).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_reply(
        first: u8,
        stratum: u8,
        origin: (u32, u32),
        tx: (u32, u32),
    ) -> [u8; PACKET_LEN] {
        let mut pkt = [0u8; PACKET_LEN];
        pkt[0] = first;
        pkt[1] = stratum;
        pkt[2] = 6;
        pkt[3] = (-20i8) as u8;
        put32(&mut pkt, 24, origin.0);
        put32(&mut pkt, 28, origin.1);
        put32(&mut pkt, 32, tx.0);
        put32(&mut pkt, 36, 0);
        put32(&mut pkt, 40, tx.0);
        put32(&mut pkt, 44, tx.1);
        pkt
    }

    #[test]
    fn builds_sntpv4_client_request() {
        let req = build_request(0xE000_0001, 0x1234_5678);
        assert_eq!(req.len(), 48);
        assert_eq!(req[0], 0x23);
        assert!(req[1..40].iter().all(|&b| b == 0));
        assert_eq!(be32(&req, 40), 0xE000_0001);
        assert_eq!(be32(&req, 44), 0x1234_5678);
    }

    #[test]
    fn parses_valid_server_reply_and_rounds_fraction() {
        // 2026-12-13 19:30:45 UTC = Unix 1797190245 -> NTP = 4006179045.
        let unix = 1_797_190_245u64;
        let ntp = (unix + NTP_UNIX_OFFSET) as u32;
        let pkt = sample_reply(0x24, 2, (0x1122_3344, 0x5566_7788), (ntp, 0x8000_0000));
        let parsed = parse_reply(&pkt, Some((0x1122_3344, 0x5566_7788))).unwrap();
        assert_eq!(parsed.leap, 0);
        assert_eq!(parsed.version, 4);
        assert_eq!(parsed.mode, 4);
        assert_eq!(parsed.stratum, 2);
        assert_eq!(parsed.poll, 6);
        assert_eq!(parsed.precision, -20);
        assert_eq!(parsed.unix_seconds, unix + 1);

        let clock = unix_to_clock(unix);
        assert_eq!(
            (
                clock.year,
                clock.month,
                clock.day,
                clock.hour,
                clock.minute,
                clock.second
            ),
            (2026, 12, 13, 19, 30, 45)
        );
        assert_eq!(clock_to_unix(&clock), Some(unix));
    }

    #[test]
    fn parses_v3_reply_without_rounding_below_half() {
        let unix = 1_700_000_000u64;
        let ntp = (unix + NTP_UNIX_OFFSET) as u32;
        let pkt = sample_reply(0x1C, 1, (1, 2), (ntp, 0x7FFF_FFFF));
        let parsed = parse_reply(&pkt, None).unwrap();
        assert_eq!(parsed.version, 3);
        assert_eq!(parsed.unix_seconds, unix);
    }

    #[test]
    fn knows_the_time_after_2036_and_2038() {
        for unix in [
            0u64,
            // The seconds of NTP start again here.
            2_085_978_495,
            2_085_978_496,
            2_085_978_497,
            // A signed 32-bit number of seconds since 1970 ends here.
            2_147_483_647,
            2_147_483_648,
            4_102_444_800,
            4_233_462_143,
        ] {
            let ntp = (unix + NTP_UNIX_OFFSET) as u32;
            let reply = sample_reply(0x24, 2, (1, 2), (ntp, 1));
            assert_eq!(parse_reply(&reply, None).unwrap().unix_seconds, unix);
        }
        let clock = unix_to_clock(2_147_483_648);
        assert_eq!((clock.year, clock.month, clock.day), (2038, 1, 19));
        assert_eq!((clock.hour, clock.minute, clock.second), (3, 14, 8));
        // Before 1970, which no server means.
        let reply = sample_reply(0x24, 2, (1, 2), (0x8000_0000, 0));
        assert_eq!(parse_reply(&reply, None), Err(Error::BadTimestamp));
    }

    #[test]
    fn rejects_invalid_packets() {
        let valid_tx = (1_700_000_000u64 + NTP_UNIX_OFFSET) as u32;
        assert_eq!(parse_reply(&[0u8; 47], None), Err(Error::TooShort));
        assert_eq!(
            parse_reply(&sample_reply(0x23, 2, (0, 0), (valid_tx, 0)), None),
            Err(Error::BadHeader)
        );
        assert_eq!(
            parse_reply(&sample_reply(0x2C, 2, (0, 0), (valid_tx, 0)), None),
            Err(Error::BadHeader)
        );
        assert_eq!(
            parse_reply(&sample_reply(0x24, 0, (0, 0), (valid_tx, 0)), None),
            Err(Error::KissOfDeath)
        );
        assert_eq!(
            parse_reply(&sample_reply(0xE4, 2, (0, 0), (valid_tx, 0)), None),
            Err(Error::Unsynchronized)
        );
        assert_eq!(
            parse_reply(&sample_reply(0x24, 16, (0, 0), (valid_tx, 0)), None),
            Err(Error::Unsynchronized)
        );
        assert_eq!(
            parse_reply(&sample_reply(0x24, 2, (9, 9), (valid_tx, 0)), Some((1, 2))),
            Err(Error::BadOrigin)
        );
        assert_eq!(
            parse_reply(&sample_reply(0x24, 2, (0, 0), (0, 0)), None),
            Err(Error::BadTimestamp)
        );
    }

    #[test]
    fn converts_epoch_and_leap_days() {
        let cases = [
            (0u64, 1970u16, 1u8, 1u8, 0u8, 0u8, 0u8),
            (951_782_400, 2000, 2, 29, 0, 0, 0),
            (1_709_251_199, 2024, 2, 29, 23, 59, 59),
            (1_709_251_200, 2024, 3, 1, 0, 0, 0),
        ];
        for (unix, year, month, day, hour, minute, second) in cases {
            let clock = unix_to_clock(unix);
            assert_eq!(
                (
                    clock.year,
                    clock.month,
                    clock.day,
                    clock.hour,
                    clock.minute,
                    clock.second
                ),
                (year, month, day, hour, minute, second)
            );
            assert_eq!(clock_to_unix(&clock), Some(unix));
        }
    }
}
