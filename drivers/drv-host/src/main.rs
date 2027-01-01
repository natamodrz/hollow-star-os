#![no_std]
#![no_main]
#![deny(unsafe_op_in_unsafe_fn)]

//! Link between this virtual machine and the computer that runs it: text on the clipboard, the
//! charge of its battery (`svc.power`) and files. The other side is the app Hollow Star VM, which
//! sends its messages over a virtio serial port. `init` starts this driver only where that console is.
//!
//! A message is `HS`, its kind, a zero, the length of the rest (32 bits) and the rest, all numbers
//! little-endian. The app has the same list in `Sources/HostLink/Message.swift`.

mod virtio;

use core::fmt::Write;
use core::slice::from_raw_parts_mut;
use core::sync::atomic::{AtomicU32, Ordering, fence};

use libdelta::delta_abi::power::{
    MSG_POWER_ACK, MSG_POWER_STATUS, POWER_FLAG_CHARGING, POWER_FLAG_EXTERNAL, PowerStatusPacket,
};
use libdelta::delta_abi::{
    CLIPBOARD_SIZE, DesktopPacket, HOST_KERNEL_FILE, HOST_KERNEL_NONE, HOST_KERNEL_TAKE,
    HOST_POINTER_IMAGE, HOST_POINTER_WORDS, HostAbout, HostKernel, HostMemory, IpcMessage,
    KbdDiagPacket, MSG_DESKTOP_SET_MODE, MSG_HOST_3D, MSG_HOST_ABOUT, MSG_HOST_KERNEL,
    MSG_HOST_MEMORY, MSG_KBD_DIAG, MSG_VFS_CHANGES, PciDeviceInfo, SVC_DESKTOP, SVC_HOST,
    SVC_POWER, SVC_VFS, VfsPacket, errno, host_gpu, pack_msg, unpack_msg,
};
use libdelta::{
    Result, Shm, fs, getpid, pci_devices, port_call, port_create, port_recv_timeout, port_reply,
    port_send, println, service_lookup, service_register, shm_pages, uptime_ms, vm_allocate,
};
use libdelta_ui::{Text, client};

use virtio::Console;

const VERSION: u32 = 1;
const HELLO: u8 = 1;
const CLIPBOARD: u8 = 2;
const POWER: u8 = 3;
const PUT: u8 = 4;
const DATA: u8 = 5;
const DONE: u8 = 6;
const LIST: u8 = 7;
const LISTING: u8 = 8;
const GET: u8 = 9;
const REMOVE: u8 = 10;
const MAKE_FOLDER: u8 = 11;
const HOME: u8 = 12;
const CHANGED: u8 = 13;
const SIZE: u8 = 14;
const POINTER: u8 = 15;
const MEMORY: u8 = 16;
const DRAWING: u8 = 17;
const KERNEL: u8 = 18;
const ABOUT: u8 = 19;

const HEAD: usize = 8;
/// Bytes of a file in one message. Files are written in multiples of this.
const PART: usize = 64 * 1024;
const LONGEST: usize = PART + 64;
/// Two whole messages, so that the rest of one always fits.
const INPUT: usize = 2 * (HEAD + LONGEST);
const PAGE: usize = 4096;
/// Pieces of memory of programs that draw in 3D. One with Vulkan has several.
const PROGRAMS: usize = 32;

/// How often the console is asked while nothing happens, and the clipboard and folders.
const IDLE_MS: usize = 10;
const CHECK_MS: u64 = 500;
/// How often programs get an answer about the battery while files are copied.
const SERVE_MS: u64 = 100;
/// Folder that the app keeps the same as one on its computer.
const SHARED: &str = "/user/Mac";
const CHARGING: u8 = 1;
const EXTERNAL: u8 = 2;

type Path = Text<64>;

/// A file that the app is sending.
struct Transfer {
    id: u32,
    path: Path,
    size: u64,
    at: u64,
}

struct Link {
    console: Console,
    /// Memory for messages to the app.
    out: &'static mut [u8],
    /// The app has answered.
    connected: bool,
    transfer: Option<Transfer>,
    /// Hash of the text that both sides have.
    clip: u64,
    home: Path,
    /// Number of the last change of a file that the app knows.
    change: u64,
    port: usize,
    battery: PowerStatusPacket,
    serves_battery: bool,
    /// When programs were last answered.
    served: u64,
    /// Size of the window of the app, until the desktop knows it.
    size: Option<[u16; 2]>,
    /// What the pointer looks like, and the number of what the app knows.
    pointer: Option<(Shm, u32)>,
    /// What the graphics processor of the app uses, until the app knows newer memory.
    memory: [Option<Pictures>; 3],
    /// The last of them, and the one that the app does not know yet.
    group: u32,
    news: Option<HostMemory>,
    /// Programs that draw in 3D, and the number of the last one.
    programs: [Option<Program>; PROGRAMS],
    last: u32,
    /// Whether the app takes a new kernel, and how far it is ([`HostKernel::state`]).
    kernel: u32,
    /// Digest of a kernel that the app does not know yet.
    offered: Option<[u8; 32]>,
    /// Language and time zone of the computer of the app.
    about: HostAbout,
}

struct Program {
    number: u32,
    pid: u64,
    memory: Shm,
    /// Whether the app knows it.
    told: bool,
}

/// Memory of the desktop that the app may use.
struct Pictures {
    group: u32,
    /// Keeps it from being used for something else.
    _parts: [Option<Shm>; host_gpu::MEMORIES],
}

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    match run() {
        Ok(()) => 0,
        Err(code) => {
            println!("[host]   The link does not work: error {code}");
            1
        }
    }
}

/// Memory that is never freed.
fn memory(bytes: usize) -> Result<&'static mut [u8]> {
    let start = vm_allocate(bytes.div_ceil(PAGE))?;
    // SAFETY: the memory is new, zeroed, at least this large and used nowhere else.
    Ok(unsafe { from_raw_parts_mut(start, bytes) })
}

/// FNV-1a with 64 bits, as in the app.
fn hash(start: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(start, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01B3)
    })
}
const HASH_START: u64 = 0xCBF2_9CE4_8422_2325;

fn run() -> Result<()> {
    let mut devices = [PciDeviceInfo::default(); 32];
    let count = pci_devices(&mut devices)?;
    let me = getpid() as u64;
    let device = devices[..count].iter().find(|d| d.owner == me);
    // The kernel notes the owner just after the start of this program.
    let device = device.or_else(|| {
        let ours = |d: &&PciDeviceInfo| (d.vendor, d.product) == (0x1AF4, 0x1003);
        devices[..count].iter().find(ours)
    });
    let base = device.map_or(0, |d| d.port);
    if base == 0 {
        return Err(errno::ENODEV);
    }
    let mut link = Link {
        console: Console::open(base)?,
        out: memory(HEAD + LONGEST)?,
        connected: false,
        transfer: None,
        clip: HASH_START,
        home: Path::default(),
        change: u64::MAX,
        port: port_create(8)?,
        battery: PowerStatusPacket::default(),
        serves_battery: false,
        served: 0,
        size: None,
        pointer: None,
        memory: [None, None, None],
        group: 0,
        news: None,
        programs: [const { None }; PROGRAMS],
        last: 0,
        kernel: HOST_KERNEL_NONE,
        offered: None,
        about: HostAbout::empty(),
    };
    service_register(SVC_HOST, link.port)?;
    let input = memory(INPUT)?;
    link.send(
        HELLO,
        &[&VERSION.to_le_bytes(), env!("CARGO_PKG_VERSION").as_bytes()],
    )?;
    println!("[host]   Link to the computer of this virtual machine");

    let (mut len, mut checked) = (0, 0);
    loop {
        let received = link.console.read(&mut input[len..]);
        len += received;
        let mut at = 0;
        while let Some(head) = input[at..len].first_chunk::<HEAD>() {
            let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
            if head[..2] != *b"HS" || head[3] != 0 || size > LONGEST {
                at += 1;
                continue;
            }
            let Some(body) = input[at + HEAD..len].get(..size) else {
                break;
            };
            link.handle(head[2], body)?;
            at += HEAD + size;
        }
        input.copy_within(at..len, 0);
        len -= at;

        if received > 0 {
            link.serve_meanwhile();
        } else {
            link.serve(IDLE_MS);
        }
        link.show_pointer()?;
        link.share()?;
        link.share_programs()?;
        if let Some(sum) = link.offered.take() {
            link.send(KERNEL, &[&sum, HOST_KERNEL_FILE.as_bytes()])?;
        }
        if link.connected && uptime_ms() - checked >= CHECK_MS {
            checked = uptime_ms();
            link.check()?;
        }
    }
}

fn number(body: &[u8]) -> Option<(u32, &[u8])> {
    let (number, rest) = body.split_first_chunk()?;
    Some((u32::from_le_bytes(*number), rest))
}

fn path(bytes: &[u8]) -> Result<Path> {
    let text = core::str::from_utf8(bytes).map_err(|_| errno::EINVAL)?;
    if text.len() > 64 || !text.starts_with("/user/") || text.split('/').any(|part| part == "..") {
        return Err(errno::EINVAL);
    }
    Ok(Path::from(text))
}

impl Link {
    fn send(&mut self, kind: u8, parts: &[&[u8]]) -> Result<()> {
        let mut end = HEAD;
        for part in parts {
            let place = self.out.get_mut(end..end + part.len());
            place.ok_or(errno::EMSGSIZE)?.copy_from_slice(part);
            end += part.len();
        }
        self.send_filled(kind, end - HEAD)
    }

    /// Sends a message whose `size` bytes are already behind its head.
    fn send_filled(&mut self, kind: u8, size: usize) -> Result<()> {
        self.out[..4].copy_from_slice(&[b'H', b'S', kind, 0]);
        self.out[4..HEAD].copy_from_slice(&(size as u32).to_le_bytes());
        self.console.write(&self.out[..HEAD + size])
    }

    fn done(&mut self, id: u32, result: Result<()>) -> Result<()> {
        let status = result.err().unwrap_or(0) as i32;
        self.send(DONE, &[&id.to_le_bytes(), &status.to_le_bytes()])
    }

    /// Only a broken link is an error.
    fn handle(&mut self, kind: u8, body: &[u8]) -> Result<()> {
        match kind {
            HELLO => {
                self.connected = true;
                self.kernel = HOST_KERNEL_NONE;
                self.home = Path::default();
                // A new app knows nothing.
                self.memory = [None, None, None];
                self.programs = [const { None }; PROGRAMS];
                self.check()?;
            }
            CLIPBOARD => {
                if let Ok(text) = core::str::from_utf8(body)
                    && client::copy(text).is_ok()
                {
                    self.clip = hash(HASH_START, body);
                }
            }
            POWER => {
                if let [present, percent, flags, _, low, high] = *body {
                    self.set_battery(present != 0, percent, flags, [low, high]);
                }
            }
            SIZE => {
                if let [w, width, h, height] = *body {
                    self.size = Some([[w, width], [h, height]].map(u16::from_le_bytes));
                    self.set_size();
                }
            }
            // The app does not use older memory any more.
            MEMORY => {
                if let Some((group, _)) = number(body) {
                    for old in &mut self.memory {
                        old.take_if(|old| old.group < group);
                    }
                }
            }
            // The app does not draw for this program any more.
            DRAWING => {
                if let Some((ended, _)) = number(body) {
                    for program in &mut self.programs {
                        program.take_if(|program| program.number == ended);
                    }
                }
            }
            // How far the app is with a new kernel, first that it can take one.
            KERNEL => {
                if let Some((state, _)) = number(body) {
                    self.kernel = state;
                }
            }
            ABOUT => {
                if let Some((offset, rest)) = number(body)
                    && let Some((language, zone)) = rest.split_first_chunk()
                {
                    self.about = HostAbout::empty();
                    (self.about.known, self.about.language) = (1, *language);
                    self.about.utc_offset = offset as i32;
                    // A name that does not fit is none that the system knows.
                    if let Some(place) = self.about.zone.get_mut(..zone.len()) {
                        place.copy_from_slice(zone);
                        self.about.zone_len = zone.len() as u16;
                    }
                }
            }
            PUT => {
                if let Some((id, rest)) = number(body)
                    && let Some((size, name)) = rest.split_first_chunk()
                {
                    self.start(id, u64::from_le_bytes(*size), name)?;
                }
            }
            DATA => {
                if let Some((id, data)) = number(body) {
                    self.receive(id, data)?;
                }
            }
            // The app could not read the rest of its file.
            DONE => {
                if let Some(file) = self.transfer.take() {
                    let _ = fs::remove(&file.path);
                }
            }
            LIST => {
                if let Some((hashes, folder)) = number(body) {
                    match path(folder).and_then(|folder| self.list(&folder, hashes != 0)) {
                        Ok(size) => self.send_filled(LISTING, size)?,
                        Err(code) => self.done(0, Err(code))?,
                    }
                }
            }
            GET => {
                if let Some((id, name)) = number(body) {
                    let result = match path(name) {
                        Ok(name) => self.give(id, &name)?,
                        Err(code) => Err(code),
                    };
                    self.done(id, result)?;
                }
            }
            REMOVE => {
                if let Some((id, name)) = number(body) {
                    self.done(id, path(name).and_then(|name| fs::remove(&name)))?;
                }
            }
            MAKE_FOLDER => {
                if let Some((id, name)) = number(body) {
                    let result = path(name).and_then(|name| match fs::stat(&name) {
                        Ok(found) if found.is_dir => Ok(()),
                        _ => fs::make_dir(&name),
                    });
                    self.done(id, result)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn start(&mut self, id: u32, size: u64, name: &[u8]) -> Result<()> {
        let result = path(name).and_then(|name| {
            fs::create(&name, size)?;
            Ok(name)
        });
        match result {
            Ok(_) if size == 0 => self.done(id, Ok(())),
            Ok(path) => {
                self.transfer = Some(Transfer {
                    id,
                    path,
                    size,
                    at: 0,
                });
                Ok(())
            }
            Err(code) => self.done(id, Err(code)),
        }
    }

    fn receive(&mut self, id: u32, data: &[u8]) -> Result<()> {
        // After an error, the rest of the file is still on its way.
        let Some(file) = self.transfer.as_mut().filter(|file| file.id == id) else {
            return Ok(());
        };
        let result = if file.at + data.len() as u64 > file.size {
            Err(errno::EINVAL)
        } else {
            fs::write_part(&file.path, file.at, data)
        };
        file.at += data.len() as u64;
        if result.is_ok() && file.at < file.size {
            return Ok(());
        }
        if result.is_err() {
            let _ = fs::remove(&file.path);
        }
        self.transfer = None;
        self.done(id, result)
    }

    /// Sends a file. The inner result is for the app.
    fn give(&mut self, id: u32, path: &str) -> Result<Result<()>> {
        let size = match fs::stat(path) {
            Ok(found) if !found.is_dir => found.size as u64,
            Ok(_) => return Ok(Err(errno::EINVAL)),
            Err(code) => return Ok(Err(code)),
        };
        let head = [&id.to_le_bytes()[..], &size.to_le_bytes(), path.as_bytes()];
        self.send(PUT, &head)?;
        let mut at = 0;
        while at < size {
            let want = (size - at).min(PART as u64) as usize;
            let part = match fs::read_part(path, at, want) {
                Ok(part) if part.len() == want => part,
                // Somebody has made it shorter meanwhile.
                Ok(_) => return Ok(Err(errno::EIO)),
                Err(code) => return Ok(Err(code)),
            };
            self.send(DATA, &[&id.to_le_bytes(), &part])?;
            at += want as u64;
            self.serve_meanwhile();
        }
        Ok(Ok(()))
    }

    /// Writes one line for everything below `folder` behind the head of the next message:
    /// `d` or `f`, size, hash and path. The lines of folders tell what to read next.
    fn list(&mut self, folder: &str, hashes: bool) -> Result<usize> {
        let mut lines = Lines {
            bytes: &mut self.out[HEAD..],
            len: 0,
        };
        let mut next = 0;
        let mut inside = Path::default();
        loop {
            let mut place = Text::<130>::from(folder);
            if !inside.is_empty() {
                place.push_str("/");
                place.push_str(&inside);
            }
            let names = fs::list(&place)?;
            let names = core::str::from_utf8(&names).map_err(|_| errno::EIO)?;
            for line in names.lines() {
                let (is_dir, name, size) = if let Some(name) = line.strip_prefix("[DIR]") {
                    (true, name.trim().trim_end_matches('/'), 0)
                } else if let Some((name, size)) = line
                    .strip_prefix("[FILE] ")
                    .and_then(|rest| rest.rsplit_once(" ("))
                {
                    let size = size.trim_end_matches(" B)").parse().unwrap_or(0);
                    (false, name, size)
                } else {
                    continue;
                };
                let mut relative = Text::<130>::from(&*inside);
                if !inside.is_empty() {
                    relative.push_str("/");
                }
                relative.push_str(name);
                // Such a path could not be used.
                if folder.len() + 1 + relative.len() > 64 {
                    continue;
                }
                let sum = if hashes && !is_dir {
                    let mut whole = Path::from(folder);
                    whole.push_str("/");
                    whole.push_str(&relative);
                    hash_file(&whole, size).unwrap_or(0)
                } else {
                    0
                };
                let kind = if is_dir { 'd' } else { 'f' };
                writeln!(lines, "{kind} {size} {sum:x} {}", &*relative)
                    .map_err(|_| errno::EMSGSIZE)?;
            }
            // The next folder in what was written so far.
            loop {
                let rest = core::str::from_utf8(&lines.bytes[next..lines.len]).unwrap_or("");
                let Some(line) = rest.lines().next() else {
                    return Ok(lines.len);
                };
                next += line.len() + 1;
                if line.starts_with("d ")
                    && let Some(name) = line.splitn(4, ' ').nth(3)
                {
                    inside = Path::from(name);
                    break;
                }
            }
        }
    }

    fn set_battery(&mut self, present: bool, percent: u8, flags: u8, millivolts: [u8; 2]) {
        let flag = |bit: u8, flag: u8| if flags & bit != 0 { flag } else { 0 };
        self.battery = PowerStatusPacket {
            present: present.into(),
            percent: percent.min(100),
            flags: flag(CHARGING, POWER_FLAG_CHARGING) | flag(EXTERNAL, POWER_FLAG_EXTERNAL),
            millivolts: u16::from_le_bytes(millivolts),
            ..PowerStatusPacket::default()
        };
        // `drv-power` has this name if the virtual machine has a battery of its own.
        if present && !self.serves_battery && service_lookup(SVC_POWER).is_err() {
            self.serves_battery = service_register(SVC_POWER, self.port).is_ok();
        }
        if self.serves_battery
            && let Ok(desktop) = service_lookup(SVC_DESKTOP)
        {
            let _ = port_send(desktop, &pack_msg(MSG_POWER_STATUS, &self.battery));
        }
    }

    /// Gives the screen the size of the window, and gets the memory with the look of the pointer.
    fn set_size(&mut self) {
        let Some([width, height]) = self.size else {
            return;
        };
        // Tried again later while the desktop starts.
        let Ok(desktop) = service_lookup(SVC_DESKTOP) else {
            return;
        };
        self.size = None;
        let mut request = DesktopPacket::empty();
        (request.width, request.height) = (width.into(), height.into());
        let reply = port_call(desktop, &pack_msg(MSG_DESKTOP_SET_MODE, &request));
        let reply: Option<DesktopPacket> = reply.ok().and_then(|reply| unpack_msg(&reply));
        match reply {
            Some(reply) if reply.status == 0 => {
                // The memory before has the same size, so the new one may not fit beside it.
                self.pointer = None;
                let memory = Shm::open(reply.shm_id as usize).ok();
                let whole = memory.filter(|memory| memory.len() >= HOST_POINTER_WORDS * 4);
                self.pointer = whole.map(|memory| (memory, 1));
            }
            Some(reply) => println!("[host]   The screen keeps its size: error {}", reply.status),
            None => {}
        }
    }

    /// Tells the app when the pointer looks different.
    fn show_pointer(&mut self) -> Result<()> {
        let Some((memory, known)) = &mut self.pointer else {
            return Ok(());
        };
        let words = client::pixels(memory);
        // SAFETY: the memory stays mapped as long as `memory` lives, and the desktop changes this
        // word only as a whole.
        let number = unsafe { AtomicU32::from_ptr(&raw mut words[0]) };
        let before = number.load(Ordering::Acquire);
        if before == *known || before % 2 != 0 {
            return Ok(());
        }
        let kind = words[1];
        let head = [kind as u8, words[2] as u8, words[3] as u8, 0];
        self.out[HEAD..HEAD + 4].copy_from_slice(&head);
        let mut size = 4;
        if kind == HOST_POINTER_IMAGE {
            for (pixel, out) in words[4..HOST_POINTER_WORDS]
                .iter()
                .zip(self.out[HEAD + 4..].as_chunks_mut::<4>().0)
            {
                *out = pixel.to_le_bytes();
                size += 4;
            }
        }
        fence(Ordering::Acquire);
        // Otherwise it has changed meanwhile and comes next time.
        if number.load(Ordering::Acquire) == before {
            *known = before;
            self.send_filled(POINTER, size)?;
        }
        Ok(())
    }

    /// Tells the app which memory its graphics processor may use: number of the group, place in the
    /// group, bytes, and numbers of the pages. The commands come last, when the app knows the rest.
    fn share(&mut self) -> Result<()> {
        let Some(free) = self.memory.iter().position(Option::is_none) else {
            return Ok(());
        };
        let Some(news) = self.news.take().filter(|_| self.connected) else {
            return Ok(());
        };
        self.group += 1;
        let mut parts = [const { None }; host_gpu::MEMORIES];
        for (place, id) in news.ids.into_iter().enumerate().rev() {
            if id == 0 {
                continue;
            }
            let Ok(part) = Shm::open(id as usize) else {
                return Ok(());
            };
            self.send_pages(MEMORY, &[self.group, place as u32], &part)?;
            parts[place] = Some(part);
        }
        self.memory[free] = Some(Pictures {
            group: self.group,
            _parts: parts,
        });
        Ok(())
    }

    /// Sends numbers, the size of shared memory, and the numbers of its pages.
    fn send_pages(&mut self, kind: u8, numbers: &[u32], memory: &Shm) -> Result<()> {
        let mut end = HEAD;
        let mut add = |number: u32| -> Result<()> {
            let place = self.out.get_mut(end..end + 4).ok_or(errno::EMSGSIZE)?;
            place.copy_from_slice(&number.to_le_bytes());
            end += 4;
            Ok(())
        };
        for number in numbers {
            add(*number)?;
        }
        add(memory.len() as u32)?;
        let count = memory.len().div_ceil(PAGE);
        let mut sent = 0;
        while sent < count {
            let mut pages = [0; 256];
            let room = pages.len().min(count - sent);
            let found = shm_pages(memory.id(), sent, &mut pages[..room])?;
            if found == 0 {
                return Err(errno::EIO);
            }
            for page in &pages[..found] {
                add(*page)?;
            }
            sent += found;
        }
        self.send_filled(kind, end - HEAD)
    }

    /// Notes a program that wants to draw in 3D.
    fn add_program(&mut self, pid: u64, id: usize) {
        let Some(free) = self.programs.iter_mut().find(|place| place.is_none()) else {
            return;
        };
        // Works only if the program has allowed it. Larger memory does not fit in a message.
        let memory = Shm::open(id).ok();
        if let Some(memory) = memory.filter(|memory| memory.len() <= 48 << 20) {
            self.last += 1;
            *free = Some(Program {
                number: self.last,
                pid,
                memory,
                told: false,
            });
        }
    }

    /// Tells the app about new programs that draw.
    fn share_programs(&mut self) -> Result<()> {
        for i in 0..self.programs.len() {
            if !self.connected || self.programs[i].as_ref().is_none_or(|p| p.told) {
                continue;
            }
            if let Some(mut program) = self.programs[i].take() {
                self.send_pages(DRAWING, &[program.number], &program.memory)?;
                program.told = true;
                self.programs[i] = Some(program);
            }
        }
        Ok(())
    }

    /// For long work: asking has to wait a little, so it must not happen each time.
    fn serve_meanwhile(&mut self) {
        if uptime_ms() - self.served >= SERVE_MS {
            self.serve(1);
        }
    }

    /// Answers programs that ask for the battery. Waits at most `ms` for the first one. `0` would
    /// wait forever.
    fn serve(&mut self, mut ms: usize) {
        while let Ok(msg) = port_recv_timeout(self.port, ms) {
            if msg.tag == MSG_HOST_MEMORY {
                // Only the desktop has such memory, and it does not wait.
                if libdelta::process_user(msg.sender_pid as usize) == Ok(0) {
                    self.news = unpack_msg(&msg);
                }
                return;
            }
            if msg.tag == MSG_HOST_3D {
                if let Some(memory) = unpack_msg::<HostMemory>(&msg) {
                    self.add_program(msg.sender_pid, memory.ids[0] as usize);
                }
                return;
            }
            let reply = match msg.tag {
                MSG_HOST_KERNEL => {
                    let mut kernel = HostKernel {
                        state: self.kernel,
                        sum: [0; 32],
                    };
                    if let Some(asked) = unpack_msg::<HostKernel>(&msg)
                        && asked.state == HOST_KERNEL_TAKE
                        && self.connected
                        && self.kernel != HOST_KERNEL_NONE
                    {
                        self.kernel = HOST_KERNEL_TAKE;
                        self.offered = Some(asked.sum);
                        kernel.state = HOST_KERNEL_TAKE;
                    }
                    pack_msg(MSG_HOST_KERNEL, &kernel)
                }
                MSG_HOST_ABOUT => pack_msg(MSG_HOST_ABOUT, &self.about),
                MSG_POWER_STATUS => pack_msg(MSG_POWER_ACK, &self.battery),
                MSG_KBD_DIAG => pack_msg(MSG_POWER_ACK, &KbdDiagPacket::empty()),
                _ => IpcMessage::new(MSG_POWER_ACK),
            };
            let _ = port_reply(&msg, &reply);
            ms = 1;
        }
        self.served = uptime_ms();
    }

    /// Tells the app what has changed here.
    fn check(&mut self) -> Result<()> {
        let mut home = Path::from("/user");
        if let Some(session) = fs::session() {
            home.push_str("/");
            home.push_str(session.name());
        }
        if home != self.home {
            self.send(HOME, &[home.as_bytes()])?;
            self.home = home;
        }

        self.set_size();

        // The app answers, and then the memory can go.
        for i in 0..self.programs.len() {
            if let Some(program) = &self.programs[i]
                && libdelta::process_user(program.pid as usize).is_err()
            {
                let number = program.number.to_le_bytes();
                self.send(DRAWING, &[&number])?;
            }
        }

        let mut buffer = [0; CLIPBOARD_SIZE];
        if let Ok(text) = client::paste(&mut buffer) {
            let new = hash(HASH_START, text.as_bytes());
            if new != self.clip {
                self.clip = new;
                self.send(CLIPBOARD, &[text.as_bytes()])?;
            }
        }

        // Writing a large file makes many changes with the same path.
        let mut last = Path::default();
        while let Some(path) = self.next_change() {
            if path != last || path.is_empty() {
                self.send(CHANGED, &[path.as_bytes()])?;
                last = path;
            }
        }
        Ok(())
    }

    /// Path of the next thing that another program has changed in the shared folder, the folder
    /// itself if there were too many to remember.
    fn next_change(&mut self) -> Option<Path> {
        let files = service_lookup(SVC_VFS).ok()?;
        let mut request = VfsPacket::for_path(SHARED.as_bytes());
        request.offset = self.change;
        let reply = port_call(files, &pack_msg(MSG_VFS_CHANGES, &request)).ok()?;
        let reply: VfsPacket = unpack_msg(&reply)?;
        if reply.status != 0 {
            return None;
        }
        self.change = reply.offset;
        let path = core::str::from_utf8(reply.path_bytes()).ok()?;
        (!path.is_empty()).then(|| Path::from(path))
    }
}

fn hash_file(path: &str, size: u64) -> Result<u64> {
    let (mut at, mut sum) = (0, HASH_START);
    while at < size {
        let part = fs::read_part(path, at, (size - at).min(fs::PART as u64) as usize)?;
        if part.is_empty() {
            return Err(errno::EIO);
        }
        sum = hash(sum, &part);
        at += part.len() as u64;
    }
    Ok(sum)
}

struct Lines<'a> {
    bytes: &'a mut [u8],
    len: usize,
}

impl Write for Lines<'_> {
    fn write_str(&mut self, part: &str) -> core::fmt::Result {
        let place = self.bytes.get_mut(self.len..self.len + part.len());
        place
            .ok_or(core::fmt::Error)?
            .copy_from_slice(part.as_bytes());
        self.len += part.len();
        Ok(())
    }
}
