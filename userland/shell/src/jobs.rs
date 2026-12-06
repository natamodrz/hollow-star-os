//! Programs running in the background.

use libdelta::delta_abi::{errno, signal};
use libdelta::{Result, println, try_wait_pid, wait_pid};

const MAX_JOBS: usize = 8;
const MAX_NAME: usize = 24;

#[derive(Clone, Copy)]
struct Job {
    pid: usize,
    name: [u8; MAX_NAME],
    len: usize,
}

impl Job {
    fn name(&self) -> &str {
        core::str::from_utf8(&self.name[..self.len]).unwrap_or("")
    }
}

#[derive(Default)]
pub struct Jobs([Option<Job>; MAX_JOBS]);

impl Jobs {
    /// Waits for a new program, or remembers it if it runs in the background.
    pub fn started(&mut self, pid: usize, name: &str, background: bool) -> Result<()> {
        let free = self.0.iter().position(Option::is_none);
        let Some(slot) = free.filter(|_| background) else {
            if background {
                println!("Too many background programs, waiting for this one");
            }
            let code = wait_pid(pid)?;
            match code & signal::SIGNALED {
                0 => println!("Exit code {code}"),
                _ => println!("Ended by signal {}", code & 0xFF),
            }
            return Ok(());
        };
        let name = &name[..name.floor_char_boundary(MAX_NAME)];
        let mut job = Job {
            pid,
            name: [0; MAX_NAME],
            len: name.len(),
        };
        job.name[..name.len()].copy_from_slice(name.as_bytes());
        self.0[slot] = Some(job);
        println!("[{}] {name} (process {pid})", slot + 1);
        Ok(())
    }

    /// Prints and forgets programs that ended.
    pub fn report_finished(&mut self) {
        for (i, slot) in self.0.iter_mut().enumerate() {
            let Some(job) = slot else { continue };
            match try_wait_pid(job.pid) {
                Err(errno::EAGAIN) => continue,
                Ok(code) => println!("[{}] {} ended with code {code}", i + 1, job.name()),
                Err(_) => println!("[{}] {} ended", i + 1, job.name()),
            }
            *slot = None;
        }
    }

    pub fn list(&self) {
        for (i, job) in self.0.iter().enumerate() {
            if let Some(job) = job {
                println!("[{}] {} (process {})", i + 1, job.name(), job.pid);
            }
        }
    }
}
