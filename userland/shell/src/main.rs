#![no_std]
#![no_main]

//! Kernel console `star>`: files, programs and work close to the hardware, on the serial port and as
//! the command `star` in the Terminal. Only the head administrator (the first account) comes in.

mod hardware;
mod jobs;
mod login;
mod network;

use jobs::Jobs;
use libdelta::delta_abi::{FORMAT_GPT, FORMAT_MBR, VFS_MAX_PATH, errno};

/// Kinds of partitions, as in `vfs_core`.
const PARTITION_FAT32: u8 = 0x0C;
const PARTITION_DELTAFS: u8 = 0xDF;
use libdelta::{
    fs, power_off, print, println, read_char, reboot, spawn_elf, spawn_elf_with, sys_caps,
};

static HELLO: &[u8] = include_bytes!(env!("PROGRAM_HELLO_APP"));

const HELP: &str = "\
help                 this list
ls [path]            list a directory
cat <path>           show a file
write <path> <text>  create or replace a file
mkdir <path>         create a directory
rm <path>            remove a file or an empty directory
df                   partitions and free space
disks                disks with their names
eject <path>         take out a disk or disc, or disconnect a network drive
connect <address>    network drive in /net: ftp://user:password@host/folder
                     or smb://user:password@host/share
label <path> [name]  give a partition a name
format <path> fat32|deltafs [mbr|gpt] [name]
                     erase a partition, or with a table the whole disk
                     (also /dev/usb/<n> and /dev/sd/<n>)
run <path>           start a program (.hsapp or ELF file)
swap [on|off|<MiB>]  memory on the disk: show it, switch it, change its size
sudo <command>       run a command of /system/bin or a program as administrator
hello                start the built-in program
jobs                 programs running in the background
info                 computer, memory and uptime
echo <text>          print text
net                  network card and addresses
host <name>          address of a computer (DNS)
ping <host> [count]  send echo requests
wget <url> [path]    download over HTTP (to a file, or count the bytes)
ntp [server]         synchronize the clock over NTP (default pool.ntp.org)
update [check] [address] [--restart]
                     install the newest system from GitHub or a USB stick,
                     or only look for it ('check')
reboot               restart the computer
poweroff             switch the computer off
exit                 close the console (the next one asks for the password again)
'run' and 'hello' continue in the background with '&' at the end.

Close to the hardware (numbers are decimal, or hexadecimal with 0x; sizes 1, 2 or 4 bytes).
Writing can stop the computer or damage data:
mem <address> [bytes]         show physical memory
poke <address> <value> [size] write physical memory (4 bytes)
in <port> [size]              read a port (1 byte)
out <port> <value> [size]     write a port (1 byte)
pci                           all PCI devices
pci <bus:dev.fn> [offset] [value]
                              show the settings of a device, read or write 32 bits
msr <number> [value]          read or write a model-specific register
cpuid [leaf] [subleaf]        what the processor says about itself
regs                          control registers
sector <disk> <number>        show a sector of a built-in disk (0 is the first disk)
ps                            all processes
kill <pid>                    end any process but init. Without a part of the system
                              (a driver, the file server) the computer needs a restart
log                           last messages of the kernel
hw                            hardware that the kernel found, and its command line
crash                         stop the system with the crash screen";

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let mut buffer = [0; 160];
    if let Err(code) = login::open(&mut buffer) {
        println!("The kernel console stays closed (error {code})");
        return 1;
    }
    println!("\nHollow Star OS shell. Type 'help' for commands.");
    let mut jobs = Jobs::default();
    loop {
        jobs.report_finished();
        print!("star> ");
        let Ok(line) = read_line(&mut buffer, true) else {
            return 1;
        };
        if matches!(line.trim(), "exit" | "logout") {
            return 0;
        }
        if let Err(code) = run(line.trim(), &mut jobs) {
            println!("{} (error {code})", describe(code));
        }
    }
}

fn run(line: &str, jobs: &mut Jobs) -> libdelta::Result<()> {
    let (line, background) = match line.strip_suffix('&') {
        Some(line) if line.starts_with("run ") || line.starts_with("hello") => (line.trim(), true),
        _ => (line, false),
    };
    let (command, rest) = line.split_once(' ').unwrap_or((line, ""));
    let rest = rest.trim_start();
    match command {
        "" => {}
        "help" => println!("{HELP}"),
        "ls" => print_text(&fs::list(if rest.is_empty() { "/" } else { rest })?),
        "cat" => {
            let data = fs::read(rest)?;
            print_text(&data);
            if data.last().is_some_and(|byte| *byte != b'\n') {
                println!();
            }
        }
        "write" => {
            let (path, text) = rest.split_once(' ').unwrap_or((rest, ""));
            fs::write(path, text.as_bytes())?;
        }
        "mkdir" => fs::make_dir(rest)?,
        "rm" => fs::remove(rest)?,
        "df" => fs::partitions(|partition| {
            let mib = |bytes| bytes / (1024 * 1024);
            let (free, total) = (mib(partition.free_bytes), mib(partition.total_bytes));
            let access = if partition.writable {
                ""
            } else {
                ", read-only"
            };
            let (path, kind) = (partition.path, partition.kind);
            println!("{path}: {free} MiB free of {total} MiB ({kind}{access})");
        })?,
        "disks" => fs::disks(|disk| {
            let mib = |bytes| bytes / (1024 * 1024);
            let (path, name) = (disk.path, disk.name);
            println!("{path}: {name}, {} MiB", mib(disk.total_bytes));
        })?,
        "eject" => fs::eject(rest)?,
        "connect" => network::connect(rest)?,
        "label" => {
            let (path, name) = rest.split_once(' ').unwrap_or((rest, ""));
            fs::set_label(path, name.trim())?;
        }
        "format" => {
            let mut words = rest.splitn(4, ' ');
            let path = words.next().unwrap_or("");
            let kind = match words.next() {
                Some("fat32") => PARTITION_FAT32,
                Some("deltafs") => PARTITION_DELTAFS,
                _ => return Err(errno::EINVAL),
            };
            let (table, name) = match words.next() {
                Some("mbr") => (FORMAT_MBR, words.next().unwrap_or("")),
                Some("gpt") => (FORMAT_GPT, words.next().unwrap_or("")),
                Some(name) => (0, name),
                None => (0, ""),
            };
            fs::format_named(path, table | u64::from(kind), name)?;
        }
        "run" | "sudo" | "update" | "swap" | "swapon" | "swapoff" => {
            // The words after the program are its arguments.
            let (file, arguments) = match command {
                "sudo" => ("/system/bin/sudo", rest),
                "update" => ("/system/bin/update", rest),
                // The command is an argument too.
                "swap" | "swapon" | "swapoff" => ("/system/bin/systools", line),
                _ => rest.split_once(' ').unwrap_or((rest, "")),
            };
            let mut path = PathBuffer::new(file.trim_end_matches('/'))?;
            if fs::stat(path.get())?.is_dir {
                path.push("/exec")?;
            }
            let program = fs::read(path.get())?;
            let name = file.trim_end_matches('/').rsplit('/').next().unwrap_or("");
            let mut info = [0; 512];
            let mut len = 0;
            for word in core::iter::once(file).chain(arguments.split_whitespace()) {
                let place = info.get_mut(len..len + word.len() + 1);
                let place = place.ok_or(errno::EINVAL)?;
                place[..word.len()].copy_from_slice(word.as_bytes());
                len += word.len() + 1;
            }
            // The ends of the arguments and of the (empty) environment.
            len += 2;
            let pid = spawn_elf_with(name, &program, info.get(..len).ok_or(errno::EINVAL)?)?;
            drop(program);
            jobs.started(pid, name, background)?;
        }
        "hello" => jobs.started(spawn_elf("hello", HELLO)?, "hello", background)?,
        "jobs" => {
            jobs.report_finished();
            jobs.list();
        }
        "info" => {
            let caps = sys_caps()?;
            let mib = |bytes| bytes / (1024 * 1024);
            println!("{}, CPUs: {}", caps.board_name_str(), caps.cpu_count);
            let (free, total) = (mib(caps.ram_free_bytes), mib(caps.ram_total_bytes));
            println!("Memory: {free} MiB free of {total} MiB");
            println!("Uptime: {} s", caps.uptime_ms / 1000);
        }
        "echo" => println!("{rest}"),
        "net" => network::status()?,
        "host" => network::host(rest)?,
        "ping" => network::ping(rest)?,
        "wget" => network::wget(rest)?,
        "ntp" => network::ntp(rest)?,
        "reboot" => drop(reboot()?),
        "poweroff" => drop(power_off()?),
        _ if hardware::run(command, rest)? => {}
        _ => println!("Unknown command '{command}'. Type 'help' for commands."),
    }
    Ok(())
}

fn print_text(data: &[u8]) {
    for chunk in data.utf8_chunks() {
        print!("{}", chunk.valid());
        if !chunk.invalid().is_empty() {
            print!("?");
        }
    }
}

fn describe(code: isize) -> &'static str {
    match code {
        errno::ENOENT => "Not found",
        errno::EPERM => "Not allowed",
        errno::EFAULT => "There is nothing at this place",
        errno::ESRCH => "There is no such process",
        errno::EIO => "The disk cannot be read or written",
        errno::ENOMEM => "Not enough memory",
        errno::EINVAL => "Wrong name or argument",
        errno::ENOSYS => "Not supported on this computer",
        errno::ENETUNREACH => "No network",
        errno::ETIMEDOUT => "No answer",
        errno::ECONNREFUSED => "Connection refused",
        errno::ECONNRESET => "Connection reset",
        errno::EHOSTUNREACH => "Computer not reachable",
        -21 => "This is a directory",
        -28 => "The disk is full",
        -30 => "Read-only",
        -39 => "The directory is not empty",
        _ => "Failed",
    }
}

struct PathBuffer {
    bytes: [u8; VFS_MAX_PATH],
    len: usize,
}

impl PathBuffer {
    fn new(path: &str) -> libdelta::Result<Self> {
        let mut buffer = Self {
            bytes: [0; VFS_MAX_PATH],
            len: 0,
        };
        buffer.push(path)?;
        Ok(buffer)
    }

    fn push(&mut self, text: &str) -> libdelta::Result<()> {
        let end = self.len + text.len();
        let place = self.bytes.get_mut(self.len..end).ok_or(errno::EINVAL)?;
        place.copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }

    fn get(&self) -> &str {
        core::str::from_utf8(&self.bytes[..self.len]).unwrap_or("")
    }
}

/// Where the last character starts.
fn character_start(text: &[u8]) -> usize {
    let first = |byte: &u8| byte & 0xC0 != 0x80;
    text.iter().rposition(first).unwrap_or(0)
}

/// Reads a line and shows it while it is typed, unless it is a password. Ignores control characters.
fn read_line(buffer: &mut [u8], shown: bool) -> libdelta::Result<&str> {
    const BACKSPACE: u8 = 8;
    const DELETE: u8 = 127;
    let mut len = 0;
    loop {
        match read_char()? {
            b'\r' | b'\n' => {
                println!();
                return Ok(core::str::from_utf8(&buffer[..len]).unwrap_or(""));
            }
            BACKSPACE | DELETE if len > 0 => {
                len = character_start(&buffer[..len]);
                if shown {
                    print!("\x08 \x08");
                }
            }
            byte @ (b' '..=b'~' | 0x80..) if len < buffer.len() => {
                buffer[len] = byte;
                len += 1;
                // Some characters take several bytes.
                let last = &buffer[character_start(&buffer[..len])..len];
                if shown && let Ok(character) = core::str::from_utf8(last) {
                    print!("{character}");
                }
            }
            _ => {}
        }
    }
}
