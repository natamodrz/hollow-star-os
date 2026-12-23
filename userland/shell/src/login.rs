//! Who may use the console: the file server checks the name and password of the head administrator
//! and tells the kernel to let this process in.

use libdelta::delta_abi::errno;
use libdelta::{Result, fs, print, println, sleep};

use crate::read_line;

/// Returns when the console is open.
pub fn open(buffer: &mut [u8]) -> Result<()> {
    // Before the first account there is nobody to ask for.
    if fs::open_console("", "").is_ok() {
        return Ok(());
    }
    println!("\nKernel console, for the head administrator (the first account).");
    loop {
        print!("star login: ");
        let mut name = [0; 32];
        let typed = read_line(buffer, true)?.trim();
        if typed.is_empty() {
            continue;
        }
        let Some(place) = name.get_mut(..typed.len()) else {
            println!("Wrong name or password");
            continue;
        };
        place.copy_from_slice(typed.as_bytes());
        let len = typed.len();
        print!("Password: ");
        let password = read_line(buffer, false)?;
        let name = core::str::from_utf8(&name[..len]).unwrap_or("");
        let answer = fs::open_console(name, password);
        buffer.fill(0);
        core::hint::black_box(&mut *buffer);
        match answer {
            Ok(()) => return Ok(()),
            Err(errno::EACCES) => {
                println!("Wrong name or password, or not the head administrator");
                sleep(1000);
            }
            Err(errno::EAGAIN) => println!("Too many wrong passwords. Wait up to a minute."),
            Err(errno::EPERM) => println!(
                "This account has no password. Set one in Settings > Accounts, then log in here."
            ),
            Err(code) => return Err(code),
        }
    }
}
