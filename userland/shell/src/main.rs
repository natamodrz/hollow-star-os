#![no_std]
#![no_main]

//! Text shell on the serial console. There is no file system yet, so it only runs programs built
//! into it.

use libdelta::{print, println, read_char, reboot, spawn_elf, sys_caps, wait_pid};

static HELLO: &[u8] = include_bytes!(env!("PROGRAM_HELLO_APP"));

const HELP: &str = "\
help         this list
hello        start a program in its own process
info         computer, memory and uptime
echo <text>  print text
reboot       restart the computer";

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    println!("\nHollow Star OS shell. Type 'help' for commands.");
    let mut buffer = [0; 80];
    loop {
        print!("star> ");
        let Ok(line) = read_line(&mut buffer) else {
            return 1;
        };
        if let Err(code) = run(line.trim()) {
            println!("Error {code}");
        }
    }
}

fn run(line: &str) -> libdelta::Result<()> {
    let (command, rest) = line.split_once(' ').unwrap_or((line, ""));
    match command {
        "" => {}
        "help" => println!("{HELP}"),
        "hello" => {
            let code = wait_pid(spawn_elf("hello", HELLO)?)?;
            println!("Exit code {code}");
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
        "reboot" => drop(reboot()?),
        _ => println!("Unknown command '{command}'. Type 'help' for commands."),
    }
    Ok(())
}

/// Reads a line and shows it while it is typed. Ignores everything but printable ASCII.
fn read_line(buffer: &mut [u8]) -> libdelta::Result<&str> {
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
                len -= 1;
                print!("\x08 \x08");
            }
            byte @ b' '..=b'~' if len < buffer.len() => {
                buffer[len] = byte;
                len += 1;
                print!("{}", byte as char);
            }
            _ => {}
        }
    }
}
