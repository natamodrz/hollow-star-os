//! Settings of the user, as `key=value` lines that Deck understands too.

use core::fmt::Write;

use delta_abi::ClockPacket;

use crate::Text;

pub type Settings = Text<1024>;

/// Default SNTP server used when `ntp_server` is not set in `os.cfg`.
pub const DEFAULT_NTP_SERVER: &str = "pool.ntp.org";

/// Configured NTP server address, falling back to [`DEFAULT_NTP_SERVER`].
pub fn ntp_server(settings: &str) -> &str {
    get(settings, "ntp_server")
        .filter(|value| !value.is_empty())
        .unwrap_or(DEFAULT_NTP_SERVER)
}

/// Configured time zone name or UTC offset, defaulting to `"UTC"`.
pub fn timezone(settings: &str) -> &str {
    get(settings, "tz")
        .filter(|value| !value.is_empty())
        .unwrap_or("UTC")
}

/// Signed offset from UTC in minutes for `utc` in time zone `tz`.
pub fn tz_offset_minutes(utc: ClockPacket, tz: &str) -> i32 {
    named_offset(utc, tz)
        .or_else(|| parse_offset_minutes(tz))
        .unwrap_or(0)
}

/// The setting for a computer in the time zone `name` that is `offset` minutes ahead of UTC now:
/// the name, or only the offset if the system does not know the rules of that zone.
pub fn timezone_like(name: &str, offset: i32) -> Text<40> {
    let any_time = ClockPacket {
        year: 2026,
        month: 1,
        day: 1,
        hour: 0,
        minute: 0,
        second: 0,
        _pad: 0,
    };
    if !name.is_empty() && named_offset(any_time, name).is_some() {
        return Text::from(name);
    }
    let mut zone = Text::from("UTC");
    let (hours, minutes) = (offset.abs() / 60, offset.abs() % 60);
    if offset != 0 {
        let sign = if offset > 0 { '+' } else { '-' };
        let _ = write!(zone, "{sign}{hours}:{minutes:02}");
    }
    zone
}

/// As [`tz_offset_minutes`], for the time zones whose rules the system knows.
fn named_offset(utc: ClockPacket, tz: &str) -> Option<i32> {
    Some(match tz {
        "UTC" | "GMT" | "" => 0,
        "Europe/Warsaw" | "Europe/Berlin" | "Europe/Paris" => {
            if eu_dst(utc) {
                120
            } else {
                60
            }
        }
        "Europe/London" => {
            if eu_dst(utc) {
                60
            } else {
                0
            }
        }
        "Europe/Kyiv" => {
            if eu_dst(utc) {
                180
            } else {
                120
            }
        }
        "Europe/Moscow" => 180,
        "Asia/Dubai" => 240,
        "Asia/Kolkata" => 330,
        "Asia/Tokyo" => 540,
        "Australia/Sydney" => {
            if au_dst(utc) {
                660
            } else {
                600
            }
        }
        "America/New_York" => {
            if us_dst(utc, -5) {
                -240
            } else {
                -300
            }
        }
        "America/Chicago" => {
            if us_dst(utc, -6) {
                -300
            } else {
                -360
            }
        }
        "America/Los_Angeles" => {
            if us_dst(utc, -8) {
                -420
            } else {
                -480
            }
        }
        _ => return None,
    })
}

/// Converts a UTC [`ClockPacket`] into local time according to `tz` (e.g. `"Europe/Warsaw"`).
pub fn local_time(utc: ClockPacket, tz: &str) -> ClockPacket {
    let offset = tz_offset_minutes(utc, tz);
    if offset == 0 {
        return utc;
    }
    let unix = clock_to_unix(utc) + i64::from(offset) * 60;
    unix_to_clock(unix)
}

/// Short UTC offset label for `utc` in `tz`, such as `"UTC"`, `"UTC+1"`, or `"UTC+5:30"`.
pub fn tz_label(utc: ClockPacket, tz: &str) -> Text<16> {
    let mut out = Text::default();
    let offset = tz_offset_minutes(utc, tz);
    if offset == 0 {
        out.push_str("UTC");
        return out;
    }
    let sign = if offset > 0 { '+' } else { '-' };
    let abs = offset.abs();
    let (h, m) = (abs / 60, abs % 60);
    if m == 0 {
        let _ = write!(out, "UTC{sign}{h}");
    } else {
        let _ = write!(out, "UTC{sign}{h}:{m:02}");
    }
    out
}

fn parse_offset_minutes(text: &str) -> Option<i32> {
    let text = text.strip_prefix("UTC").unwrap_or(text).trim();
    let (sign, rest) = if let Some(r) = text.strip_prefix('+') {
        (1, r)
    } else {
        (-1, text.strip_prefix('-')?)
    };
    let (hours, mins) = match rest.split_once(':') {
        Some((h, m)) => (h.parse::<i32>().ok()?, m.parse::<i32>().ok()?),
        None => (rest.parse::<i32>().ok()?, 0),
    };
    if !(0..=14).contains(&hours) || !(0..=59).contains(&mins) {
        return None;
    }
    Some(sign * (hours * 60 + mins))
}

/// Days since 1970-01-01 (Howard Hinnant civil-from-days algorithm).
fn days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(month);
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i32, u8, u8) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    ((y + i64::from(m <= 2)) as i32, m as u8, d as u8)
}

fn clock_to_unix(c: ClockPacket) -> i64 {
    let days = days_from_civil(i32::from(c.year), c.month.max(1), c.day.max(1));
    days * 86_400 + i64::from(c.hour) * 3600 + i64::from(c.minute) * 60 + i64::from(c.second)
}

fn unix_to_clock(unix: i64) -> ClockPacket {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    ClockPacket {
        year: year.clamp(0, u16::MAX as i32) as u16,
        month,
        day,
        hour: (secs / 3600) as u8,
        minute: ((secs % 3600) / 60) as u8,
        second: (secs % 60) as u8,
        _pad: 0,
    }
}

/// Day of week: 0 = Sunday, ..., 6 = Saturday.
fn weekday(year: i32, month: u8, day: u8) -> u8 {
    (days_from_civil(year, month, day) + 4).rem_euclid(7) as u8
}

fn last_sunday_31(year: i32, month: u8) -> u8 {
    31 - weekday(year, month, 31)
}

fn nth_sunday(year: i32, month: u8, n: u8) -> u8 {
    let first = 1 + (7 - weekday(year, month, 1)) % 7;
    first + (n - 1) * 7
}

fn eu_dst(utc: ClockPacket) -> bool {
    let y = i32::from(utc.year);
    match utc.month {
        4..=9 => true,
        3 => {
            let sun = last_sunday_31(y, 3);
            utc.day > sun || (utc.day == sun && utc.hour >= 1)
        }
        10 => {
            let sun = last_sunday_31(y, 10);
            utc.day < sun || (utc.day == sun && utc.hour < 1)
        }
        _ => false,
    }
}

fn us_dst(utc: ClockPacket, std_hours: i64) -> bool {
    let y = i32::from(utc.year);
    let now = clock_to_unix(utc);
    let start = days_from_civil(y, 3, nth_sunday(y, 3, 2)) * 86_400 + (2 - std_hours) * 3600;
    let end = days_from_civil(y, 11, nth_sunday(y, 11, 1)) * 86_400 + (1 - std_hours) * 3600;
    now >= start && now < end
}

fn au_dst(utc: ClockPacket) -> bool {
    let y = i32::from(utc.year);
    let now = clock_to_unix(utc);
    let end = days_from_civil(y, 4, nth_sunday(y, 4, 1)) * 86_400 + (3 - 11) * 3600;
    let start = days_from_civil(y, 10, nth_sunday(y, 10, 1)) * 86_400 + (2 - 10) * 3600;
    now < end || now >= start
}

/// Normal size of the icons in the dock.
pub const DOCK_ICON: i32 = 34;

/// Size of the icons in the dock, which the user chooses in percent.
pub fn dock_icon(settings: &str) -> i32 {
    let percent = get(settings, "dock_size").and_then(|value| value.parse().ok());
    DOCK_ICON * percent.unwrap_or(100).clamp(100, 200) / 100
}

/// Game mode: the wallpaper stands still, nothing is blurred, and animations get fewer frames,
/// so that games have the processor.
pub fn game_mode(settings: &str) -> bool {
    get(settings, "game") == Some("1")
}

/// Value of a setting.
pub fn get<'a>(settings: &'a str, key: &str) -> Option<&'a str> {
    let mut pairs = settings.lines().filter_map(|line| line.split_once('='));
    pairs.find(|(k, _)| k.trim() == key).map(|(_, v)| v.trim())
}

/// Changes one setting and keeps the others.
pub fn set(settings: &str, key: &str, value: &str) -> Settings {
    let mut new = Settings::default();
    let other = |line: &&str| line.split_once('=').is_none_or(|(k, _)| k.trim() != key);
    for part in settings.lines().filter(other).flat_map(|l| [l, "\n"]) {
        new.push_str(part);
    }
    for part in [key, "=", value, "\n"] {
        new.push_str(part);
    }
    new
}

#[cfg(target_os = "none")]
mod file {
    use libdelta::{Result, fs};

    use super::{Settings, get};
    use crate::{Text, i18n, theme, wallpaper};

    const FILE: &str = "/user/config/os.cfg";
    /// Directories with sound themes. Those of the user come first.
    pub const THEMES: [&str; 2] = ["/user/sounds", "/system/sounds"];

    /// Reads the settings and uses their language, colors and wallpaper. They are empty if there are none yet.
    pub fn load() -> Settings {
        let file = fs::read(FILE);
        let text = file.as_deref().map(core::str::from_utf8);
        let settings = match text {
            Ok(Ok(text)) => Settings::from(text),
            _ => Settings::default(),
        };
        i18n::set_polish(get(&settings, "lang") == Some("pl"));
        let color = get(&settings, "accent").and_then(|color| color.parse().ok());
        theme::set_scheme(color.unwrap_or(0));
        theme::set_aurora(get(&settings, "theme") == Some("aurora"));
        theme::set_aurora_color(wallpaper::color(&settings).into());
        wallpaper::use_picture(wallpaper::Picture::new(&settings));
        settings
    }

    /// Whether F2 opens the ★ menu.
    pub fn menu_key(settings: &str) -> bool {
        get(settings, "menu_key") != Some("0")
    }

    /// The sounds that are part of the system.
    const STANDARD: &str = "Freedesktop";

    /// Chosen sounds of the desktop: `off`, [`STANDARD`] or a theme in [`THEMES`].
    pub fn sounds(settings: &str) -> Text<32> {
        match get(settings, "sounds") {
            // `tones` was the standard before 0.7.76.
            Some("tones") => Text::from(STANDARD),
            Some(name) => Text::from(name),
            None => sound_choices()[1].unwrap_or(Text::from(STANDARD)),
        }
    }

    /// [`STANDARD`] first, and then the themes in [`THEMES`].
    pub fn sound_choices() -> [Option<Text<32>>; 5] {
        let mut choices = [None; 5];
        choices[0] = Some(Text::from(STANDARD));
        for dir in THEMES {
            let list = fs::list(dir);
            let text = list.as_deref().map_or(Ok(""), core::str::from_utf8);
            for line in text.unwrap_or("").lines() {
                let name = line.split_once(']').map_or("", |part| part.1.trim_start());
                let Some((name, _)) = name.rsplit_once(".stheme") else {
                    continue;
                };
                let name = Some(Text::from(name));
                if !choices.contains(&name)
                    && let Some(free) = choices.iter_mut().find(|choice| choice.is_none())
                {
                    *free = name;
                }
            }
        }
        let count = choices.iter().flatten().count();
        choices[1..count].sort_unstable_by(|a, b| a.as_deref().cmp(&b.as_deref()));
        choices
    }

    pub fn save(settings: &str) -> Result<()> {
        let _ = fs::make_dir("/user/config");
        fs::write(FILE, settings.as_bytes())
    }

    /// The values that Settings shows as the defaults and goes back to, from
    /// [`super::DEFAULTS`]. Empty without the file.
    pub fn defaults() -> Settings {
        let file = fs::read(super::DEFAULTS);
        match file.as_deref().map(core::str::from_utf8) {
            Ok(Ok(text)) => Settings::from(text),
            _ => Settings::default(),
        }
    }
}

/// Default values of settings, as `key=value` lines. On the disk it comes from
/// `userland/libdelta-ui/defaults.cfg`, so that they are changed there and not in the code.
pub const DEFAULTS: &str = "/system/config/defaults.cfg";

#[cfg(target_os = "none")]
pub use file::{THEMES, defaults, load, menu_key, save, sound_choices, sounds};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_one_setting() {
        let text = set("lang=en\nvol=80\n", "lang", "pl");
        assert_eq!(&*text, "vol=80\nlang=pl\n");
        assert_eq!(get(&text, "vol"), Some("80"));
        assert_eq!(get(&text, "la"), None);
    }

    #[test]
    fn ntp_server_and_timezones() {
        assert_eq!(ntp_server(""), DEFAULT_NTP_SERVER);
        assert_eq!(
            ntp_server("ntp_server=time.cloudflare.com\n"),
            "time.cloudflare.com"
        );

        let mk = |year, month, day, hour, minute| ClockPacket {
            year,
            month,
            day,
            hour,
            minute,
            second: 0,
            _pad: 0,
        };
        // Warsaw winter (CET, UTC+1) crossing midnight.
        let winter = local_time(mk(2026, 12, 14, 23, 30), "Europe/Warsaw");
        assert_eq!(
            (
                winter.year,
                winter.month,
                winter.day,
                winter.hour,
                winter.minute
            ),
            (2026, 12, 15, 0, 30)
        );
        // Warsaw EU DST switch (last Sunday of March 2026 = Mar 29, 01:00 UTC).
        let before_dst = local_time(mk(2026, 3, 29, 0, 59), "Europe/Warsaw");
        let after_dst = local_time(mk(2026, 3, 29, 1, 0), "Europe/Warsaw");
        assert_eq!((before_dst.hour, before_dst.minute), (1, 59));
        assert_eq!((after_dst.hour, after_dst.minute), (3, 0));
        assert_eq!(&*tz_label(mk(2026, 3, 29, 1, 0), "Europe/Warsaw"), "UTC+2");

        // New York negative offset crossing year boundary.
        let ny = local_time(mk(2026, 1, 1, 2, 0), "America/New_York");
        assert_eq!((ny.year, ny.month, ny.day, ny.hour), (2025, 12, 31, 21));

        // The time zone of the computer that runs a virtual machine.
        for (name, offset, setting) in [
            ("Europe/Warsaw", 60, "Europe/Warsaw"),
            ("Europe/Lisbon", 0, "UTC"),
            ("Asia/Kathmandu", 345, "UTC+5:45"),
            ("", -210, "UTC-3:30"),
        ] {
            let zone = timezone_like(name, offset);
            assert_eq!(&*zone, setting);
            let winter = mk(2026, 1, 10, 12, 0);
            assert_eq!(tz_offset_minutes(winter, &zone), offset);
        }

        // Half-hour and custom offsets.
        let india = local_time(mk(2026, 6, 1, 10, 0), "Asia/Kolkata");
        assert_eq!((india.hour, india.minute), (15, 30));
        assert_eq!(
            &*tz_label(mk(2026, 6, 1, 10, 0), "Asia/Kolkata"),
            "UTC+5:30"
        );
        assert_eq!(tz_offset_minutes(mk(2026, 6, 1, 10, 0), "UTC-3:30"), -210);
    }
}
