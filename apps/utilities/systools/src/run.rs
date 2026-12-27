//! `run <program> [arguments]`, as in the console `star>`: starts a program by its path, or by its
//! name from the folders for programs. Bash cannot start a folder like `Name.hsapp` itself, and the
//! programs of the desktop, such as the Calculator, are no files at all: the desktop starts them.

use core::ffi::{CStr, c_char, c_int};
use core::fmt::Write;

use libdelta::delta_abi::{
    DesktopPacket, MSG_DESKTOP_LAUNCH, SVC_DESKTOP, errno, pack_msg, unpack_msg,
};
use libdelta::{Result, fs, port_call, service_lookup};

use super::Out;

unsafe extern "C" {
    fn execv(path: *const c_char, argv: *const *const c_char) -> c_int;
    /// Also knows `PATH` and the commands of BusyBox.
    fn execvp(name: *const c_char, argv: *const *const c_char) -> c_int;
    fn getenv(name: *const c_char) -> *const c_char;
    fn getcwd(out: *mut c_char, size: usize) -> *mut c_char;
    /// `out` has room for `PATH_MAX` bytes.
    fn realpath(path: *const c_char, out: *mut c_char) -> *mut c_char;
    #[link_name = "errno"]
    static ERROR: c_int;
}

const ENOEXEC: isize = -8;
/// Programs that are a part of the desktop: the name it knows, and that in Polish.
const OF_DESKTOP: [(&str, &str); 16] = [
    ("Terminal", "Terminal"),
    ("Notes", "Notatki"),
    ("Files", "Pliki"),
    ("System", "System"),
    ("Settings", "Ustawienia"),
    ("Help", "Pomoc"),
    ("Calculator", "Kalkulator"),
    ("Player", "Odtwarzacz"),
    ("Mines", "Saper"),
    ("Paint", "Paint"),
    ("Disks", "Dyski"),
    ("Tasks", "Zadania"),
    ("Network", "Sieć"),
    ("Fonts", "Czcionki"),
    ("Update", "Aktualizacja"),
    ("Packages", "Paczki"),
];
/// Those that open the file or folder after their name.
const WITH_FILE: [&str; 6] = ["Notes", "Files", "Player", "Paint", "Fonts", "Packages"];
const USAGE: &str = "Usage: run <program> [arguments]
Starts a program by its path, such as /system/apps/Name.hsapp, or by its name:
it is looked for in this folder, /user/apps, the folder apps of the account and
/system/apps. Programs of the desktop work too: run calculator, run notes a.txt.
With & at the end the terminal does not wait for it.";

/// A path that ends with zero.
pub struct Path {
    bytes: [u8; 256],
    len: usize,
}

impl Path {
    pub const fn new() -> Self {
        Self {
            bytes: [0; 256],
            len: 0,
        }
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

impl Write for Path {
    fn write_str(&mut self, text: &str) -> core::fmt::Result {
        let end = self.len + text.len();
        // The last byte stays zero.
        if end >= self.bytes.len() {
            return Err(core::fmt::Error);
        }
        self.bytes[self.len..end].copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

/// A program called `name` in `folder`: with or without `.hsapp`, and with any capital letters.
fn look(folder: &str, name: &str) -> Option<Path> {
    let list = fs::list(folder).ok()?;
    let text = core::str::from_utf8(&list).unwrap_or("");
    let fits = |found: &&str| {
        let found = found.trim_end_matches('/');
        let short = found.strip_suffix(".hsapp").unwrap_or(found);
        found.eq_ignore_ascii_case(name) || short.eq_ignore_ascii_case(name)
    };
    let mut names = text
        .lines()
        .filter_map(|line| match line.strip_prefix("[FILE] ") {
            Some(file) => Some(file.rsplit_once(" (").map_or(file, |(name, _)| name)),
            None => line.strip_prefix("[DIR]  "),
        });
    let found = names.find(fits)?;
    let mut path = Path::new();
    let folder = folder.trim_end_matches('/');
    write!(path, "{folder}/{}", found.trim_end_matches('/')).ok()?;
    // Other folders are not programs.
    let mut inside = Path::new();
    write!(inside, "{}/exec", path.as_str()).ok()?;
    let is_dir = fs::stat(path.as_str()).ok()?.is_dir;
    (!is_dir || fs::stat(inside.as_str()).is_ok()).then_some(path)
}

/// Looks for a name without a folder.
fn find(name: &str) -> Option<Path> {
    // SAFETY: the variable ends with zero and stays, as nothing here changes it.
    let home = unsafe {
        let home = getenv(c"HOME".as_ptr());
        (!home.is_null()).then(|| CStr::from_ptr(home).to_str().unwrap_or(""))
    };
    let mut here = [0; 256];
    // SAFETY: the C library writes at most this many bytes, with a zero at the end.
    let here = unsafe {
        let found = getcwd(here.as_mut_ptr(), here.len());
        if found.is_null() {
            ""
        } else {
            CStr::from_ptr(found).to_str().unwrap_or("")
        }
    };
    let mut own = Path::new();
    let _ = write!(own, "{}/apps", home.unwrap_or("/user"));
    let folders = [
        here,
        "/user/apps",
        own.as_str(),
        "/system/apps",
        "/system/bin",
    ];
    folders.into_iter().find_map(|folder| look(folder, name))
}

/// The program of the desktop with this name in English or Polish.
fn of_desktop(name: &str) -> Option<&'static str> {
    let fits = |known: &str| known.eq_ignore_ascii_case(name);
    let found = OF_DESKTOP.iter().find(|(en, pl)| fits(en) || fits(pl));
    found.map(|(name, _)| *name)
}

/// Lets the desktop start one of its programs, with a file if `argument` is not null.
///
/// # Safety
/// `argument` is null or ends with zero.
unsafe fn start_on_desktop(name: &str, argument: *const c_char) -> c_int {
    let mut request = Path::new();
    let _ = write!(request, "{name}");
    if WITH_FILE.contains(&name) && !argument.is_null() {
        let mut full = [0; 256];
        // SAFETY: the argument ends with zero, and `full` has `PATH_MAX` bytes.
        let known = unsafe { !realpath(argument, full.as_mut_ptr()).is_null() };
        if !known {
            // SAFETY: as the caller promised.
            let file = unsafe { CStr::from_ptr(argument) }.to_str().unwrap_or("?");
            complain!("run: there is no file {file}");
            return 1;
        }
        // SAFETY: `realpath` has written a text that ends with zero.
        let file = unsafe { CStr::from_ptr(full.as_ptr()) }.to_str();
        let _ = write!(request, ":{}", file.unwrap_or(""));
    }
    let text = request.as_str().as_bytes();
    let packet = DesktopPacket::with_text(text);
    if usize::from(packet.text_len) < text.len() {
        complain!("run: the path of the file is too long");
        return 1;
    }
    let ask = || -> Result<()> {
        let reply = port_call(
            service_lookup(SVC_DESKTOP)?,
            &pack_msg(MSG_DESKTOP_LAUNCH, &packet),
        )?;
        match unpack_msg::<DesktopPacket>(&reply).map(|reply| reply.status) {
            Some(0..) => Ok(()),
            Some(code) => Err(code as isize),
            None => Err(errno::EIO),
        }
    };
    match ask() {
        Ok(()) => 0,
        Err(errno::EPERM) => {
            complain!("run: only an administrator can start {name}");
            126
        }
        Err(code) => {
            complain!("run: the desktop did not start {name}: error {code}");
            126
        }
    }
}

/// Returns if the program did not start, or if it is one of the desktop: the exit code.
///
/// # Safety
/// `argv` has the name of the program and its arguments, which end with zero, and ends with null.
pub unsafe fn run(name: &str, argv: *const *const c_char) -> c_int {
    if name.is_empty() || matches!(name, "-h" | "--help") {
        let _ = writeln!(Out::new(1), "{USAGE}");
        return if name.is_empty() { 2 } else { 0 };
    }
    let mut path = Path::new();
    let found = if name.contains('/') {
        path.write_str(name).is_ok()
    } else {
        find(name).map(|found| path = found).is_some()
    };
    if !found {
        if let Some(name) = of_desktop(name) {
            // SAFETY: as the caller promised: the list ends with null, and the name is in it.
            return unsafe { start_on_desktop(name, *argv.add(1)) };
        }
        // SAFETY: as the caller promised: the first argument is the name.
        unsafe { execvp(*argv, argv) };
        complain!("run: there is no program {name}");
        return 127;
    }
    // SAFETY: the path ends with zero, `argv` is as the caller promised, and there is one thread.
    let error = unsafe {
        execv(path.bytes.as_ptr().cast(), argv);
        -(ERROR as isize)
    };
    let path = path.as_str();
    match error {
        errno::ENOENT => {
            complain!("run: there is no program {path}");
            127
        }
        ENOEXEC | errno::EINVAL => {
            complain!("run: {path} is not a program");
            126
        }
        code => {
            complain!("run: {path}: error {code}");
            126
        }
    }
}
