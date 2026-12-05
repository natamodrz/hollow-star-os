//! Keeps CPUs, memory and disk busy, and shows whether the picture still moves smoothly.

use core::fmt::Write;

use libdelta::delta_abi::{IpcMessage, errno};
use libdelta::{
    Result, Shm, fs, getpid, port_call, port_create, port_recv_timeout, port_reply, println,
    service_lookup, service_register_for_children, spawn_elf, sys_caps, try_wait_pid, uptime_ms,
    vm_allocate,
};
use libdelta_ui::i18n::tr;
use libdelta_ui::{ACCENT, ACCENT_AMBER, Canvas, MUTED, PANEL_ALT, Rect, TEXT, Text, font};

use crate::{Labels, Page, TURN, sine};

const SERVICE: &str = "svc.tests";
const PROGRAM: &str = "/user/desktop/Tests.hsapp/exec";
const MAX_WORKERS: usize = 8;
/// How often a worker reports.
const REPORT_MS: u64 = 250;
const MEMORY: usize = 8 << 20;
const FILE: usize = 256 << 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Job {
    Stop,
    Cpu,
    Memory,
    Disk,
}

impl Job {
    const ALL: [Self; 4] = [Self::Stop, Self::Cpu, Self::Memory, Self::Disk];
}

/// Runs as a worker if the load test has started this process. Returns whether it has.
pub fn work() -> bool {
    let Ok(port) = service_lookup(SERVICE) else {
        return false;
    };
    let mut result = 0u64;
    let (mut memory, mut path) = (None, Text::<40>::default());
    let _ = write!(path, "/user/load-{}.tmp", getpid());
    // The test program may have ended.
    while let Ok(reply) = port_call(port, &IpcMessage::from_bytes(1, &result.to_le_bytes())) {
        let job = Job::ALL.get(usize::from(reply.data[0]));
        let worked = match job {
            Some(Job::Cpu) => Ok(use_cpu()),
            Some(Job::Memory) => use_memory(&mut memory),
            Some(Job::Disk) => use_disk(&path),
            _ => break,
        };
        result = worked.unwrap_or(u64::MAX);
    }
    let _ = fs::remove(&path);
    true
}

/// Repeats something and returns how much was done in a second.
fn measure(mut step: impl FnMut() -> Result<u64>) -> Result<u64> {
    let (start, mut done) = (uptime_ms(), 0);
    loop {
        done += step()?;
        let time = uptime_ms() - start;
        if time >= REPORT_MS {
            return Ok(done * 1000 / time);
        }
    }
}

/// Millions of steps per second.
pub(crate) fn use_cpu() -> u64 {
    let mut value = 1u32;
    let speed = measure(|| {
        for _ in 0..100_000 {
            value ^= value << 13;
            value ^= value >> 17;
            value ^= value << 5;
        }
        core::hint::black_box(value);
        Ok(100_000)
    });
    speed.unwrap_or(0) / 1_000_000
}

/// Writes memory and checks it. Returns MiB per second.
pub(crate) fn use_memory(memory: &mut Option<&'static mut [u32]>) -> Result<u64> {
    let words = match memory {
        Some(words) => words,
        None => {
            let start = vm_allocate(MEMORY / 4096)?;
            // SAFETY: the kernel has just given us this memory, and nothing else uses it.
            memory.insert(unsafe { core::slice::from_raw_parts_mut(start.cast(), MEMORY / 4) })
        }
    };
    let mut seed = uptime_ms() as u32;
    let speed = measure(|| {
        seed = seed.wrapping_mul(0x9E37_79B1) | 1;
        for (word, i) in words.iter_mut().zip(0u32..) {
            *word = i.wrapping_mul(seed);
        }
        core::hint::black_box(&mut *words);
        let mut pairs = words.iter().zip(0u32..);
        match pairs.all(|(word, i)| *word == i.wrapping_mul(seed)) {
            true => Ok(2 * MEMORY as u64),
            false => Err(errno::EIO),
        }
    });
    Ok(speed? >> 20)
}

/// Writes a file and checks it. Returns KiB per second.
pub(crate) fn use_disk(path: &str) -> Result<u64> {
    let mut data = Shm::new(FILE)?;
    let speed = measure(|| {
        data.fill(uptime_ms() as u8);
        fs::write(path, &data)?;
        let read = fs::read(path)?;
        match read.get(..FILE) == Some(&data[..]) {
            true => Ok(2 * FILE as u64),
            false => Err(errno::EIO),
        }
    });
    Ok(speed? >> 10)
}

#[derive(Clone, Copy)]
struct Worker {
    pid: usize,
    job: Job,
    /// Last result. `u64::MAX` means that something went wrong.
    value: u64,
}

pub struct Load {
    port: usize,
    workers: [Option<Worker>; MAX_WORKERS],
    error: Option<isize>,
    last: u64,
    /// Longest time between two pictures, in this and in the previous second.
    pause: [u64; 2],
    second: u64,
}

impl Load {
    pub fn new() -> Result<Self> {
        let port = port_create(16)?;
        service_register_for_children(SERVICE, port)?;
        Ok(Self {
            port,
            workers: [None; MAX_WORKERS],
            error: None,
            last: 0,
            pause: [0; 2],
            second: 0,
        })
    }

    fn start(&mut self, job: Job, count: usize) -> Result<()> {
        let program = fs::read(PROGRAM)?;
        for slot in self.workers.iter_mut().filter(|w| w.is_none()).take(count) {
            let pid = spawn_elf("load", &program)?;
            println!("Load test: {job:?} in process {pid}");
            *slot = Some(Worker { pid, job, value: 0 });
        }
        Ok(())
    }

    /// Takes the results of the workers and tells them what to do next.
    fn answer(&mut self) {
        while let Ok(msg) = port_recv_timeout(self.port, 1) {
            let mut workers = self.workers.iter_mut().flatten();
            let worker = workers.find(|worker| worker.pid as u64 == msg.sender_pid);
            let mut job = Job::Stop;
            if let (Some(worker), Some(value)) = (worker, msg.data.first_chunk()) {
                worker.value = u64::from_le_bytes(*value);
                job = worker.job;
            }
            let _ = port_reply(&msg, &IpcMessage::from_bytes(1, &[job as u8]));
        }
        for slot in &mut self.workers {
            if slot.is_some_and(|worker| {
                !matches!(try_wait_pid(worker.pid), Err(errno::EAGAIN | errno::EPERM))
            }) {
                *slot = None;
            }
        }
    }
}

impl Page for Load {
    fn buttons(&self) -> Labels {
        tr(
            ["+ Processors", "+ Memory", "+ Disk", "Stop"],
            ["+ Procesory", "+ Pamięć", "+ Dysk", "Stop"],
        )
    }

    fn press(&mut self, button: usize) {
        let cpus = sys_caps().map_or(1, |caps| caps.cpu_count.into());
        let started = match button {
            0 => self.start(Job::Cpu, cpus),
            1 => self.start(Job::Memory, 1),
            2 => self.start(Job::Disk, 1),
            _ => {
                let workers = self.workers.iter_mut().flatten();
                workers.for_each(|worker| worker.job = Job::Stop);
                Ok(())
            }
        };
        self.error = started.err();
    }

    fn wait_ms(&self) -> u32 {
        10
    }

    fn draw(&mut self, canvas: &mut Canvas, area: Rect) {
        self.answer();
        let now = uptime_ms();
        // Another page may have been open.
        let pause = now - self.last;
        if pause < 5000 {
            self.pause[0] = self.pause[0].max(pause);
        }
        self.last = now;
        if now - self.second >= 1000 {
            self.pause = [0, self.pause[0]];
            self.second = now;
        }

        let mut text = Text::<80>::default();
        let label = tr("Longest pause of the picture", "Najdłuższa przerwa obrazu");
        let _ = write!(text, "{label}: {} ms", self.pause[1]);
        canvas.text(&font::BOLD, area.x, area.y, &text, ACCENT_AMBER);
        if let Ok(caps) = sys_caps() {
            let (free, all) = (caps.ram_free_bytes >> 20, caps.ram_total_bytes >> 20);
            let mut text = Text::<80>::default();
            let label = tr("Free memory", "Wolna pamięć");
            let _ = write!(text, "{label}: {free} / {all} MiB");
            canvas.text(&font::TEXT, area.x, area.y + 22, &text, TEXT);
        }
        // A ball that should move without stops.
        let track = Rect::new(area.x, area.y + 50, area.w, 16);
        canvas.rounded(track, 8, PANEL_ALT, 255);
        let way = i64::from(track.w - 16);
        let x = (way + way * i64::from(sine(now * TURN / 3000)) / 65_536) / 2;
        canvas.rounded(
            Rect::new(track.x + x as i32, track.y, 16, 16),
            8,
            ACCENT,
            255,
        );

        let mut y = area.y + 82;
        if let Some(error) = self.error {
            let mut text = Text::<100>::default();
            let label = tr("Could not start", "Nie udało się uruchomić");
            let _ = write!(text, "{label} {PROGRAM}: {error}");
            canvas.text(&font::TEXT, area.x, y, &text, ACCENT_AMBER);
            y += 22;
        }
        for worker in self.workers.iter().flatten() {
            let (label, unit) = match worker.job {
                Job::Cpu => (tr("Processor", "Procesor"), "M/s"),
                Job::Memory => (tr("Memory", "Pamięć"), "MiB/s"),
                Job::Disk => (tr("Disk", "Dysk"), "KiB/s"),
                Job::Stop => (tr("Ending…", "Kończenie…"), ""),
            };
            canvas.text(&font::TEXT, area.x, y, label, MUTED);
            let mut text = Text::<40>::default();
            let _ = match worker.value {
                u64::MAX => write!(text, "{}", tr("ERROR", "BŁĄD")),
                value => write!(text, "{value} {unit}"),
            };
            canvas.text(&font::BOLD, area.x + 120, y, &text, TEXT);
            y += 22;
        }
    }
}
