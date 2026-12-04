//! Finds the devices of one controller, and reads their reports.

use core::fmt;

use libdelta::delta_abi::errno;
use libdelta::{Result, println, sleep, uptime_ms};
use libdelta_ui::sound::{self, Sound};

use crate::host::{Endpoint, Host, MAX_PACKET, SLOTS, Token, wait};
use crate::input::{self, Keyboard};

/// Addresses of devices, of which 0 is for new ones.
const ADDRESSES: usize = 16;
const PORTS_MS: u64 = 100;
const TRIES: usize = 3;
const MAX_ERRORS: u8 = 20;

// Requests.
const GET: u8 = 1 << 7;
const CLASS: u8 = 1 << 5;
const TO_INTERFACE: u8 = 1;
const TO_PORT: u8 = 3;
const CLEAR: u8 = 1;
const SET: u8 = 3;
const SET_ADDRESS: u8 = 5;
const GET_DESCRIPTOR: u8 = 6;
const SET_CONFIGURATION: u8 = 9;
const SET_IDLE: u8 = 10;
const SET_PROTOCOL: u8 = 11;

// Descriptors.
const DEVICE: u8 = 1;
const CONFIGURATION: u8 = 2;
const INTERFACE: u8 = 4;
const ENDPOINT: u8 = 5;
const HUB: u8 = 0x29;

// State of a hub port.
const PORT_RESET: u8 = 4;
const PORT_POWER: u8 = 8;
const CONNECTED: u16 = 1 << 0;
const LOW_SPEED: u16 = 1 << 9;
const CONNECTION_CHANGED: u16 = 1 << 0;
const RESET_DONE: u16 = 1 << 4;
/// Feature number of the first change.
const CHANGES: u8 = 16;

/// Address of the hub, where 0 is the controller, and number of the port.
type Place = (u8, u8);

#[derive(Default)]
enum Kind {
    #[default]
    Mouse,
    Keyboard(Keyboard),
    Hub,
}

/// Part of a device that sends reports.
struct Source {
    kind: Kind,
    endpoint: Endpoint,
    toggle: bool,
    errors: u8,
}

#[derive(Clone, Copy, Default)]
struct Details {
    vendor: u16,
    product: u16,
    /// Of the first interface.
    class: u8,
    low_speed: bool,
}

pub struct Bus<H: Host> {
    host: H,
    devices: [Option<Place>; ADDRESSES],
    /// What they are, for the user.
    details: [Details; ADDRESSES],
    /// Uses the slot after its own number.
    sources: [Option<Source>; SLOTS - 1],
    next_check: u64,
}

impl<H: Host> Bus<H> {
    pub fn new(host: H) -> Self {
        Self {
            host,
            devices: [None; ADDRESSES],
            details: [Details::default(); ADDRESSES],
            sources: [const { None }; SLOTS - 1],
            next_check: 0,
        }
    }

    /// Writes lines for the user, see `SVC_USB`.
    pub fn describe(&self, kind: &str, line: &mut impl FnMut(fmt::Arguments)) {
        line(format_args!("controller {kind} {}", self.host.ports()));
        for (device, details) in self.devices.iter().zip(&self.details) {
            let Details {
                vendor,
                product,
                class,
                low_speed,
            } = details;
            let speed = if *low_speed { "low" } else { "full" };
            if device.is_some() {
                line(format_args!(
                    "device {vendor:04x}:{product:04x} {class} {speed}"
                ));
            }
        }
    }

    pub fn tick(&mut self) {
        if uptime_ms() >= self.next_check {
            self.check_ports();
            self.next_check = uptime_ms() + PORTS_MS;
        }
        for i in 0..self.sources.len() {
            self.check_source(i);
        }
    }

    fn check_ports(&mut self) {
        for port in 0..self.host.ports() {
            let state = self.host.port(port);
            if !state.changed && state.connected == self.devices.contains(&Some((0, port))) {
                continue;
            }
            self.detach((0, port));
            if !state.connected {
                continue;
            }
            // The plug may still be moving.
            sleep(100);
            for _ in 0..TRIES {
                self.host.reset(port);
                let low_speed = self.host.port(port).low_speed;
                if self.attach((0, port), low_speed).is_ok() {
                    break;
                }
            }
            // Broken devices are not tried again until they are plugged in again.
            if !self.devices.contains(&Some((0, port)))
                && let Some(free) = self.devices[1..].iter_mut().find(|d| d.is_none())
            {
                *free = Some((0, port));
                let address = self.devices.iter().position(|d| *d == Some((0, port)));
                self.details[address.unwrap_or(0)] = Details::default();
            }
        }
    }

    fn check_source(&mut self, index: usize) {
        let Some(source) = &mut self.sources[index] else {
            return;
        };
        if let Kind::Keyboard(keyboard) = &mut source.kind {
            keyboard.repeat();
        }
        let slot = index + 1;
        let Some(result) = self.host.done(slot) else {
            return;
        };
        let mut report = [0; 8];
        let mut hub = None;
        match result {
            Ok(bytes) => {
                self.host.read(slot, &mut report[..bytes.min(8)]);
                source.toggle = !source.toggle;
                source.errors = 0;
                let [a, b, c, d, ..] = report;
                match &mut source.kind {
                    _ if bytes == 0 => {}
                    Kind::Keyboard(keyboard) => keyboard.report(report),
                    Kind::Mouse => input::mouse([a, b, c, d]),
                    Kind::Hub => hub = Some(source.endpoint.address),
                }
            }
            Err(_) if source.errors >= MAX_ERRORS => return,
            Err(_) => source.errors += 1,
        }
        self.listen(index);
        if let Some(hub) = hub {
            let changes = u16::from_le_bytes([report[0], report[1]]);
            for port in (1..16).filter(|port| changes & 1 << port != 0) {
                let _ = self.check_hub_port(hub, port);
            }
        }
    }

    /// Waits for the next report.
    fn listen(&mut self, index: usize) {
        if let Some(source) = &self.sources[index] {
            let bytes = source.endpoint.packet.into();
            let (endpoint, toggle) = (&source.endpoint, source.toggle);
            self.host
                .start(index + 1, endpoint, Token::In, toggle, bytes);
        }
    }

    fn check_hub_port(&mut self, hub: u8, port: u8) -> Result<()> {
        let control = self.control_of(hub)?;
        let (state, changes) = self.hub_port(&control, port)?;
        for change in (0..5).filter(|change| changes & 1 << change != 0) {
            self.port_feature(&control, CLEAR, CHANGES + change, port)?;
        }
        if changes & CONNECTION_CHANGED == 0 {
            return Ok(());
        }
        self.detach((hub, port));
        if state & CONNECTED == 0 {
            return Ok(());
        }
        sleep(100);
        for _ in 0..TRIES {
            self.port_feature(&control, SET, PORT_RESET, port)?;
            let mut state = (0, 0);
            for _ in 0..20 {
                sleep(10);
                state = self.hub_port(&control, port)?;
                if state.1 & RESET_DONE != 0 {
                    break;
                }
            }
            self.port_feature(&control, CLEAR, CHANGES + PORT_RESET, port)?;
            sleep(20);
            if self.attach((hub, port), state.0 & LOW_SPEED != 0).is_ok() {
                break;
            }
        }
        Ok(())
    }

    fn hub_port(&mut self, control: &Endpoint, port: u8) -> Result<(u16, u16)> {
        let mut data = [0; 4];
        let request = [GET | CLASS | TO_PORT, 0, 0, 0, port, 0, 4, 0];
        self.request(control, request, &mut data)?;
        let [a, b, c, d] = data;
        Ok((u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])))
    }

    fn port_feature(&mut self, control: &Endpoint, what: u8, feature: u8, port: u8) -> Result<()> {
        let request = [CLASS | TO_PORT, what, feature, 0, port, 0, 0, 0];
        self.request(control, request, &mut [])
    }

    /// Commands for a hub go to its endpoint 0.
    fn control_of(&self, hub: u8) -> Result<Endpoint> {
        let mut sources = self.sources.iter().flatten();
        let source = sources.find(|source| source.endpoint.address == hub);
        Ok(Endpoint {
            number: 0,
            // All hubs accept packets of this size.
            packet: 8,
            ..source.ok_or(errno::ENODEV)?.endpoint
        })
    }

    fn detach(&mut self, place: Place) {
        let Some(address) = self.devices.iter().position(|d| *d == Some(place)) else {
            return;
        };
        self.devices[address] = None;
        for index in 0..self.sources.len() {
            let source = &mut self.sources[index];
            if let Some(gone) = source.take_if(|s| usize::from(s.endpoint.address) == address) {
                self.host.stop(index + 1);
                sound::play(Sound::Disconnect);
                if let Kind::Keyboard(mut keyboard) = gone.kind {
                    // Releases the keys.
                    keyboard.report([0; 8]);
                }
            }
        }
        for port in 1..16 {
            self.detach((address as u8, port));
        }
    }

    /// Prepares a device that has just been reset.
    fn attach(&mut self, place: Place, low_speed: bool) -> Result<()> {
        let free = self.devices[1..].iter().position(|d| d.is_none());
        let address = free.ok_or(errno::ENOMEM)? as u8 + 1;
        let mut control = Endpoint {
            address: 0,
            number: 0,
            low_speed,
            packet: 8,
        };
        let mut data = [0; 256];
        self.descriptor(&control, DEVICE, &mut data[..8])?;
        control.packet = data[7].clamp(8, MAX_PACKET as u8);
        self.request(&control, [0, SET_ADDRESS, address, 0, 0, 0, 0, 0], &mut [])?;
        sleep(10);
        control.address = address;
        let mut details = Details {
            low_speed,
            ..Details::default()
        };
        if self.descriptor(&control, DEVICE, &mut data[..18]).is_ok() {
            details.vendor = u16::from_le_bytes([data[8], data[9]]);
            details.product = u16::from_le_bytes([data[10], data[11]]);
        }
        self.descriptor(&control, CONFIGURATION, &mut data[..9])?;
        let length = usize::from(u16::from_le_bytes([data[2], data[3]])).clamp(9, data.len());
        self.descriptor(&control, CONFIGURATION, &mut data[..length])?;
        let number = data[5];
        let request = [0, SET_CONFIGURATION, number, 0, 0, 0, 0, 0];
        self.request(&control, request, &mut [])?;
        self.devices[usize::from(address)] = Some(place);
        // The first interface follows the configuration.
        if data[10] == INTERFACE {
            details.class = data[14];
        }
        self.details[usize::from(address)] = details;

        let mut rest = &data[..length];
        // Number of the interface, and its kind if we can use it.
        let mut interface = (0, None);
        while let [size, kind, ..] = *rest
            && size >= 2
            && let Some((part, next)) = rest.split_at_checked(size.into())
        {
            rest = next;
            match (kind, part) {
                (INTERFACE, [_, _, number, _, _, class, subclass, protocol, ..]) => {
                    interface = match (class, subclass, protocol) {
                        (3, 1, 1) => (*number, Some(Kind::Keyboard(Keyboard::default()))),
                        (3, 1, 2) => (*number, Some(Kind::Mouse)),
                        (9, ..) => (*number, Some(Kind::Hub)),
                        _ => (*number, None),
                    };
                }
                (ENDPOINT, [_, _, endpoint, 3, packet, ..]) if endpoint & GET != 0 => {
                    if let Some(kind) = interface.1.take() {
                        let endpoint = Endpoint {
                            number: endpoint & 0xF,
                            packet: (*packet).clamp(1, MAX_PACKET as u8),
                            ..control
                        };
                        self.add(&control, interface.0, kind, endpoint)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn add(&mut self, control: &Endpoint, number: u8, kind: Kind, from: Endpoint) -> Result<()> {
        let free = self.sources.iter().position(Option::is_none);
        let free = free.ok_or(errno::ENOMEM)?;
        let name = match kind {
            Kind::Keyboard(_) => "Keyboard",
            Kind::Mouse => "Mouse",
            Kind::Hub => "Hub",
        };
        if let Kind::Hub = kind {
            let mut data = [0; 8];
            let request = [GET | CLASS, GET_DESCRIPTOR, 0, HUB, 0, 0, 8, 0];
            self.request(control, request, &mut data)?;
            for port in 1..=data[2].min(15) {
                self.port_feature(control, SET, PORT_POWER, port)?;
            }
        } else {
            // The simple reports that all keyboards and mice have, and only after changes.
            for command in [SET_PROTOCOL, SET_IDLE] {
                let request = [CLASS | TO_INTERFACE, command, 0, 0, number, 0, 0, 0];
                // Some devices only know one kind of report.
                let _ = self.request(control, request, &mut []);
            }
        }
        if let Kind::Mouse = kind {
            // Tells the desktop that there is a pointer.
            input::mouse([0; 4]);
        }
        self.sources[free] = Some(Source {
            kind,
            endpoint: from,
            toggle: false,
            errors: 0,
        });
        self.listen(free);
        println!("[usb]    {name}");
        sound::play(Sound::Connect);
        Ok(())
    }

    fn descriptor(&mut self, control: &Endpoint, kind: u8, data: &mut [u8]) -> Result<()> {
        let [low, high] = (data.len() as u16).to_le_bytes();
        let request = [GET, GET_DESCRIPTOR, 0, kind, 0, 0, low, high];
        self.request(control, request, data)
    }

    /// Sends a command, and receives `data` if it asks for some.
    fn request(&mut self, control: &Endpoint, request: [u8; 8], data: &mut [u8]) -> Result<()> {
        self.host.write(0, &request);
        self.packet(control, Token::Setup, false, 8)?;
        let mut toggle = true;
        for part in data.chunks_mut(control.packet.into()) {
            let bytes = self.packet(control, Token::In, toggle, part.len())?;
            self.host.read(0, &mut part[..bytes]);
            toggle = !toggle;
            if bytes < part.len() {
                break;
            }
        }
        let end = if data.is_empty() {
            Token::In
        } else {
            Token::Out
        };
        self.packet(control, end, true, 0).map(drop)
    }

    fn packet(&mut self, to: &Endpoint, token: Token, toggle: bool, bytes: usize) -> Result<usize> {
        const LIMIT_MS: u64 = 500;
        self.host.start(0, to, token, toggle, bytes);
        let mut result = None;
        wait(LIMIT_MS, || {
            result = self.host.done(0);
            result.is_some()
        });
        match result {
            Some(Ok(received)) => Ok(received.min(bytes)),
            Some(error) => error,
            None => {
                self.host.stop(0);
                Err(errno::EIO)
            }
        }
    }
}
