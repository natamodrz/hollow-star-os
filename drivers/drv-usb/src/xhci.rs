//! Controllers of newer computers. They serve devices of all speeds.

use core::ptr::{read_volatile, write_volatile};
use core::sync::atomic::{Ordering, compiler_fence};

use libdelta::delta_abi::{DmaPageInfo, errno};
use libdelta::{Result, dma_page, sleep};

use crate::host::{
    ADDRESSES, DISK_MS, Endpoint, FRAME_ROOM, Host, MAX_PACKET, Place, Port, SLOTS, Speed, Token,
    wait,
};

// Registers that describe the controller.
const STRUCTURE_1: usize = 0x04;
const STRUCTURE_2: usize = 0x08;
const ABILITIES: usize = 0x10;
const DOORBELLS: usize = 0x14;
const RUNTIME: usize = 0x18;

// Registers that control it.
const COMMAND: usize = 0x00;
const STATUS: usize = 0x04;
const COMMAND_RING: usize = 0x18;
const DEVICES: usize = 0x30;
const CONFIGURE: usize = 0x38;
const PORTS: usize = 0x400;

const RUN: u32 = 1 << 0;
const RESET: u32 = 1 << 1;
const HALTED: u32 = 1 << 0;
const NOT_READY: u32 = 1 << 11;

const CONNECTED: u32 = 1 << 0;
const PORT_RESET: u32 = 1 << 4;
const PORT_POWER: u32 = 1 << 9;
const CONNECTION_CHANGED: u32 = 1 << 17;
const RESET_DONE: u32 = 1 << 21;
/// Bits that stay the same when they are written back.
const PORT_KEEP: u32 = PORT_POWER | 3 << 14 | 7 << 25;

// Kinds of entries in rings.
const NORMAL: u32 = 1 << 10;
const SETUP: u32 = 2 << 10;
const DATA: u32 = 3 << 10;
const END: u32 = 4 << 10;
const LINK: u32 = 6 << 10;
const ENABLE_SLOT: u32 = 9 << 10;
const DISABLE_SLOT: u32 = 10 << 10;
const ADDRESS_DEVICE: u32 = 11 << 10;
const CONFIGURE_ENDPOINT: u32 = 12 << 10;
const EVALUATE: u32 = 13 << 10;
const RESET_ENDPOINT: u32 = 14 << 10;
const STOP_ENDPOINT: u32 = 15 << 10;
const SET_PLACE: u32 = 16 << 10;
const TRANSFER_EVENT: u32 = 32;
const COMMAND_EVENT: u32 = 33;

const REPORT: u32 = 1 << 5;
const REPORT_SHORT: u32 = 1 << 2;
const SUCCESS: u32 = 1;
const SHORT_PACKET: u32 = 13;

const ENTRY: usize = 16;

// The first page has the addresses of all device pages and the table of the event ring.
const EVENT_TABLE: usize = 2048;
// The second one has the rings for commands and events.
const COMMANDS: usize = 64;
const EVENT_RING: usize = 1024;
const EVENTS: usize = 128;
// The third page (`memory`) holds xHCI input contexts; a fourth page (`buffers`) holds
// interrupt slot buffers and the control-transfer data buffer.
const BUFFERS: usize = 0;
const CONTROL_DATA: usize = BUFFERS + SLOTS * MAX_PACKET;
/// As much as the bus asks for (HID report descriptors). It ends inside `buffers`.
const MAX_DATA: usize = 2048;
const _: () = assert!(CONTROL_DATA + MAX_DATA <= PAGE);
// The page of each device starts with the part that the controller writes.
const CONTROL_RING: usize = 2048;
const CONTROL_ENTRIES: usize = 32;
const REPORT_RINGS: usize = CONTROL_RING + CONTROL_ENTRIES * ENTRY;
const REPORT_ENTRIES: usize = 16;
const MAX_REPORT_RINGS: usize = 4;
/// Slot for data of disks.
const DISK: usize = SLOTS;
/// Slot for asynchronous Bulk IN network receives.
const NET_RX: usize = SLOTS + 1;
/// Slot for asynchronous Bulk OUT network transmits.
const NET_TX: usize = SLOTS + 2;
const PAGE: usize = 4096;

#[derive(Clone, Copy)]
struct Page(DmaPageInfo);

impl Page {
    fn new() -> Result<Self> {
        dma_page().map(Self)
    }

    fn phys(&self, offset: usize) -> u64 {
        (self.0.phys_addr + offset) as u64
    }

    fn set(&self, offset: usize, value: u32) {
        assert!(offset < 4096);
        // SAFETY: inside the page, which is always mapped.
        unsafe { write_volatile((self.0.user_va + offset) as *mut u32, value) };
    }

    fn get(&self, offset: usize) -> u32 {
        assert!(offset < 4096);
        // SAFETY: as above.
        unsafe { read_volatile((self.0.user_va + offset) as *const u32) }
    }

    fn set_address(&self, offset: usize, address: u64) {
        self.set(offset, address as u32);
        self.set(offset + 4, (address >> 32) as u32);
    }

    fn clear(&self, bytes: core::ops::Range<usize>) {
        bytes.step_by(4).for_each(|offset| self.set(offset, 0));
    }
}

/// Entries for the controller. The last one leads back to the first.
#[derive(Clone, Copy)]
struct Ring {
    page: Page,
    start: usize,
    entries: usize,
    next: usize,
    /// Entries with this bit are new.
    cycle: u32,
}

impl Ring {
    fn new(page: Page, start: usize, entries: usize) -> Self {
        page.clear(start..start + entries * ENTRY);
        Self {
            page,
            start,
            entries,
            next: 0,
            cycle: 1,
        }
    }

    /// Address of the next entry.
    fn place(&self) -> u64 {
        self.page.phys(self.start + self.next * ENTRY)
    }

    fn put(&self, [a, b, c, d]: [u32; 4]) {
        let offset = self.start + self.next * ENTRY;
        self.page.set(offset, a);
        self.page.set(offset + 4, b);
        self.page.set(offset + 8, c);
        self.page.set(offset + 12, d | self.cycle);
    }

    /// Returns the address of the new entry.
    fn push(&mut self, entry: [u32; 4]) -> u64 {
        let place = self.place();
        self.put(entry);
        self.next += 1;
        if self.next == self.entries - 1 {
            let start = self.page.phys(self.start);
            const SWITCH: u32 = 1 << 1;
            self.put([start as u32, (start >> 32) as u32, 0, LINK | SWITCH]);
            self.next = 0;
            self.cycle ^= 1;
        }
        place
    }
}

#[derive(Clone, Copy)]
struct Device {
    /// Number that the controller has given.
    number: u32,
    speed: Speed,
    /// Port of the controller, counted from 1, and the ports of the hubs behind it.
    port: u32,
    route: u32,
    depth: u32,
    /// Number of the hub and its port that translate for slower devices.
    translator: u32,
    control: Ring,
    /// Rings for reports with the numbers of their endpoints.
    reports: [Option<(u32, Ring)>; MAX_REPORT_RINGS],
}

/// A transfer that was started.
#[derive(Clone, Copy)]
struct Waiting {
    device: u8,
    /// Numbers of the device and the endpoint for the controller.
    target: (u32, u32),
    entry: u64,
    bytes: usize,
    result: Option<Result<usize>>,
}

pub struct Xhci {
    registers: usize,
    control: usize,
    runtime: usize,
    doorbells: usize,
    ports: u8,
    /// Size of the parts that describe devices.
    part: usize,
    main: Page,
    memory: Page,
    buffers: Page,
    commands: Ring,
    next_event: usize,
    event_cycle: u32,
    /// Answer to the last command: its entry, the result and the number of a device.
    answer: Option<(u64, u32, u32)>,
    pages: [Page; ADDRESSES],
    devices: [Option<Device>; ADDRESSES],
    /// Device that answers to address 0.
    new: u8,
    waiting: [Option<Waiting>; SLOTS + 3],
    /// For disks and synchronous Bulk transfers.
    data: Page,
    /// For asynchronous Bulk IN network receives.
    net_rx: Page,
    /// For asynchronous Bulk OUT network transmits.
    net_tx: Page,
}

impl Xhci {
    pub fn open(registers: usize) -> Result<Self> {
        let read = |offset: usize| {
            // SAFETY: the kernel mapped all registers of the controller.
            unsafe { read_volatile((registers + offset) as *const u32) }
        };
        let main = Page::new()?;
        let rings = Page::new()?;
        let memory = Page::new()?;
        let buffers = Page::new()?;
        let data = Page::new()?;
        let net_rx = Page::new()?;
        let net_tx = Page::new()?;
        let mut pages = [main; ADDRESSES];
        for page in &mut pages[1..] {
            *page = Page::new()?;
        }
        let host = Self {
            registers,
            control: registers + (read(0) & 0xFF) as usize,
            runtime: registers + (read(RUNTIME) & !0x1F) as usize,
            doorbells: registers + (read(DOORBELLS) & !3) as usize,
            ports: (read(STRUCTURE_1) >> 24) as u8,
            part: if read(ABILITIES) & 1 << 2 != 0 {
                64
            } else {
                32
            },
            main,
            memory,
            buffers,
            commands: Ring::new(rings, 0, COMMANDS),
            next_event: 0,
            event_cycle: 1,
            answer: None,
            pages,
            devices: [None; ADDRESSES],
            new: 0,
            waiting: [None; SLOTS + 3],
            data,
            net_rx,
            net_tx,
        };
        host.take_from_bios(read(ABILITIES) >> 16);
        host.write(COMMAND, host.read(COMMAND) & !RUN);
        wait(50, || host.read(STATUS) & HALTED != 0);
        host.write(COMMAND, RESET);
        if !wait(1000, || {
            host.read(COMMAND) & RESET == 0 && host.read(STATUS) & NOT_READY == 0
        }) {
            return Err(errno::EIO);
        }

        let structure = read(STRUCTURE_2);
        let spare = (structure >> 21 & 31) << 5 | structure >> 27;
        if spare > 0 {
            // The controller keeps its own data there.
            let table = Page::new()?;
            for i in 0..spare as usize {
                let place = (i * 8 < 4096).then_some(i * 8).ok_or(errno::ENOMEM)?;
                table.set_address(place, Page::new()?.phys(0));
            }
            main.set_address(0, table.phys(0));
        }
        let slots = (read(STRUCTURE_1) & 0xFF).min(ADDRESSES as u32);
        host.write(CONFIGURE, slots);
        host.write_address(DEVICES, main.phys(0));
        host.write_address(COMMAND_RING, host.commands.place() | 1);
        main.set_address(EVENT_TABLE, rings.phys(EVENT_RING));
        main.set(EVENT_TABLE + 8, EVENTS as u32);
        const INTERRUPTER: usize = 0x20;
        host.write_runtime(INTERRUPTER + 0x08, 1);
        host.write_runtime(INTERRUPTER + 0x18, rings.phys(EVENT_RING) as u32);
        host.write_runtime(INTERRUPTER + 0x1C, (rings.phys(EVENT_RING) >> 32) as u32);
        host.write_runtime(INTERRUPTER + 0x10, main.phys(EVENT_TABLE) as u32);
        host.write_runtime(INTERRUPTER + 0x14, (main.phys(EVENT_TABLE) >> 32) as u32);
        host.write(COMMAND, RUN);
        wait(50, || host.read(STATUS) & HALTED == 0);
        for port in 0..host.ports {
            host.set_port(port, PORT_POWER);
        }
        Ok(host)
    }

    /// `offset` is the place of the first additional ability, in units of 4 bytes.
    fn take_from_bios(&self, offset: u32) {
        const LEGACY: u32 = 1;
        const BIOS: u32 = 1 << 16;
        const SYSTEM: u32 = 1 << 24;
        let mut place = self.registers + offset as usize * 4;
        let mut next = offset;
        for _ in 0..64 {
            if next == 0 {
                break;
            }
            let register = place as *mut u32;
            // SAFETY: the kernel mapped all registers of the controller.
            let read = |register: *mut u32| unsafe { read_volatile(register) };
            let ability = read(register);
            if ability == !0 {
                break;
            }
            if ability & 0xFF == LEGACY {
                // SAFETY: as above. The BIOS lets go of the controller.
                unsafe { write_volatile(register, ability | SYSTEM) };
                wait(500, || read(register) & BIOS == 0);
                // SAFETY: as above. The BIOS is no longer called when something changes.
                unsafe { write_volatile(register.add(1), 0xE000_0000) };
            }
            next = ability >> 8 & 0xFF;
            place += next as usize * 4;
        }
    }

    fn read(&self, offset: usize) -> u32 {
        // SAFETY: the kernel mapped all registers of the controller.
        unsafe { read_volatile((self.control + offset) as *const u32) }
    }

    fn write(&self, offset: usize, value: u32) {
        // SAFETY: as above. The controller only gets addresses of its own pages.
        unsafe { write_volatile((self.control + offset) as *mut u32, value) };
    }

    fn write_address(&self, offset: usize, address: u64) {
        self.write(offset, address as u32);
        self.write(offset + 4, (address >> 32) as u32);
    }

    fn write_runtime(&self, offset: usize, value: u32) {
        // SAFETY: as above.
        unsafe { write_volatile((self.runtime + offset) as *mut u32, value) };
    }

    /// Tells the controller that there are new entries. Device 0 stands for commands.
    fn ring(&self, (device, endpoint): (u32, u32)) {
        let place = self.doorbells + device as usize * 4;
        // SAFETY: as above.
        unsafe { write_volatile(place as *mut u32, endpoint) };
    }

    fn port_state(&self, port: u8) -> u32 {
        self.read(PORTS + usize::from(port) * 16)
    }

    fn set_port(&self, port: u8, bits: u32) {
        let state = self.port_state(port) & PORT_KEEP;
        self.write(PORTS + usize::from(port) * 16, state | bits);
    }

    /// Takes the answers of the controller.
    fn poll(&mut self) {
        let ring = self.commands.page;
        for _ in 0..EVENTS {
            let place = EVENT_RING + self.next_event * ENTRY;
            let kind = ring.get(place + 12);
            if kind & 1 != self.event_cycle {
                return;
            }
            let entry = u64::from(ring.get(place)) | u64::from(ring.get(place + 4)) << 32;
            let state = ring.get(place + 8);
            let (code, device) = (state >> 24, kind >> 24);
            match kind >> 10 & 63 {
                COMMAND_EVENT => self.answer = Some((entry, code, device)),
                TRANSFER_EVENT => {
                    let target = (device, kind >> 16 & 31);
                    let mut waiting = self.waiting.iter_mut().flatten();
                    let found = waiting.find(|w| w.target == target && w.result.is_none());
                    if let Some(waiting) = found {
                        let left = (state & 0xFF_FFFF) as usize;
                        if !matches!(code, SUCCESS | SHORT_PACKET) {
                            waiting.result = Some(Err(errno::EIO));
                        } else if entry == waiting.entry {
                            waiting.result = Some(Ok(waiting.bytes.saturating_sub(left)));
                        }
                    }
                }
                _ => {}
            }
            self.next_event += 1;
            if self.next_event == EVENTS {
                self.next_event = 0;
                self.event_cycle ^= 1;
            }
            const DONE: u32 = 1 << 3;
            let next = ring.phys(EVENT_RING + self.next_event * ENTRY);
            self.write_runtime(0x38, next as u32 | DONE);
            self.write_runtime(0x3C, (next >> 32) as u32);
        }
    }

    /// Runs a command and returns the number of the device in the answer.
    fn command(&mut self, address: u64, kind: u32) -> Result<u32> {
        let entry = [address as u32, (address >> 32) as u32, 0, kind];
        let entry = self.commands.push(entry);
        self.answer = None;
        self.ring((0, 0));
        let mut result = Err(errno::EIO);
        wait(500, || {
            self.poll();
            match self.answer {
                Some((answered, code, device)) if answered == entry => {
                    if code == SUCCESS {
                        result = Ok(device);
                    }
                    true
                }
                _ => false,
            }
        });
        result
    }

    /// Place of a value for the next command. Part 0 tells which parts are new, 1 is the device.
    fn input(&self, part: u32, word: usize) -> usize {
        part as usize * self.part + word * 4
    }

    fn set_input(&self, part: u32, words: &[u32]) {
        for (i, word) in words.iter().enumerate() {
            self.memory.set(self.input(part, i), *word);
        }
    }

    /// Describes an endpoint. `kind` is 4 for commands, 7 for reports, 2 for data to disks and 6
    /// for data from them.
    fn set_endpoint(&self, number: u32, kind: u32, packet: u16, ring: &Ring) {
        // Reports are read every 8 ms.
        let interval = if kind == 7 { 6 << 16 } else { 0 };
        let packet = u32::from(packet);
        let place = ring.place() | u64::from(ring.cycle);
        let state = 3 << 1 | kind << 3 | packet << 16;
        let (low, high) = (place as u32, (place >> 32) as u32);
        let most = if kind == 7 { packet << 16 } else { 0 };
        self.set_input(number + 1, &[interval, state, low, high, 8 | most]);
    }

    /// Runs a command with the values of [`Self::set_input`].
    fn configure(&mut self, device: u32, kind: u32) -> Result<()> {
        self.command(self.memory.phys(0), kind | device << 24)
            .map(drop)
    }

    /// The device behind an address, and its place in the list.
    fn device(&self, address: u8) -> Result<(u8, Device)> {
        let address = if address == 0 { self.new } else { address };
        let device = self.devices[usize::from(address)];
        Ok((address, device.ok_or(errno::ENODEV)?))
    }

    fn open_endpoint(
        &mut self,
        endpoint: &Endpoint,
        number: u32,
        kind: u32,
        hub_ports: u8,
    ) -> Result<()> {
        let (address, mut device) = self.device(endpoint.address)?;
        let free = device.reports.iter().position(Option::is_none);
        let free = free.ok_or(errno::ENOMEM)?;
        let page = self.pages[usize::from(address)];
        let start = REPORT_RINGS + free * REPORT_ENTRIES * ENTRY;
        let ring = Ring::new(page, start, REPORT_ENTRIES);
        device.reports[free] = Some((number, ring));
        self.devices[usize::from(address)] = Some(device);

        self.memory.clear(0..2304);
        self.set_input(0, &[0, 1 | 1 << number]);
        let last = device.reports.iter().flatten().map(|report| report.0);
        let last = last.max().unwrap_or(1);
        let is_hub = u32::from(hub_ports > 0) << 26;
        let first = page.get(0) & 0x07FF_FFFF | is_hub | last << 27;
        let second = page.get(4) | u32::from(hub_ports) << 24;
        self.set_input(1, &[first, second, page.get(8)]);
        self.set_endpoint(number, kind, endpoint.packet, &ring);
        self.configure(device.number, CONFIGURE_ENDPOINT)
    }

    /// Makes an endpoint work again after an error.
    fn repair(&mut self, device: u32, endpoint: u32, ring: &Ring) {
        let target = device << 24 | endpoint << 16;
        // One of them fails, depending on what has happened.
        let _ = self.command(0, STOP_ENDPOINT | target);
        let _ = self.command(0, RESET_ENDPOINT | target);
        let place = ring.place() | u64::from(ring.cycle);
        let _ = self.command(place, SET_PLACE | target);
    }
}

/// Number of an endpoint that sends something, for the controller.
fn endpoint_number(endpoint: &Endpoint) -> u32 {
    u32::from(endpoint.number) * 2 + 1
}

impl Host for Xhci {
    const NETWORK: bool = true;

    fn ports(&self) -> u8 {
        self.ports
    }

    fn port(&self, port: u8) -> Port {
        let state = self.port_state(port);
        if state & CONNECTION_CHANGED != 0 {
            self.set_port(port, CONNECTION_CHANGED);
        }
        let speed = match state >> 10 & 15 {
            2 => Speed::Low,
            3 => Speed::High,
            4.. => Speed::Super,
            _ => Speed::Full,
        };
        Port {
            connected: state & CONNECTED != 0,
            changed: state & CONNECTION_CHANGED != 0,
            speed,
        }
    }

    fn reset(&self, port: u8) {
        self.set_port(port, PORT_RESET);
        wait(200, || self.port_state(port) & RESET_DONE != 0);
        self.set_port(port, RESET_DONE);
        sleep(20);
    }

    fn prepare(&mut self, address: u8, (hub, port): Place, speed: Speed) -> Result<()> {
        self.forget(address);
        let number = self.command(0, ENABLE_SLOT)?;
        let page = self.pages[usize::from(address)];
        page.clear(0..CONTROL_RING);
        let mut device = Device {
            number,
            speed,
            port: u32::from(port) + 1,
            route: 0,
            depth: 0,
            translator: 0,
            control: Ring::new(page, CONTROL_RING, CONTROL_ENTRIES),
            reports: [None; MAX_REPORT_RINGS],
        };
        if hub != 0 {
            let (_, parent) = self.device(hub)?;
            device.port = parent.port;
            device.route = parent.route | u32::from(port) << (4 * parent.depth);
            device.depth = parent.depth + 1;
            device.translator = match (parent.speed, speed) {
                (_, Speed::High) => 0,
                (Speed::High, _) => parent.number | u32::from(port) << 8,
                _ => parent.translator,
            };
        }
        self.devices[usize::from(address)] = Some(device);
        self.new = address;
        self.main.set_address(number as usize * 8, page.phys(0));

        self.memory.clear(0..2304);
        self.set_input(0, &[0, 0b11]);
        let (speed, packet) = match speed {
            Speed::Full => (1, 8),
            Speed::Low => (2, 8),
            Speed::High => (3, 64),
            Speed::Super => (4, 512),
        };
        let first = device.route | speed << 20 | 1 << 27;
        self.set_input(1, &[first, device.port << 16, device.translator]);
        self.set_endpoint(1, 4, packet, &device.control);
        self.configure(number, ADDRESS_DEVICE)
    }

    /// The controller has chosen an address. Only the size of packets is new.
    fn set_address(&mut self, control: &Endpoint, _: u8) -> Result<()> {
        let (_, device) = self.device(0)?;
        self.memory.clear(0..2304);
        self.set_input(0, &[0, 0b10]);
        self.set_endpoint(1, 4, control.packet, &device.control);
        self.configure(device.number, EVALUATE)
    }

    fn open(&mut self, endpoint: &Endpoint, hub_ports: u8) -> Result<()> {
        self.open_endpoint(endpoint, endpoint_number(endpoint), 7, hub_ports)
    }

    fn open_disk(&mut self, from: &Endpoint, to: &Endpoint) -> Result<()> {
        self.open_endpoint(from, endpoint_number(from), 6, 0)?;
        self.open_endpoint(to, endpoint_number(to) - 1, 2, 0)
    }

    /// The controller keeps count of packets itself.
    fn transfer(
        &mut self,
        to: &Endpoint,
        token: Token,
        _: &mut bool,
        data: &mut [u8],
    ) -> Result<usize> {
        let number = endpoint_number(to) - u32::from(token == Token::Out);
        let buffer = self.data.0.user_va as *mut u8;
        let place = self.data.phys(0);
        // Zero-length packet (ZLP) for Bulk OUT framing termination.
        if data.is_empty() {
            let (address, mut device) = self.device(to.address)?;
            let mut rings = device.reports.iter_mut().flatten();
            let ring = rings.find(|ring| ring.0 == number).ok_or(errno::ENODEV)?;
            let flags = NORMAL | REPORT | REPORT_SHORT;
            let entry = ring.1.push([0, 0, 0, flags]);
            let ring = ring.1;
            self.devices[usize::from(address)] = Some(device);
            let target = (device.number, number);
            self.waiting[DISK] = Some(Waiting {
                device: address,
                target,
                entry,
                bytes: 0,
                result: None,
            });
            self.ring(target);
            let mut result = None;
            wait(DISK_MS, || {
                result = self.done(DISK);
                result.is_some()
            });
            self.waiting[DISK] = None;
            let Some(Ok(_)) = result else {
                self.repair(device.number, number, &ring);
                return Err(errno::EIO);
            };
            return Ok(0);
        }
        let mut done = 0;
        for part in data.chunks_mut(PAGE) {
            if token == Token::Out {
                // SAFETY: parts are not longer than the page, which the controller does not use now.
                unsafe { buffer.copy_from_nonoverlapping(part.as_ptr(), part.len()) };
            }
            compiler_fence(Ordering::SeqCst);
            let (address, mut device) = self.device(to.address)?;
            let mut rings = device.reports.iter_mut().flatten();
            let ring = rings.find(|ring| ring.0 == number).ok_or(errno::ENODEV)?;
            let flags = NORMAL | REPORT | REPORT_SHORT;
            let (low, high) = (place as u32, (place >> 32) as u32);
            let entry = ring.1.push([low, high, part.len() as u32, flags]);
            let ring = ring.1;
            self.devices[usize::from(address)] = Some(device);
            let target = (device.number, number);
            self.waiting[DISK] = Some(Waiting {
                device: address,
                target,
                entry,
                bytes: part.len(),
                result: None,
            });
            self.ring(target);
            let mut result = None;
            wait(DISK_MS, || {
                result = self.done(DISK);
                result.is_some()
            });
            self.waiting[DISK] = None;
            compiler_fence(Ordering::SeqCst);
            let Some(Ok(bytes)) = result else {
                self.repair(device.number, number, &ring);
                return Err(errno::EIO);
            };
            if token == Token::In {
                // SAFETY: as above.
                unsafe { buffer.copy_to_nonoverlapping(part.as_mut_ptr(), bytes) };
            }
            done += bytes;
            if bytes < part.len() {
                break;
            }
        }
        Ok(done)
    }

    fn listen(&mut self, from: &Endpoint, _: bool) -> Result<()> {
        let number = endpoint_number(from);
        let (address, mut device) = self.device(from.address)?;
        let mut rings = device.reports.iter_mut().flatten();
        let ring = rings.find(|ring| ring.0 == number).ok_or(errno::ENODEV)?;
        let place = self.net_rx.phys(0);
        let (low, high) = (place as u32, (place >> 32) as u32);
        let flags = NORMAL | REPORT | REPORT_SHORT;
        let entry = ring.1.push([low, high, FRAME_ROOM as u32, flags]);
        self.devices[usize::from(address)] = Some(device);
        let target = (device.number, number);
        self.waiting[NET_RX] = Some(Waiting {
            device: address,
            target,
            entry,
            bytes: FRAME_ROOM,
            result: None,
        });
        self.ring(target);
        Ok(())
    }

    fn heard(&mut self, frame: &mut [u8; FRAME_ROOM]) -> Option<Result<usize>> {
        let result = self.done(NET_RX)?;
        let waiting = self.waiting[NET_RX].take();
        compiler_fence(Ordering::SeqCst);
        match result {
            Ok(bytes) => {
                let bytes = bytes.min(FRAME_ROOM);
                // SAFETY: `net_rx` is mapped for 4096 bytes and transfer finished.
                unsafe {
                    (self.net_rx.0.user_va as *const u8)
                        .copy_to_nonoverlapping(frame.as_mut_ptr(), bytes);
                }
                Some(Ok(bytes))
            }
            Err(code) => {
                if let Some(w) = waiting
                    && let Ok((_, device)) = self.device(w.device)
                    && let Some((_, ring)) =
                        device.reports.iter().flatten().find(|r| r.0 == w.target.1)
                {
                    self.repair(w.target.0, w.target.1, ring);
                }
                Some(Err(code))
            }
        }
    }

    fn stop_listening(&mut self) {
        self.stop(NET_RX);
    }

    fn start_send(&mut self, to: &Endpoint, _: bool, data: &[u8]) -> Result<()> {
        if data.len() > FRAME_ROOM {
            return Err(errno::EINVAL);
        }
        let number = endpoint_number(to) - 1;
        let (address, mut device) = self.device(to.address)?;
        let mut rings = device.reports.iter_mut().flatten();
        let ring = rings.find(|ring| ring.0 == number).ok_or(errno::ENODEV)?;
        let flags = NORMAL | REPORT | REPORT_SHORT;
        let entry = if data.is_empty() {
            ring.1.push([0, 0, 0, flags])
        } else {
            let buffer = self.net_tx.0.user_va as *mut u8;
            // SAFETY: `data.len() <= FRAME_ROOM == PAGE` and `net_tx` is idle while `NET_TX` is free.
            unsafe { buffer.copy_from_nonoverlapping(data.as_ptr(), data.len()) };
            compiler_fence(Ordering::SeqCst);
            let place = self.net_tx.phys(0);
            let (low, high) = (place as u32, (place >> 32) as u32);
            ring.1.push([low, high, data.len() as u32, flags])
        };
        self.devices[usize::from(address)] = Some(device);
        let target = (device.number, number);
        self.waiting[NET_TX] = Some(Waiting {
            device: address,
            target,
            entry,
            bytes: data.len(),
            result: None,
        });
        self.ring(target);
        Ok(())
    }

    fn sent(&mut self) -> Option<Result<usize>> {
        let result = self.done(NET_TX)?;
        let waiting = self.waiting[NET_TX].take();
        compiler_fence(Ordering::SeqCst);
        if result.is_err()
            && let Some(w) = waiting
            && let Ok((_, device)) = self.device(w.device)
            && let Some((_, ring)) = device.reports.iter().flatten().find(|r| r.0 == w.target.1)
        {
            self.repair(w.target.0, w.target.1, ring);
        }
        Some(result)
    }

    fn stop_sending(&mut self) {
        if let Some(w) = self.waiting[NET_TX].take()
            && let Ok((_, device)) = self.device(w.device)
            && let Some((_, ring)) = device.reports.iter().flatten().find(|r| r.0 == w.target.1)
        {
            self.repair(w.target.0, w.target.1, ring);
        }
    }

    fn forget(&mut self, address: u8) {
        if let Some(device) = self.devices[usize::from(address)].take() {
            let _ = self.command(0, DISABLE_SLOT | device.number << 24);
            self.main.set_address(device.number as usize * 8, 0);
        }
    }

    fn request_timeout(
        &mut self,
        control: &Endpoint,
        request: [u8; 8],
        data: &mut [u8],
        limit_ms: u64,
    ) -> Result<()> {
        let (address, mut device) = self.device(control.address)?;
        if data.len() > MAX_DATA {
            return Err(errno::EINVAL);
        }
        let [a, b, c, d, e, f, g, h] = request;
        let first = u32::from_le_bytes([a, b, c, d]);
        let second = u32::from_le_bytes([e, f, g, h]);
        const INSIDE: u32 = 1 << 6;
        const IN: u32 = 1 << 16;
        let is_in = (request[0] & 0x80) != 0;
        let trt = if data.is_empty() {
            0
        } else if is_in {
            3 << 16
        } else {
            2 << 16
        };
        let ring = &mut device.control;
        ring.push([first, second, 8, SETUP | INSIDE | trt]);
        if !data.is_empty() {
            self.buffers.clear(CONTROL_DATA..CONTROL_DATA + MAX_DATA);
            if !is_in {
                for (i, chunk) in data.chunks(4).enumerate() {
                    let mut word = [0u8; 4];
                    word[..chunk.len()].copy_from_slice(chunk);
                    self.buffers
                        .set(CONTROL_DATA + i * 4, u32::from_le_bytes(word));
                }
                compiler_fence(Ordering::SeqCst);
            }
            let place = self.buffers.phys(CONTROL_DATA);
            let (low, high) = (place as u32, (place >> 32) as u32);
            let dir = if is_in { IN } else { 0 };
            ring.push([low, high, data.len() as u32, DATA | dir]);
        }
        let direction = if data.is_empty() || !is_in { IN } else { 0 };
        let entry = ring.push([0, 0, 0, END | direction | REPORT]);
        let ring = *ring;
        self.devices[usize::from(address)] = Some(device);
        let target = (device.number, 1);
        self.waiting[0] = Some(Waiting {
            device: address,
            target,
            entry,
            bytes: 0,
            result: None,
        });
        self.ring(target);
        let mut result = None;
        wait(limit_ms, || {
            result = self.done(0);
            result.is_some()
        });
        self.waiting[0] = None;
        match result {
            Some(Ok(_)) => {
                if is_in {
                    for (i, byte) in data.iter_mut().enumerate() {
                        let word = self.buffers.get(CONTROL_DATA + i / 4 * 4);
                        *byte = word.to_le_bytes()[i % 4];
                    }
                }
                Ok(())
            }
            _ => {
                self.repair(device.number, 1, &ring);
                Err(errno::EIO)
            }
        }
    }

    fn buffer(&self, slot: usize) -> *mut u8 {
        (self.buffers.0.user_va + BUFFERS + slot * MAX_PACKET) as *mut u8
    }

    /// Only for reports. The controller keeps count of packets itself.
    fn start(&mut self, slot: usize, to: &Endpoint, _: Token, _: bool, bytes: usize) {
        let Ok((address, mut device)) = self.device(to.address) else {
            return;
        };
        let number = endpoint_number(to);
        let failed = matches!(
            self.waiting[slot],
            Some(Waiting {
                result: Some(Err(_)),
                ..
            })
        );
        let mut reports = device.reports.iter_mut().flatten();
        let Some((_, ring)) = reports.find(|report| report.0 == number) else {
            return;
        };
        if failed {
            self.repair(device.number, number, ring);
        }
        let place = self.buffers.phys(BUFFERS + slot * MAX_PACKET);
        let (low, high) = (place as u32, (place >> 32) as u32);
        let flags = NORMAL | REPORT | REPORT_SHORT;
        let entry = ring.push([low, high, bytes as u32, flags]);
        self.devices[usize::from(address)] = Some(device);
        let target = (device.number, number);
        self.waiting[slot] = Some(Waiting {
            device: address,
            target,
            entry,
            bytes,
            result: None,
        });
        self.ring(target);
    }

    fn done(&mut self, slot: usize) -> Option<Result<usize>> {
        // Also makes waiting programs wait for real time.
        self.read(STATUS);
        self.poll();
        self.waiting[slot].and_then(|waiting| waiting.result)
    }

    fn stop(&mut self, slot: usize) {
        if let Some(waiting) = self.waiting[slot].take()
            && self.devices[usize::from(waiting.device)].is_some()
        {
            let (device, endpoint) = waiting.target;
            let _ = self.command(0, STOP_ENDPOINT | device << 24 | endpoint << 16);
        }
    }
}
