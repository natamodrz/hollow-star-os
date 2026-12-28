//! What `/proc` says about running programs and the computer, laid out as on Linux, so that
//! programs from there (`htop` and others) can read it.

use core::fmt::Write;

use delta_abi::{FOREIGN_PREFIX, LOAD_ONE, ProcessStatus, START_INFO_MAX};

use crate::Text;
use crate::accounts;
use crate::disk::{Error, Result};

/// Timer ticks in a second, also the unit of times in `/proc`.
const TICKS: u64 = 100;
const PAGE_KIB: u64 = 4;
/// Priority of usual programs, which Linux calls `nice` 0.
const USUAL_PRIORITY: i32 = 10;
/// The first priority for sound and similar work.
const REALTIME: i32 = 100;

/// Files in the folder of each program.
const FILES: [&str; 7] = [
    "cmdline", "comm", "environ", "io", "stat", "statm", "status",
];
/// Files about the computer.
const COMPUTER: [&str; 8] = [
    "cpuinfo",
    "diskstats",
    "filesystems",
    "loadavg",
    "meminfo",
    "stat",
    "swaps",
    "uptime",
];
const NAMES: [(&str, &str); 4] = [
    ("sys/kernel/hostname", "hollow-star"),
    ("sys/kernel/osrelease", env!("CARGO_PKG_VERSION")),
    ("sys/kernel/ostype", "HollowStar"),
    ("sys/kernel/pid_max", "4194304"),
];

/// The computer as a whole.
#[derive(Debug, Clone, Copy, Default)]
pub struct Machine {
    pub ram_total: u64,
    pub ram_free: u64,
    /// Bytes in the swap file, `0` without one.
    pub swap_total: u64,
    pub swap_free: u64,
    pub uptime_ms: u64,
    /// When the system started, in seconds since 1970.
    pub started: i64,
    pub cpus: usize,
    /// Timer ticks in which each processor had work.
    pub busy: [u64; 8],
    /// See [`delta_abi::SyscallId::CpuTimes`].
    pub load: [u32; 4],
}

/// What a program has read and written so far, `/proc/<pid>/io`.
#[derive(Debug, Clone, Copy, Default)]
pub struct FileUse {
    /// Bytes that it read from files, also from memory, and wrote to them.
    pub chars_read: u64,
    pub chars_written: u64,
    /// How often.
    pub reads: u64,
    pub writes: u64,
    /// Bytes that the disks read and wrote for it.
    pub read: u64,
    pub written: u64,
}

/// What a disk has done so far, in requests, sectors and milliseconds.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiskUse {
    pub reads: u64,
    pub read: u64,
    pub read_ms: u64,
    pub writes: u64,
    pub written: u64,
    pub write_ms: u64,
}

/// What a processor says about itself.
#[derive(Debug, Clone, Copy)]
pub struct Processor {
    pub maker: [u8; 12],
    pub name: [u8; 48],
    pub family: u32,
    pub model: u32,
    pub stepping: u32,
}

impl Default for Processor {
    fn default() -> Self {
        Self {
            maker: [0; 12],
            name: [0; 48],
            family: 0,
            model: 0,
            stepping: 0,
        }
    }
}

/// Where the answers come from: the kernel, or made-up ones in tests.
pub trait Kernel {
    /// Calls `visit` with the number of each running program.
    fn programs(&self, visit: &mut dyn FnMut(u32));
    /// One program, and with room in `start` its arguments and variables, of the returned length.
    fn program(&self, pid: u32, start: &mut [u8]) -> Option<(ProcessStatus, usize)>;
    fn machine(&self) -> Machine;
    /// What a running program has read and written.
    fn files(&self, pid: u32) -> FileUse;
    /// Calls `visit` with each disk.
    fn disks(&self, visit: &mut dyn FnMut(DiskUse));
    fn processor(&self) -> Processor;
}

/// Who reads.
#[derive(Debug, Clone, Copy, Default)]
pub struct Reader {
    pub pid: u32,
    /// Its user number, 0 = the system.
    pub user: u32,
}

fn name_of(status: &ProcessStatus) -> &str {
    let len = usize::from(status.name_len).min(status.name.len());
    str::from_utf8(&status.name[..len]).unwrap_or("?")
}

/// The name of a program as `reader` sees it. Programs made for Linux know each other by the names
/// they have there, of at most 15 bytes.
fn name_for<'a>(kernel: &dyn Kernel, status: &'a ProcessStatus, reader: Reader) -> &'a str {
    let name = name_of(status);
    let Some(short) = name.strip_prefix(FOREIGN_PREFIX) else {
        return name;
    };
    let same = |(reader, _): (ProcessStatus, usize)| name_of(&reader).starts_with(FOREIGN_PREFIX);
    match kernel.program(reader.pid, &mut []).is_some_and(same) {
        true => short.get(..15).unwrap_or(short),
        false => name,
    }
}

/// The arguments of a program made for Linux, without those of `lin-compat`: it is started as
/// `linux -0 <first argument> <file> ...`, or as `linux -n <script> <interpreter> ...`. Our programs
/// find its name in front, those for Linux what it calls itself.
fn foreign_arguments(name: &str, arguments: &[u8], text: &mut Text) {
    let mut words = arguments.split_inclusive(|byte| *byte == 0);
    words.next();
    let mut after = words.clone();
    let kind = after.next();
    let (one, two) = (after.next(), after.next());
    let first = match kind {
        Some(b"-0\0") => one,
        Some(b"-n\0") => two,
        _ => None,
    };
    if first.is_some() {
        words = after;
    }
    let first = first.filter(|_| !name.starts_with(FOREIGN_PREFIX));
    match first {
        Some(first) => text.bytes(first),
        None => {
            let _ = write!(text, "{name}\0");
        }
    }
    words.for_each(|word| text.bytes(word));
}

/// The program that `folder` stands for.
fn number(folder: &str, reader: Reader) -> Option<u32> {
    match folder {
        "self" => Some(reader.pid),
        _ if folder.starts_with(['0', '+']) => None,
        _ => folder.parse().ok(),
    }
}

/// The folder of a program for the one of its first thread, `<pid>/task/<pid>`, which has the same
/// files. The kernel does not number the other threads for programs.
fn first_thread(path: &str, reader: Reader) -> Option<(&str, &str)> {
    let (folder, rest) = path.split_once("/task/")?;
    let (thread, file) = rest.split_once('/').unwrap_or((rest, ""));
    (number(thread, reader)? == number(folder, reader)?).then_some((folder, file))
}

/// The program whose folder or file `path` is, if it runs.
pub fn program(kernel: &dyn Kernel, path: &str, reader: Reader) -> Option<(u32, ProcessStatus)> {
    let pid = number(path.split('/').next()?, reader)?;
    Some((pid, kernel.program(pid, &mut [])?.0))
}

/// Whether `path` (inside `/proc`) is a folder.
pub fn is_folder(kernel: &dyn Kernel, path: &str, reader: Reader) -> bool {
    match path {
        "sys" | "sys/kernel" => true,
        _ if path.contains("/task/") => first_thread(path, reader).is_some_and(|(folder, file)| {
            file.is_empty() && program(kernel, folder, reader).is_some()
        }),
        _ if path.ends_with("/task") => program(kernel, path, reader).is_some_and(|(pid, _)| {
            // Not a folder that is called `task` somewhere below.
            path.split_once('/').is_some_and(|(_, rest)| rest == "task") && pid != 0
        }),
        _ => !path.contains('/') && program(kernel, path, reader).is_some(),
    }
}

/// Lists a folder inside `/proc`, or adds to the list of `/proc` itself (`path` is empty).
pub(crate) fn list(kernel: &dyn Kernel, path: &str, reader: Reader, text: &mut Text) -> Result<()> {
    let files: &[&str] = match path {
        "" => {
            kernel.programs(&mut |pid| {
                let _ = writeln!(text, "[DIR]  {pid}/");
            });
            let _ = write!(text, "[DIR]  self/\n[DIR]  sys/\n");
            &COMPUTER
        }
        "sys" => {
            let _ = writeln!(text, "[DIR]  kernel/");
            &[]
        }
        "sys/kernel" => {
            for (name, _) in NAMES {
                let _ = writeln!(text, "[PROC] {}", &name["sys/kernel/".len()..]);
            }
            &[]
        }
        _ if !is_folder(kernel, path, reader) => return Err(Error::NotFound),
        _ if path.ends_with("/task") => {
            if let Some((pid, _)) = program(kernel, path, reader) {
                let _ = writeln!(text, "[DIR]  {pid}/");
            }
            &[]
        }
        _ => {
            if !path.contains('/') {
                let _ = writeln!(text, "[DIR]  task/");
            }
            &FILES
        }
    };
    for name in files {
        let _ = writeln!(text, "[PROC] {name}");
    }
    Ok(())
}

/// Writes the file `path` (inside `/proc`).
pub(crate) fn file(kernel: &dyn Kernel, path: &str, reader: Reader, text: &mut Text) -> Result<()> {
    if let Some((_, value)) = NAMES.iter().find(|(name, _)| *name == path) {
        let _ = writeln!(text, "{value}");
        return Ok(());
    }
    if let Some((folder, name)) = path.split_once('/') {
        let (folder, name) = first_thread(path, reader).unwrap_or((folder, name));
        let pid = number(folder, reader).ok_or(Error::NotFound)?;
        return program_file(kernel, pid, name, reader, text);
    }
    match path {
        "cpuinfo" => processors(kernel, text),
        "diskstats" => {
            let mut letter = b'a';
            kernel.disks(&mut |disk| {
                let busy = disk.read_ms + disk.write_ms;
                let _ = writeln!(
                    text,
                    "{:4} {:7} sd{} {} 0 {} {} {} 0 {} {} 0 {busy} {busy}",
                    8,
                    u32::from(letter - b'a') * 16,
                    char::from(letter),
                    disk.reads,
                    disk.read,
                    disk.read_ms,
                    disk.writes,
                    disk.written,
                    disk.write_ms
                );
                letter = (letter + 1).min(b'z');
            });
        }
        "filesystems" => {
            let _ = write!(text, "nodev\tproc\n\tdeltafs\n\tvfat\n\text2\n\tiso9660\n");
        }
        "loadavg" => load(kernel, text),
        "meminfo" => memory(&kernel.machine(), text),
        "stat" => times(kernel, text),
        "swaps" => {
            let machine = kernel.machine();
            let _ = writeln!(text, "Filename\t\t\t\tType\t\tSize\t\tUsed\t\tPriority");
            if machine.swap_total > 0 {
                let size = machine.swap_total / 1024;
                let used = size - machine.swap_free / 1024;
                let name = accounts::SWAP;
                let _ = writeln!(
                    text,
                    "{name}                             file\t\t{size}\t\t{used}\t\t-2"
                );
            }
        }
        "uptime" => {
            let machine = kernel.machine();
            let up = machine.uptime_ms / 10;
            let idle: u64 = (0..machine.cpus).map(|cpu| idle_ticks(&machine, cpu)).sum();
            let _ = writeln!(
                text,
                "{}.{:02} {}.{:02}",
                up / 100,
                up % 100,
                idle / TICKS,
                idle % TICKS
            );
        }
        _ => return Err(Error::NotFound),
    }
    Ok(())
}

fn idle_ticks(machine: &Machine, cpu: usize) -> u64 {
    let busy = machine.busy.get(cpu).copied().unwrap_or(0);
    (machine.uptime_ms * TICKS / 1000).saturating_sub(busy)
}

/// The kernel does not tell its own work from that of programs, so all of it is `user`.
fn times(kernel: &dyn Kernel, text: &mut Text) {
    let machine = kernel.machine();
    let cpus = 0..machine.cpus.min(machine.busy.len());
    let busy: u64 = machine.busy[cpus.clone()].iter().sum();
    let idle: u64 = cpus.clone().map(|cpu| idle_ticks(&machine, cpu)).sum();
    let _ = writeln!(text, "cpu  {busy} 0 0 {idle} 0 0 0 0 0 0");
    for cpu in cpus {
        let (busy, idle) = (machine.busy[cpu], idle_ticks(&machine, cpu));
        let _ = writeln!(text, "cpu{cpu} {busy} 0 0 {idle} 0 0 0 0 0 0");
    }
    let mut last = 0;
    kernel.programs(&mut |pid| last = last.max(pid));
    let _ = writeln!(text, "btime {}\nprocesses {last}", machine.started);
    let _ = writeln!(text, "procs_running {}\nprocs_blocked 0", machine.load[3]);
}

fn load(kernel: &dyn Kernel, text: &mut Text) {
    let load = kernel.machine().load;
    for average in &load[..3] {
        // Rounded to the nearest hundredth.
        let hundredths = (average * 100 + LOAD_ONE / 2) / LOAD_ONE;
        let _ = write!(text, "{}.{:02} ", hundredths / 100, hundredths % 100);
    }
    let (mut threads, mut last) = (0, 0);
    kernel.programs(&mut |pid| {
        last = last.max(pid);
        threads += kernel
            .program(pid, &mut [])
            .map_or(0, |(status, _)| status.threads);
    });
    let _ = writeln!(text, "{}/{threads} {last}", load[3]);
}

fn memory(machine: &Machine, text: &mut Text) {
    let (total, free) = (machine.ram_total / 1024, machine.ram_free / 1024);
    let lines = [
        ("MemTotal", total),
        ("MemFree", free),
        ("MemAvailable", free),
        ("Buffers", 0),
        ("Cached", 0),
        ("SwapCached", 0),
        ("SwapTotal", machine.swap_total / 1024),
        ("SwapFree", machine.swap_free / 1024),
        ("Shmem", 0),
        ("SReclaimable", 0),
    ];
    for (name, size) in lines {
        // The colon belongs to the name, and the numbers end in one column.
        let _ = writeln!(text, "{name}:{size:>width$} kB", width = 23 - name.len());
    }
}

fn processors(kernel: &dyn Kernel, text: &mut Text) {
    let processor = kernel.processor();
    let clean = |bytes| {
        let bytes = <[u8]>::split(bytes, |b| *b == 0).next().unwrap_or(&[]);
        str::from_utf8(bytes).unwrap_or("").trim()
    };
    for number in 0..kernel.machine().cpus {
        let _ = write!(
            text,
            "processor\t: {number}\nvendor_id\t: {}\ncpu family\t: {}\nmodel\t\t: {}\n\
             model name\t: {}\nstepping\t: {}\n\n",
            clean(&processor.maker),
            processor.family,
            processor.model,
            clean(&processor.name),
            processor.stepping
        );
    }
}

fn program_file(
    kernel: &dyn Kernel,
    pid: u32,
    file: &str,
    reader: Reader,
    text: &mut Text,
) -> Result<()> {
    if !FILES.contains(&file) {
        return Err(Error::NotFound);
    }
    let mut start = [0; START_INFO_MAX];
    let wanted = match file {
        "cmdline" | "environ" => START_INFO_MAX,
        _ => 0,
    };
    let (mut status, len) = kernel
        .program(pid, &mut start[..wanted])
        .ok_or(Error::NotFound)?;
    // It waits for this answer only, and sees itself running, as on Linux.
    if pid == reader.pid {
        status.state = b'R';
    }
    let name = name_for(kernel, &status, reader);
    // Arguments, an empty one, variables, an empty one.
    let start = &start[..len];
    let split = match start.first() {
        None | Some(0) => 0,
        Some(_) => start
            .windows(2)
            .position(|pair| pair == [0, 0])
            .map_or(start.len(), |place| place + 1),
    };
    let (arguments, variables) = start.split_at(split);

    let priority = status.priority as i32;
    let realtime = (priority - REALTIME + 1).max(0);
    let nice = match realtime {
        0 => (USUAL_PRIORITY - priority).clamp(-20, 19),
        _ => 0,
    };
    let kib = u64::from(status.memory_kib);
    match file {
        "comm" => {
            let _ = writeln!(text, "{name}");
        }
        // Programs of the system get no arguments, but have a name too.
        "cmdline" if arguments.is_empty() => {
            let _ = write!(text, "{name}\0");
        }
        "cmdline" if name_of(&status).starts_with(FOREIGN_PREFIX) => {
            foreign_arguments(name, arguments, text);
        }
        "cmdline" => text.bytes(arguments),
        // May hold secrets.
        "environ" if reader.user != 0 && reader.user != status.user => {
            return Err(Error::Denied);
        }
        "environ" => {
            let variables = variables.strip_prefix(&[0]).unwrap_or(variables);
            text.bytes(variables.strip_suffix(&[0]).unwrap_or(variables));
        }
        // Tells how long passwords are, for example.
        "io" if reader.user != 0 && reader.user != status.user => return Err(Error::Denied),
        "io" => {
            let used = kernel.files(pid);
            let lines = [
                ("rchar", used.chars_read),
                ("wchar", used.chars_written),
                ("syscr", used.reads),
                ("syscw", used.writes),
                ("read_bytes", used.read),
                ("write_bytes", used.written),
                ("cancelled_write_bytes", 0),
            ];
            for (name, number) in lines {
                let _ = writeln!(text, "{name}: {number}");
            }
        }
        "statm" => {
            let pages = kib / PAGE_KIB;
            let _ = writeln!(text, "{pages} {pages} 0 0 0 {pages} 0");
        }
        "status" => {
            let state = match status.state {
                b'R' => "R (running)",
                b'T' => "T (stopped)",
                _ => "S (sleeping)",
            };
            let (parent, user) = (status.parent, status.user);
            let _ = write!(
                text,
                "Name:\t{name}\nState:\t{state}\nTgid:\t{pid}\nPid:\t{pid}\nPPid:\t{parent}\n\
                 Uid:\t{user}\t{user}\t{user}\t{user}\nGid:\t0\t0\t0\t0\n\
                 VmSize:\t{kib:>8} kB\nVmRSS:\t{kib:>8} kB\nThreads:\t{}\n",
                status.threads
            );
        }
        // Fields as in proc(5); those that the kernel does not know are 0.
        _ => {
            let (parent, group) = (status.parent, status.group);
            let shown = match realtime {
                0 => 20 + nice,
                _ => -1 - realtime,
            };
            let _ = write!(
                text,
                "{pid} ({name}) {} {parent} {group} {group} 0 -1 0 0 0 0 0 ",
                char::from(status.state)
            );
            let _ = write!(
                text,
                "{} 0 0 0 {shown} {nice} {} 0 {} {} {} ",
                status.ticks,
                status.threads,
                status.started,
                kib * 1024,
                kib / PAGE_KIB
            );
            let _ = writeln!(
                text,
                "4294967295 0 0 0 0 0 0 0 0 0 0 0 0 17 {} {realtime} {} 0 0 0 0 0 0 0 0 0 0 0",
                status.cpu,
                u32::from(realtime > 0)
            );
        }
    }
    Ok(())
}
