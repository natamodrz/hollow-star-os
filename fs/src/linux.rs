//! What an administrator has chosen for programs made for Linux (`lin-compat`).

/// Lines `key=value`. The file server reads [`is_on`] when the computer starts, `linux` the rest.
pub const SETTINGS: &str = "/system/etc/lin-compat.cfg";
/// The line that lets the programs run.
pub const ON: &str = "on=1\n";
/// The list of the package that brought `linux` and Debian before 0.7.168.
pub const OLD_PACKAGE: &str = "/user/packages/lin-compat.list";

/// The value of `key`.
pub fn value<'a>(settings: &'a str, key: &str) -> Option<&'a str> {
    let mut lines = settings.lines().filter_map(|line| line.split_once('='));
    lines.find_map(|(name, value)| (name.trim() == key).then(|| value.trim()))
}

pub fn is_on(settings: &str) -> bool {
    value(settings, "on") == Some("1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_off_unless_the_settings_say_so() {
        assert!(is_on(ON) && is_on("graphics=own\n on = 1"));
        for text in ["", "on", "on=0", "button=1", "on=10"] {
            assert!(!is_on(text), "{text}");
        }
    }
}
