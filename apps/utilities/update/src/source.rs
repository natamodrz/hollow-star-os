//! Which version is installed and where newer ones are, for Update and for `tray-update`, which looks
//! for them in the background.

use core::fmt::Write;

use libdelta::delta_abi::{
    HOST_KERNEL_NONE, HostKernel, MSG_HOST_KERNEL, SVC_HOST, pack_msg, unpack_msg,
};
use libdelta::{fs, port_call, service_lookup};
use libdelta_ui::Text;
use vfs_core::releases::Version;

pub const BOOT: &str = "/boot/hollow-star";
/// One line such as `http://<computer>:8000` or `https://...`, a folder with the same files as
/// `/hollow-star` on a stick (`./delta.sh update-folder` makes them).
pub const ADDRESS_FILES: [&str; 2] = ["/user/config/update-url", "/boot/hollow-star/update-url"];
/// Without such a file: the releases on GitHub, first their list, then the files of one.
pub const RELEASES: &str =
    "https://api.github.com/repos/natamodrz/hollow-star-os/releases?per_page=10";
pub const RELEASE_FILES: &str = "https://github.com/natamodrz/hollow-star-os/releases/download/v";
/// `0` there leaves out test versions.
pub const TESTS_FILE: &str = "/user/config/update-tests";

/// The version that is running.
pub fn current() -> Version {
    let mut buffer = [0; 128];
    let len = read_text("/proc/version", &mut buffer).unwrap_or(0);
    let text = core::str::from_utf8(&buffer[..len]).unwrap_or("");
    Version::find(text).unwrap_or_default()
}

/// Whether files of this version are missing. Versions before 0.7.157 install an update without
/// the package `share`, and then no program of X11 starts.
pub fn is_incomplete() -> bool {
    fs::stat("/system/bin/Xwayland").is_ok()
        && fs::stat("/system/share/X11/xkb/rules/evdev").is_err()
}

/// What an update must be newer than: `current`, or the version before it if files are missing, so
/// that the same one is installed again.
pub fn newer_than(current: Version, is_incomplete: bool) -> Version {
    let Version(major, minor, patch) = current;
    let step = u8::from(is_incomplete);
    Version(major, minor, patch.saturating_sub(step.into()))
}

/// Whether the system is on a disk of its own, and not a live system.
pub fn is_installed() -> bool {
    fs::stat("/boot/hollow-star/installed").is_ok()
}

/// Whether the app Hollow Star VM starts this system with a kernel of its own.
pub fn is_vm() -> bool {
    host_kernel(HOST_KERNEL_NONE, [0; 32]) != HOST_KERNEL_NONE
}

/// Whether the user wants test versions too.
pub fn wants_tests() -> bool {
    !fs::read(TESTS_FILE).is_ok_and(|text| text.starts_with(b"0"))
}

pub fn version_text(version: Version) -> Text<16> {
    let mut text = Text::default();
    let _ = write!(text, "{}.{}.{}", version.0, version.1, version.2);
    text
}

pub fn read_text(path: &str, out: &mut [u8]) -> Option<usize> {
    let data = fs::read(path).ok()?;
    let count = data.len().min(out.len());
    out[..count].copy_from_slice(&data[..count]);
    Some(count)
}

/// Asks the app that runs this virtual machine about its kernel, or offers a new one.
pub fn host_kernel(state: u32, sum: [u8; 32]) -> u32 {
    let ask = || {
        let port = service_lookup(SVC_HOST).ok()?;
        let reply = port_call(port, &pack_msg(MSG_HOST_KERNEL, &HostKernel { state, sum })).ok()?;
        // Drivers before 0.7.139 answer everything they do not know with another message.
        (reply.tag == MSG_HOST_KERNEL).then_some(())?;
        unpack_msg::<HostKernel>(&reply)
    };
    ask().map_or(HOST_KERNEL_NONE, |answer| answer.state)
}

/// The address of the update folder that the user has set. Without one it is GitHub.
pub fn address() -> Option<Text<128>> {
    ADDRESS_FILES.iter().find_map(|file| {
        let mut buffer = [0; 128];
        let len = read_text(file, &mut buffer)?;
        let line = core::str::from_utf8(&buffer[..len])
            .ok()?
            .lines()
            .next()?
            .trim();
        let known = line.starts_with("http://") || line.starts_with("https://");
        known.then(|| Text::from(line))
    })
}
