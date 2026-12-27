//! `swap`, `swapon` and `swapoff`: memory on the disk, in the file `/user/.swap`. The pager
//! (`fs/swapd`) reads the wanted size from `/user/config/swap`, so what is chosen here also counts
//! after the next start.

use core::ffi::c_int;
use core::fmt::Write;

use libdelta::delta_abi::errno;
use libdelta::{fs, swap_change, swap_info};

use super::{Out, Size, run::Path};

pub const PAGE: u64 = 4096;
const FILE: &str = "/user/.swap";
/// The size in MiB. `0` is off, and the size before may stand behind it. Without this file the
/// system chooses.
const WANTED: &str = "/user/config/swap";
const MIB: u64 = 1024 * 1024;
const LEAST: u64 = 16;
const MOST: u64 = 4096;
/// What has to stay free on the disk, in MiB.
const SPARE: u64 = 64;

const USAGE: &str = "Usage: swap [on | off | auto | <size>]
Memory on the disk, for programs that need more than the computer has.
  swap        shows its size and how much is used
  swap 1024   sets the size in MiB (also 1G), from 16 MiB to 4 GiB
  swap auto   lets the system choose the size
  swap off    turns it off, swap on turns it on again with the same size
swapon and swapoff do the same. Changes need an administrator (sudo swap off),
count at once and after the next start.";

unsafe extern "C" {
    safe fn getuid() -> u32;
}

/// What the file with the settings says.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Auto,
    Size(u64),
    /// With the size before, if somebody had chosen one.
    Off(Option<u64>),
}

impl Wanted {
    fn read() -> Self {
        let Ok(text) = fs::read(WANTED) else {
            return Self::Auto;
        };
        let text = core::str::from_utf8(&text).unwrap_or("");
        let mut numbers = text.split_whitespace().map(|word| word.parse().ok());
        match (numbers.next().flatten(), numbers.next().flatten()) {
            (Some(0), before) => Self::Off(before),
            (Some(mib), _) => Self::Size(mib),
            (None, _) => Self::Auto,
        }
    }

    fn write(self) -> libdelta::Result<()> {
        let mut text = Path::new();
        let _ = match self {
            Self::Auto => {
                return match fs::remove(WANTED) {
                    Err(errno::ENOENT) => Ok(()),
                    done => done,
                };
            }
            Self::Size(mib) => writeln!(text, "{mib}"),
            Self::Off(None) => writeln!(text, "0"),
            Self::Off(Some(before)) => writeln!(text, "0 {before}"),
        };
        let _ = fs::make_dir("/user/config");
        fs::write(WANTED, text.as_str().as_bytes())
    }

    /// What `swap on` makes of it.
    fn on(self) -> Self {
        match self {
            Self::Off(Some(before)) => Self::Size(before),
            Self::Off(None) => Self::Auto,
            on => on,
        }
    }

    fn off(self) -> Self {
        match self {
            Self::Size(mib) => Self::Off(Some(mib)),
            Self::Auto => Self::Off(None),
            off => off,
        }
    }
}

/// Size of the file now, in MiB.
fn size_now() -> u64 {
    u64::from(swap_info()[0]) * PAGE / MIB
}

/// `512`, `512M` or `1G` in MiB.
fn parse(text: &str) -> Option<u64> {
    let text = text.trim_end_matches(['B', 'b']).trim_end_matches('i');
    let (digits, unit) = match text.strip_suffix(['G', 'g']) {
        Some(digits) => (digits, 1024),
        None => (text.strip_suffix(['M', 'm']).unwrap_or(text), 1),
    };
    digits.parse::<u64>().ok()?.checked_mul(unit)
}

pub fn command(name: &str, args: &[&str]) -> c_int {
    let word = match args {
        [] => None,
        [word] => Some(*word),
        _ => {
            complain!("{USAGE}");
            return 2;
        }
    };
    let before = Wanted::read();
    let wanted = match (name, word) {
        (_, Some("-h" | "--help")) => {
            let _ = writeln!(Out::new(1), "{USAGE}");
            return 0;
        }
        ("swap", None) | ("swapon", Some("-s" | "--show" | "--summary")) => return show(before),
        ("swap", Some("on")) | ("swapon", None | Some("-a" | "--all" | FILE)) => before.on(),
        ("swap", Some("off")) | ("swapoff", None | Some("-a" | "--all" | FILE)) => before.off(),
        ("swap", Some("auto")) => Wanted::Auto,
        ("swap" | "swapon", Some(size)) => match parse(size) {
            Some(mib @ LEAST..=MOST) => Wanted::Size(mib),
            Some(_) => {
                complain!("{name}: the size must be from {LEAST} to {MOST} MiB");
                return 2;
            }
            None if name == "swapon" => {
                complain!("swapon: only the file {FILE} can be used, not {size}");
                return 1;
            }
            None => {
                complain!("{USAGE}");
                return 2;
            }
        },
        _ => {
            complain!("{name}: only the file {FILE} can be used");
            return 1;
        }
    };
    if getuid() != 0 {
        let word = word.unwrap_or("");
        let space = if word.is_empty() { "" } else { " " };
        complain!("{name}: only an administrator can change this: sudo {name}{space}{word}");
        return 1;
    }
    match change(before, wanted) {
        Ok(()) => show(wanted),
        Err(why) => {
            complain!("{name}: {why}");
            1
        }
    }
}

fn change(before: Wanted, wanted: Wanted) -> Result<(), Problem> {
    let now = size_now();
    if let Wanted::Size(mib) = wanted
        && mib != now
    {
        let free = free_on_disk() + now;
        if free < mib + SPARE {
            return Err(Problem::Disk(free.saturating_sub(SPARE)));
        }
    }
    wanted.write().map_err(Problem::Settings)?;
    let is_done = match wanted {
        Wanted::Size(mib) => mib == now,
        Wanted::Off(_) => now == 0,
        // `swap on` while the system has chosen a size.
        Wanted::Auto => before == Wanted::Auto && now > 0,
    };
    if is_done {
        return Ok(());
    }
    let result = match swap_change() {
        Ok(()) if now != size_now() || matches!(wanted, Wanted::Auto) => return Ok(()),
        // The pager could not make the file, and has none now.
        Ok(()) => Problem::File,
        Err(errno::ENOMEM) => Problem::Memory,
        Err(errno::EBUSY) => Problem::Busy,
        Err(code) => Problem::Other(code),
    };
    let _ = before.write();
    if matches!(result, Problem::File) {
        let _ = swap_change();
    }
    Err(result)
}

/// Free space on the partition of the file, in MiB.
fn free_on_disk() -> u64 {
    let mut free = 0;
    let _ = fs::partitions(|partition| {
        if partition.path == "/user" {
            free = partition.free_bytes / MIB;
        }
    });
    free
}

enum Problem {
    /// So much would be possible, in MiB.
    Disk(u64),
    Settings(isize),
    File,
    Memory,
    Busy,
    Other(isize),
}

impl core::fmt::Display for Problem {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        match self {
            Self::Disk(most) if *most < LEAST => write!(f, "the disk is too full for a swap file"),
            Self::Disk(most) => write!(f, "the disk has room for {most} MiB at most"),
            Self::Settings(code) => write!(f, "cannot write {WANTED}: error {code}"),
            Self::File => write!(f, "cannot make the file {FILE}"),
            Self::Memory => {
                let [pages, free, ..] = swap_info().map(u64::from);
                let used = (pages - free) * PAGE / MIB;
                write!(
                    f,
                    "nothing has changed: programs have {used} MiB in the swap file, and that does not \
                     fit into the free memory. Close some programs first"
                )
            }
            Self::Busy => write!(f, "somebody else is changing it now"),
            Self::Other(errno::ESRCH) => write!(f, "the pager does not run"),
            Self::Other(errno::EIO) => write!(f, "the disk cannot read all pages; restart soon"),
            Self::Other(code) => write!(f, "error {code}"),
        }
    }
}

fn show(wanted: Wanted) -> c_int {
    let [pages, free, read, written] = swap_info().map(|pages| u64::from(pages) * PAGE);
    let mut out = Out::new(1);
    if pages == 0 {
        let _ = match wanted {
            Wanted::Off(_) => writeln!(out, "Swap is off. Turn it on with: sudo swap on"),
            // A CD, or little room on the disk.
            _ => writeln!(
                out,
                "There is no swap file: the system does not make one here by itself.\n\
                 Choose a size, such as: sudo swap 256"
            ),
        };
        return 0;
    }
    let chosen = match wanted {
        Wanted::Auto => "chosen by the system",
        _ => "chosen by you",
    };
    let _ = writeln!(out, "File:    {FILE}");
    let _ = writeln!(out, "Size:  {}  ({chosen})", Size(pages));
    let _ = writeln!(out, "Used:  {}", Size(pages - free));
    let _ = writeln!(out, "Free:  {}", Size(free));
    let _ = writeln!(
        out,
        "Since the start:{} written,{} read",
        Size(written),
        Size(read)
    );
    0
}
