#![no_std]
#![no_main]

//! `sudo <command>`: asks Guardian to run one command with the rights of the system, and waits for
//! it. This program has no rights of its own and never sees a password on the desktop, where
//! Guardian asks in its own window. Only on the kernel console `star>`, without a window, it asks for
//! the password itself.

use core::fmt::Write;

use guardian_core::Buffer;
use guardian_core::command::Command;
use guardian_core::files;
use libdelta::delta_abi::{
    GUARDIAN_ASK, GUARDIAN_AWAY, GUARDIAN_BUSY, GUARDIAN_CANCELLED, GUARDIAN_FILES,
    GUARDIAN_NOT_ADMIN, GUARDIAN_NOT_FOUND, GUARDIAN_OK, GUARDIAN_WAIT, GUARDIAN_WRONG, IpcMessage,
    MSG_PIPE_GIVE, START_INFO, START_INFO_MAX, SVC_PIPE, SyscallId, errno, signal,
};
use libdelta::guardian::{self, Reply};
use libdelta::{Result, port_call, print, println, read_char, service_lookup, syscall, wait_pid};
use libdelta_ui::i18n::{polish, tr};
use vfs_core::accounts::PASSWORD_MAX;

const SHELL: &str = "/system/bin/bash";
const FAILED: usize = 1;
const NOT_FOUND: usize = 127;
/// Passwords that may be typed on the console.
const TRIES: usize = 3;
const NOT_A_PROGRAM: i32 = -8;
const A_FOLDER: i32 = -21;

const HELP: &str = "\
sudo <command> [arguments]   run one command as administrator
sudo -s                      start a shell as administrator (every command in it has all rights)
sudo -h                      this text
On the desktop, Guardian asks for the password in its own window, never in the Terminal.";
const HELP_PL: &str = "\
sudo <polecenie> [argumenty] uruchamia jedno polecenie jako administrator
sudo -s                      uruchamia powłokę administratora (każde jej polecenie ma wszystkie prawa)
sudo -h                      ten tekst
Na pulpicie Guardian pyta o hasło we własnym oknie, nigdy w Terminalu.";

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    libdelta_ui::settings::load();
    let info = start_info();
    let Some(own) = Command::read(info) else {
        return usage();
    };
    let (first, options) = match own.rest().next() {
        None => return usage(),
        Some("-h" | "--help") => {
            println!("{}", tr(HELP, HELP_PL));
            return 0;
        }
        Some("-s" | "-i") if own.rest().count() == 1 => (Some(SHELL), 1),
        Some("--") if own.rest().count() > 1 => (None, 1),
        Some(option) if option.starts_with('-') => return usage(),
        Some(_) => (None, 0),
    };
    // The same start, without `sudo` and its options.
    let mut request = Buffer::<START_INFO_MAX>::default();
    let arguments = first.into_iter().chain(own.rest().skip(options));
    let mut written = Ok(());
    for argument in arguments {
        written = written.and_then(|()| write!(request, "{argument}\0"));
    }
    let variables = own.variables();
    written = written.and_then(|()| match variables {
        "" => write!(request, "\0\0"),
        variables => write!(request, "\0{variables}\0\0"),
    });
    if written.is_err() {
        println!(
            "sudo: {}",
            tr("the command is too long", "polecenie jest za długie")
        );
        return FAILED;
    }
    let name = Command::read(request.as_bytes()).map_or("", |command| command.name());
    match run(request.as_bytes()) {
        Ok(reply) if reply.code == GUARDIAN_OK => {
            follow(reply.number() as usize, own.variable("DELTA_FDS"))
        }
        Ok(reply) => explain(&reply, name),
        Err(errno::ENOENT) => {
            let text = tr("Guardian does not run", "Guardian nie działa");
            println!("sudo: {text}");
            FAILED
        }
        Err(code) => {
            println!("sudo: {} {code}", tr("error", "błąd"));
            FAILED
        }
    }
}

fn usage() -> usize {
    println!("{}", tr(HELP, HELP_PL));
    FAILED
}

/// Arguments and variables of this program.
fn start_info() -> &'static [u8] {
    // SAFETY: the kernel maps this page in every program, and nothing ever writes to it.
    let page = unsafe { core::slice::from_raw_parts(START_INFO as *const u8, 4096) };
    let len = u32::from_le_bytes([page[4], page[5], page[6], page[7]]) as usize;
    match &page[..4] {
        b"ARGS" => page[8..].get(..len).unwrap_or(&[]),
        _ => &[],
    }
}

/// Asks Guardian, and on the console for the password.
fn run(info: &[u8]) -> Result<Reply> {
    let mut reply = guardian::run(info, "", "")?;
    if reply.code != GUARDIAN_ASK {
        return Ok(reply);
    }
    let mut name = Buffer::<32>::default();
    let _ = name.write_str(reply.account());
    for left in (0..TRIES).rev() {
        print!("Password: ");
        let mut typed = [0; PASSWORD_MAX];
        let len = read_password(&mut typed)?;
        let answer = match (len, core::str::from_utf8(&typed[..len.unwrap_or(0)])) {
            (None, _) => None,
            (_, Ok(password)) => Some(guardian::run(info, name.as_str(), password)),
            _ => Some(guardian::run(info, name.as_str(), "?")),
        };
        // The password does not stay in memory.
        typed.fill(0);
        core::hint::black_box(&mut typed);
        let Some(answer) = answer else {
            reply.code = GUARDIAN_CANCELLED;
            return Ok(reply);
        };
        reply = answer?;
        if reply.code != GUARDIAN_WRONG {
            break;
        }
        // The last time, the caller says it.
        if left > 0 {
            println!("sudo: {}", tr("wrong password", "złe hasło"));
        }
    }
    Ok(reply)
}

/// Reads a line without showing it. `None` after Ctrl+C.
fn read_password(typed: &mut [u8]) -> Result<Option<usize>> {
    let mut len = 0;
    loop {
        match read_char()? {
            b'\r' | b'\n' => {
                println!();
                return Ok(Some(len));
            }
            3 => {
                println!();
                return Ok(None);
            }
            8 | 127 => {
                // A character may take several bytes.
                while len > 0 {
                    len -= 1;
                    if typed[len] & 0xC0 != 0x80 {
                        break;
                    }
                }
            }
            byte @ (b' '..=b'~' | 0x80..) if len < typed.len() => {
                typed[len] = byte;
                len += 1;
            }
            _ => {}
        }
    }
}

/// Waits for the program and ends like it.
fn follow(pid: usize, files: Option<&str>) -> usize {
    // It alone has its pipes now, so that the others notice when it closes them.
    if let Ok(port) = service_lookup(SVC_PIPE) {
        for (id, writes) in files::passed_ends(files.unwrap_or("")) {
            let [a, b, c, d] = (pid as u32).to_le_bytes();
            let mut give = IpcMessage::from_bytes(MSG_PIPE_GIVE, &[u8::from(writes), a, b, c, d]);
            give.flags = id;
            let _ = port_call(port, &give);
        }
    }
    // Ctrl+C is for the program, which decides itself what to do. It has started, so it does not
    // inherit this.
    let ignored = 1 << signal::INT | 1 << signal::QUIT;
    // SAFETY: no signal is caught, so the kernel gets no address to jump to.
    let _ = unsafe { syscall(SyscallId::SignalSetup, [0, 0, ignored, 0]) };
    loop {
        match wait_pid(pid) {
            Ok(code) => return code,
            Err(errno::EINTR) => {}
            Err(_) => return FAILED,
        }
    }
}

/// Says why nothing runs.
fn explain(reply: &Reply, name: &str) -> usize {
    let number = reply.number() as i32;
    let text = match reply.code {
        GUARDIAN_CANCELLED => tr("not allowed", "nie zezwolono"),
        GUARDIAN_WRONG => tr("wrong password", "złe hasło"),
        GUARDIAN_NOT_ADMIN => tr(
            "only administrators may run commands as administrator",
            "tylko administratorzy mogą uruchamiać polecenia jako administrator",
        ),
        GUARDIAN_BUSY => tr(
            "Guardian asks something else now",
            "Guardian pyta teraz o coś innego",
        ),
        GUARDIAN_AWAY => tr(
            "the screen is locked, or another account is in use",
            "ekran jest zablokowany albo używane jest inne konto",
        ),
        GUARDIAN_FILES => tr(
            "input and output may only be files that you can open yourself",
            "wejściem i wyjściem mogą być tylko pliki, które sam możesz otworzyć",
        ),
        GUARDIAN_WAIT => {
            let seconds = reply.number().div_ceil(1000);
            match polish() {
                true => println!("sudo: za dużo prób, poczekaj {seconds} s"),
                false => println!("sudo: too many tries, wait {seconds} s"),
            }
            return FAILED;
        }
        GUARDIAN_NOT_FOUND => {
            let text = tr("command not found", "nie znaleziono polecenia");
            println!("sudo: {name}: {text}");
            return NOT_FOUND;
        }
        _ if number == NOT_A_PROGRAM => tr(
            "this is not a program (for a script: sudo bash <file>)",
            "to nie jest program (dla skryptu: sudo bash <plik>)",
        ),
        _ if number == A_FOLDER => tr("this is a folder", "to jest folder"),
        _ => {
            println!("sudo: {name}: {} {number}", tr("error", "błąd"));
            return FAILED;
        }
    };
    println!("sudo: {text}");
    FAILED
}
