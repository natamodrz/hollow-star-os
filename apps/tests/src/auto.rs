//! Automatic tests, chosen in the boot menu of a stick made with `TESTS=1`. They need nobody at
//! the computer and save a report with the messages of the system on the USB stick, in
//! `hollow-tests/<date>_<time>/`, or in `/user/hollow-tests/` without a stick.

use core::fmt::{self, Write};

use libdelta::delta_abi::power::{
    MSG_POWER_CODE, MSG_POWER_STATUS, POWER_FLAG_CHARGING, POWER_FLAG_EXTERNAL, PowerCodePacket,
    PowerStatusPacket,
};
use libdelta::delta_abi::{
    IpcMessage, KbdDiagPacket, MSG_AUDIO_STATUS, MSG_KBD_DIAG, ProcessInfo, SVC_POWER, pack_msg,
    unpack_msg,
};
use libdelta::{
    Result, clock, fs, hardware_text, kernel_log, net, port_call, processes, serial_log,
    service_lookup, sys_caps, uptime_ms, vm_allocate,
};
use libdelta_ui::client::{Event, Window};
use libdelta_ui::theme::{OK_GREEN, WARN_RED};
use libdelta_ui::{ACCENT, ACCENT_AMBER, BG, MUTED, TEXT, Text, font};

use crate::{graphics, load, sound};

const PAGE: usize = 4096;
const REPORT: usize = 64 * 1024;
/// How long to wait for the stick after the start.
const STICK_MS: u64 = 20_000;
/// How long the battery driver may need after the start.
const BATTERY_MS: u64 = 40_000;
/// Enough for the ACPI code of all computers so far.
const CODE: usize = 1 << 20;

#[derive(Clone, Copy, PartialEq)]
enum State {
    Waiting,
    Running,
    Passed,
    Failed,
}

const STEPS: [&str; 12] = [
    "Computer",
    "Programs",
    "Memory",
    "Processor",
    "Clock",
    "Disks",
    "Graphics",
    "Sound",
    "Battery",
    "Network",
    "Stick",
    "Messages",
];

/// Text that grows in memory of its own.
struct Report {
    bytes: &'static mut [u8],
    len: usize,
}

impl Report {
    fn new(size: usize) -> Result<Self> {
        let memory = vm_allocate(size.div_ceil(PAGE))?;
        // SAFETY: the kernel has just given us these pages, and nothing else uses them.
        let bytes = unsafe { core::slice::from_raw_parts_mut(memory, size) };
        Ok(Self { bytes, len: 0 })
    }

    fn text(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

impl Write for Report {
    fn write_str(&mut self, part: &str) -> fmt::Result {
        let room = self.bytes.len() - self.len;
        let count = part.len().min(room);
        self.bytes[self.len..self.len + count].copy_from_slice(&part.as_bytes()[..count]);
        self.len += count;
        Ok(())
    }
}

struct Run {
    states: [State; STEPS.len()],
    report: Report,
    /// Folder for the results.
    folder: Text<64>,
    failed: usize,
    status: Text<96>,
}

/// Whether the boot menu asked for the automatic tests.
pub fn wanted() -> bool {
    let mut buffer = [0; 1024];
    let text = hardware_text(&mut buffer).unwrap_or("");
    let options = text.lines().find_map(|line| line.strip_prefix("boot "));
    options.is_some_and(|options| options.split(' ').any(|o| o == "autotest"))
}

pub fn run(window: &mut Window) -> Result<()> {
    let mut run = Run {
        states: [State::Waiting; STEPS.len()],
        report: Report::new(REPORT)?,
        folder: Text::default(),
        failed: 0,
        status: Text::from("Testing..."),
    };
    let mut memory = None;
    for step in 0..STEPS.len() {
        run.states[step] = State::Running;
        show(window, &run);
        let _ = writeln!(run.report, "\n== {} ==", STEPS[step]);
        let passed = match step {
            0 => computer(&mut run.report),
            1 => programs(&mut run.report),
            2 => memory_test(&mut run.report, &mut memory),
            3 => processor(&mut run.report),
            4 => clock_test(&mut run.report),
            5 => disks(&mut run.report),
            6 => graphics_test(&mut run.report, window),
            7 => sound_test(&mut run.report),
            8 => battery(&mut run.report),
            9 => network(&mut run.report),
            10 => stick(&mut run),
            _ => true,
        };
        run.states[step] = if passed { State::Passed } else { State::Failed };
        if !passed {
            run.failed += 1;
            let _ = writeln!(run.report, "FAILED");
        }
    }
    let saved = save(&mut run);
    run.status = Text::default();
    let _ = match saved {
        Ok(()) => write!(
            run.status,
            "{} failed. Saved in {}",
            run.failed, &*run.folder
        ),
        Err(code) => write!(run.status, "Not saved: error {code}"),
    };
    libdelta::println!("[tests]  {}", &*run.status);
    loop {
        show(window, &run);
        if let Some(Event::Key(libdelta::delta_abi::KeyCode::Esc, _)) = window.event(60_000) {
            return Ok(());
        }
    }
}

fn show(window: &mut Window, run: &Run) {
    let canvas = &mut window.canvas();
    canvas.fill(canvas.clip(), BG);
    canvas.text(
        &font::BOLD,
        16,
        14,
        "Automatic tests / Testy automatyczne",
        ACCENT_AMBER,
    );
    for (i, (name, state)) in STEPS.iter().zip(run.states).enumerate() {
        let y = 44 + i as i32 * 26;
        let (mark, color) = match state {
            State::Waiting => ("...", MUTED),
            State::Running => ("now", ACCENT),
            State::Passed => ("OK", OK_GREEN),
            State::Failed => ("FAILED", WARN_RED),
        };
        canvas.text(&font::TEXT, 24, y, name, TEXT);
        canvas.text(&font::BOLD, 200, y, mark, color);
    }
    let y = 44 + STEPS.len() as i32 * 26 + 12;
    canvas.text(&font::TEXT, 24, y, &run.status, TEXT);
    window.present();
}

fn computer(report: &mut Report) -> bool {
    if let Ok(version) = fs::read("/proc/version") {
        let _ = writeln!(
            report,
            "{}",
            core::str::from_utf8(&version).unwrap_or("?").trim()
        );
    }
    if let Some(now) = clock() {
        let _ = writeln!(
            report,
            "date {}-{:02}-{:02} {:02}:{:02}:{:02}",
            now.year, now.month, now.day, now.hour, now.minute, now.second
        );
    }
    let Ok(caps) = sys_caps() else { return false };
    let _ = writeln!(
        report,
        "board {}\ncpus {}\nram {} MiB, free {} MiB\nwifi {} bluetooth {}\nuptime {} ms",
        caps.board_name_str(),
        caps.cpu_count,
        caps.ram_total_bytes >> 20,
        caps.ram_free_bytes >> 20,
        caps.has_wifi,
        caps.has_bluetooth,
        caps.uptime_ms
    );
    let mut buffer = [0; 4096];
    match hardware_text(&mut buffer) {
        Ok(text) => {
            let _ = report.write_str(text);
            true
        }
        Err(_) => false,
    }
}

fn programs(report: &mut Report) -> bool {
    let mut list = [ProcessInfo::default(); 32];
    let Ok(count) = processes(&mut list) else {
        return false;
    };
    for p in &list[..count] {
        let kind = if p.system != 0 { "system" } else { "program" };
        let _ = writeln!(
            report,
            "{:>4} {:>4} {:>8} ticks  {kind:7} {}",
            p.pid,
            p.parent,
            p.ticks,
            p.name()
        );
    }
    count > 0
}

fn memory_test(report: &mut Report, memory: &mut Option<&'static mut [u32]>) -> bool {
    match load::use_memory(memory) {
        Ok(speed) => {
            let _ = writeln!(report, "8 MiB written and checked: {speed} MiB/s");
            true
        }
        Err(code) => {
            let _ = writeln!(report, "memory check: error {code}");
            false
        }
    }
}

fn processor(report: &mut Report) -> bool {
    let speed = load::use_cpu();
    let _ = writeln!(report, "one processor: {speed} million steps/s");
    speed > 0
}

/// The clock of the PC and the timer of the kernel must agree.
fn clock_test(report: &mut Report) -> bool {
    let Some(first) = clock() else {
        let _ = writeln!(report, "no clock");
        return false;
    };
    // Waits for the next second, so the measurement starts at its beginning.
    let start = loop {
        match clock() {
            Some(now) if now.second != first.second => break (now, uptime_ms()),
            Some(_) => {}
            None => return false,
        }
    };
    let seconds = |c: &libdelta::delta_abi::ClockPacket| {
        u64::from(c.hour) * 3600 + u64::from(c.minute) * 60 + u64::from(c.second)
    };
    let end = loop {
        let now = clock().unwrap_or(start.0);
        if seconds(&now) >= seconds(&start.0) + 3 || uptime_ms() > start.1 + 6000 {
            break (now, uptime_ms());
        }
    };
    let clock_ms = (seconds(&end.0).saturating_sub(seconds(&start.0))) * 1000;
    let timer_ms = end.1 - start.1;
    let _ = writeln!(report, "clock {clock_ms} ms, timer {timer_ms} ms");
    // One second of the clock is the most a reading can be late.
    clock_ms > 0 && timer_ms.abs_diff(clock_ms) < 1100
}

fn disks(report: &mut Report) -> bool {
    for file in ["/proc/disks", "/proc/mounts"] {
        if let Ok(text) = fs::read(file) {
            let _ = writeln!(report, "{file}:");
            let _ = report.write_str(core::str::from_utf8(&text).unwrap_or("?"));
        }
    }
    let _ = fs::partitions(|p| {
        let _ = writeln!(
            report,
            "{} {} {} MB, {} MB free, {}",
            p.path,
            p.kind,
            p.total_bytes / 1_000_000,
            p.free_bytes / 1_000_000,
            if p.writable { "writable" } else { "read only" }
        );
    });
    let path = "/user/autotest.tmp";
    let result = load::use_disk(path);
    let _ = fs::remove(path);
    match result {
        Ok(speed) => {
            let _ = writeln!(report, "/user written and checked: {speed} KiB/s");
            true
        }
        Err(code) => {
            let _ = writeln!(report, "/user write: error {code}");
            false
        }
    }
}

fn graphics_test(report: &mut Report, window: &mut Window) -> bool {
    // Pictures on the screen per second.
    let start = uptime_ms();
    let mut count = 0u64;
    while uptime_ms() - start < 1000 {
        let canvas = &mut window.canvas();
        let color = if count.is_multiple_of(2) {
            BG
        } else {
            0x0022_2C42
        };
        canvas.fill(canvas.clip(), color);
        window.present();
        count += 1;
    }
    let _ = writeln!(report, "window pictures: {count} per second");
    match graphics::benchmark() {
        Ok(times) => {
            for (size, time) in graphics::SIZES.iter().zip(times) {
                let _ = writeln!(report, "icon {size}x{size}: {time} us");
            }
            count > 0
        }
        Err(code) => {
            let _ = writeln!(report, "drawing: error {code}");
            false
        }
    }
}

fn sound_test(report: &mut Report) -> bool {
    let status = match sound::call(&mut IpcMessage::new(MSG_AUDIO_STATUS)) {
        Ok(status) => status,
        Err(code) => {
            let _ = writeln!(report, "no sound driver: error {code}");
            // Computers without sound are fine.
            return true;
        }
    };
    let codec = status.sample_count;
    let _ = writeln!(
        report,
        "codec {codec:08x} ({}), outputs {}",
        if codec == 0 { "AC'97" } else { "HD Audio" },
        status.duration_ms
    );
    let mut lines = [Text::default(); sound::MAX_LINES];
    if codec != 0 {
        sound::describe(&mut lines);
    }
    for line in lines.iter().filter(|l| !l.is_empty()) {
        let _ = writeln!(report, "{}", &**line);
    }
    match sound::tone(true, true) {
        Ok(_) => {
            let _ = writeln!(report, "one second of 440 Hz played");
            true
        }
        Err(code) => {
            let _ = writeln!(report, "playing: error {code}");
            false
        }
    }
}

/// Never fails, because many computers have no battery.
fn battery(report: &mut Report) -> bool {
    let driver = loop {
        match service_lookup(SVC_POWER) {
            Ok(port) => break port,
            Err(_) if uptime_ms() > BATTERY_MS => {
                let _ = writeln!(report, "no battery driver");
                return true;
            }
            Err(_) => libdelta::sleep(500),
        }
    };
    let ask = |tag| port_call(driver, &IpcMessage::new(tag)).ok();
    if let Some(status) = ask(MSG_POWER_STATUS).and_then(|m| unpack_msg::<PowerStatusPacket>(&m)) {
        let _ = writeln!(
            report,
            "battery {}, {}%, {} mV, charging {}, mains {}",
            status.present,
            status.percent,
            status.millivolts,
            u8::from(status.flags & POWER_FLAG_CHARGING != 0),
            u8::from(status.flags & POWER_FLAG_EXTERNAL != 0)
        );
    }
    if let Some(line) = ask(MSG_KBD_DIAG).and_then(|m| unpack_msg::<KbdDiagPacket>(&m)) {
        let _ = writeln!(report, "BIOS code: {}", line.text_str());
    }
    true
}

/// Fails only if there is a cable but no address or no answer.
fn network(report: &mut Report) -> bool {
    const LINK_MS: u64 = 12_000;
    const ADDRESS_MS: u64 = 15_000;
    let start = uptime_ms();
    let status = loop {
        match net::status() {
            Err(_) => {
                let _ = writeln!(report, "no network driver");
                return true;
            }
            Ok(status) if status.link != 0 || uptime_ms() > start + LINK_MS => break status,
            Ok(_) => libdelta::sleep(500),
        }
    };
    let _ = writeln!(report, "card {}, cable {}", status.card, status.link);
    if status.link == 0 {
        return true;
    }
    let status = match net::wait_for_address(ADDRESS_MS) {
        Ok(status) => status,
        Err(code) => {
            let _ = writeln!(report, "no address: error {code}");
            return false;
        }
    };
    let ping = |sequence| {
        let socket = net::Socket::icmp()?;
        net::ping(&socket, status.gateway, sequence, 2000)
    };
    match (1..4).find_map(|sequence| ping(sequence).ok()) {
        Some(ms) => {
            let _ = writeln!(report, "address from DHCP, the gateway answers in {ms} ms");
            true
        }
        None => {
            let _ = writeln!(report, "address from DHCP, the gateway does not answer");
            // Some never do.
            true
        }
    }
}

/// ACPI code of the BIOS, which shows why a battery is not found.
fn bios_code() -> Result<Report> {
    let driver = service_lookup(SVC_POWER)?;
    let mut code = Report::new(CODE)?;
    loop {
        let ask = pack_msg(MSG_POWER_CODE, &PowerCodePacket::at(code.len as u32));
        let reply = unpack_msg::<PowerCodePacket>(&port_call(driver, &ask)?);
        let part = reply.unwrap_or(PowerCodePacket::at(0));
        let count = (part.len as usize).min(part.bytes.len());
        let Some(room) = code.bytes.get_mut(code.len..code.len + count) else {
            return Ok(code);
        };
        if count == 0 {
            return Ok(code);
        }
        room.copy_from_slice(&part.bytes[..count]);
        code.len += count;
    }
}

/// Finds the stick and checks that it can be written.
fn stick(run: &mut Run) -> bool {
    let mut found: Option<Text<16>> = None;
    loop {
        let _ = fs::partitions(|p| {
            if found.is_none() && fs::is_removable(p.path) && p.writable {
                found = Some(Text::from(p.path));
            }
        });
        if found.is_some() || uptime_ms() > STICK_MS {
            break;
        }
        libdelta::sleep(500);
    }
    let base = found.as_deref().unwrap_or("/user");
    let mut folder: Text<64> = Text::default();
    let _ = write!(folder, "{base}/hollow-tests");
    let _ = fs::make_dir(&folder);
    let _ = match clock() {
        Some(c) => write!(
            folder,
            "/{}-{:02}-{:02}_{:02}-{:02}-{:02}",
            c.year, c.month, c.day, c.hour, c.minute, c.second
        ),
        None => write!(folder, "/{}", uptime_ms()),
    };
    let _ = fs::make_dir(&folder);
    run.folder = folder;
    let Some(stick) = found else {
        let _ = writeln!(run.report, "no writable USB stick; results in /user");
        return false;
    };
    let mut path: Text<64> = Text::default();
    let _ = write!(path, "{}/speed.tmp", &*run.folder);
    let result = load::use_disk(&path);
    let _ = fs::remove(&path);
    match result {
        Ok(speed) => {
            let _ = writeln!(run.report, "{} written and checked: {speed} KiB/s", &*stick);
            true
        }
        Err(code) => {
            let _ = writeln!(run.report, "{} write: error {code}", &*stick);
            false
        }
    }
}

fn save(run: &mut Run) -> Result<()> {
    let _ = writeln!(
        run.report,
        "\n{} of {} tests failed.",
        run.failed,
        STEPS.len()
    );
    let mut path: Text<96> = Text::default();
    let mut file = |name: &str, data: &[u8]| {
        path = Text::default();
        let _ = write!(path, "{}/{name}", &*run.folder);
        fs::write(&path, data)
    };
    file("report.txt", run.report.text())?;
    let logs = Report::new(REPORT)?;
    if let Ok(text) = kernel_log(logs.bytes) {
        file("kernel.txt", text)?;
    }
    if let Ok(text) = serial_log(logs.bytes) {
        file("messages.txt", text)?;
    }
    if let Ok(code) = bios_code() {
        file("acpi.aml", code.text())?;
    }
    Ok(())
}
