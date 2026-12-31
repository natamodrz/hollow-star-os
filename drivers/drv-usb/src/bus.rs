//! Finds the devices of one controller, and reads their reports.

use core::fmt;
use core::sync::atomic::{AtomicU32, Ordering};

use libdelta::delta_abi::{
    MSG_SD_FLUSH, MSG_SD_INFO, MSG_SD_READ, MSG_SD_WRITE, SD_INFO_CARD, SdIoPacket, errno,
};
use libdelta::{Result, Shm, println, sleep, uptime_ms};
use libdelta_ui::sound::{self, Sound};

use crate::host::{ADDRESSES, Endpoint, Host, MAX_PACKET, Place, SLOTS, Speed, Token};
use crate::input::{self, Buttons, HidTouchpad, Keyboard};
use crate::network::{self, Adapter, Link};
use crate::storage::Storage;
use libhid::media;
use libhid::pointer::{self, Layouts, Moved};
use netstack::usb as usb_net;

const PORTS_MS: u64 = 100;
const TRIES: usize = 3;
const MAX_ERRORS: u8 = 20;
const MAX_DISKS: usize = 2;

// Requests.
const GET: u8 = 1 << 7;
const CLASS: u8 = 1 << 5;
const TO_INTERFACE: u8 = 1;
const TO_PORT: u8 = 3;
const CLEAR: u8 = 1;
const SET: u8 = 3;
const GET_DESCRIPTOR: u8 = 6;
const SET_CONFIGURATION: u8 = 9;
const SET_IDLE: u8 = 10;
const SET_PROTOCOL: u8 = 11;

// Descriptors.
const DEVICE: u8 = 1;
const CONFIGURATION: u8 = 2;
const INTERFACE: u8 = 4;
const ENDPOINT: u8 = 5;
const HID_DESCRIPTOR: u8 = 0x21;
const HUB: u8 = 0x29;
/// HID report descriptor.
const REPORT: u8 = 0x22;
const MAX_REPORT_DESC: usize = 2048;
const BOOT_PROTOCOL: u8 = 0;
const REPORT_PROTOCOL: u8 = 1;

// State of a hub port.
const PORT_RESET: u8 = 4;
const PORT_POWER: u8 = 8;
const CONNECTED: u16 = 1 << 0;
const LOW_SPEED: u16 = 1 << 9;
const HIGH_SPEED: u16 = 1 << 10;
const CONNECTION_CHANGED: u16 = 1 << 0;
const RESET_DONE: u16 = 1 << 4;
/// Feature number of the first change.
const CHANGES: u8 = 16;

#[expect(
    clippy::large_enum_variant,
    reason = "the driver has no heap, and only a few devices"
)]
enum Kind {
    /// A mouse, touchscreen, touchpad, multimedia keys, or a combination thereof.
    Reports {
        layouts: Layouts,
        buttons: Option<Buttons>,
        boot: bool,
    },
    Keyboard(Keyboard),
    Hub {
        ports: u8,
        ready_at: u64,
        scanned: bool,
    },
}

/// Part of a device that sends reports.
struct Source {
    kind: Kind,
    endpoint: Endpoint,
    toggle: bool,
    errors: u8,
    touch: input::Touch,
    pad: HidTouchpad,
}

#[derive(Clone, Copy, Default)]
struct Details {
    vendor: u16,
    product: u16,
    /// Of the first interface.
    class: u8,
    speed: Speed,
}

pub struct Bus<H: Host> {
    host: H,
    devices: [Option<Place>; ADDRESSES],
    /// What they are, for the user.
    details: [Details; ADDRESSES],
    /// Uses the slot after its own number.
    sources: [Option<Source>; SLOTS - 1],
    disks: [Option<Storage>; MAX_DISKS],
    network: Option<Adapter>,
    next_check: u64,
}

impl<H: Host> Bus<H> {
    pub fn new(host: H) -> Self {
        Self {
            host,
            devices: [None; ADDRESSES],
            details: [Details::default(); ADDRESSES],
            sources: [const { None }; SLOTS - 1],
            disks: [const { None }; MAX_DISKS],
            network: None,
            next_check: 0,
        }
    }

    pub fn has_active_network(&self) -> bool {
        self.network.as_ref().is_some_and(Adapter::is_active)
    }

    /// Writes lines for the user, see `SVC_USB`.
    pub fn describe(&self, kind: &str, line: &mut impl FnMut(fmt::Arguments)) {
        line(format_args!("controller {kind} {}", self.host.ports()));
        for (address, details) in self.details.iter().enumerate() {
            let Details {
                vendor,
                product,
                class,
                speed,
            } = details;
            let speed = match speed {
                Speed::Low => "low",
                Speed::Full => "full",
                Speed::High => "high",
                Speed::Super => "super",
            };
            if self.devices[address].is_some() {
                let mut disks = self.disks.iter().flatten();
                let disk = disks.find(|disk| usize::from(disk.address()) == address);
                let mib = disk.map_or(0, |disk| disk.sectors / 2048);
                line(format_args!(
                    "device {vendor:04x}:{product:04x} {class} {speed} {mib}"
                ));
            }
        }
    }

    pub fn tick(&mut self, link: &mut Option<Link>) {
        if uptime_ms() >= self.next_check {
            self.check_ports(link);
            self.next_check = uptime_ms() + PORTS_MS;
        }
        for disk in self.disks.iter_mut().flatten() {
            let had_card = disk.sectors > 0;
            if disk.check(&mut self.host) {
                static LAST: AtomicU32 = AtomicU32::new(0);
                disk.number = LAST.fetch_add(1, Ordering::Relaxed) + 1;
                println!("[usb]    Disk {}: {} MiB", disk.number, disk.sectors / 2048);
                sound::play(Sound::Connect);
            } else if had_card && disk.sectors == 0 {
                sound::play(Sound::Disconnect);
            }
        }
        for i in 0..self.sources.len() {
            self.check_source(i, link);
        }
        if let (Some(adapter), Some(link)) = (&mut self.network, link.as_mut()) {
            adapter.exchange(&mut self.host, link);
        }
    }

    /// Numbers of the disks that can be used.
    pub fn disks(&self) -> impl Iterator<Item = u32> {
        let disks = self.disks.iter().flatten();
        disks
            .filter(|disk| disk.sectors > 0)
            .map(|disk| disk.number)
    }

    /// Answers a request for one of our disks.
    pub fn use_disk(&mut self, tag: u64, request: &mut SdIoPacket) -> Option<Result<()>> {
        let mut disks = self.disks.iter_mut().flatten();
        let number = u32::try_from(request.status).ok()?;
        let disk = disks.find(|disk| disk.sectors > 0 && disk.number == number)?;
        Some(answer(disk, &mut self.host, tag, request))
    }

    fn check_ports(&mut self, link: &mut Option<Link>) {
        for port in 0..self.host.ports() {
            let state = self.host.port(port);
            if !state.changed && state.connected == self.devices.contains(&Some((0, port))) {
                continue;
            }
            self.detach((0, port), link);
            if !state.connected {
                continue;
            }
            // The plug may still be moving.
            sleep(100);
            let mut connected = true;
            for _ in 0..TRIES {
                self.host.reset(port);
                let state = self.host.port(port);
                connected = state.connected;
                if !connected || self.attach((0, port), state.speed).is_ok() {
                    break;
                }
            }
            if !connected {
                continue; // Another controller has taken it.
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
        // Proactively scan hub ports once power-on settle time has elapsed so devices already
        // attached behind internal/cascaded hubs (e.g. Genesys Logic hubs) are never missed.
        let now = uptime_ms();
        for index in 0..self.sources.len() {
            let scan = match &mut self.sources[index] {
                Some(Source {
                    kind:
                        Kind::Hub {
                            ports,
                            ready_at,
                            scanned,
                        },
                    endpoint,
                    ..
                }) if !*scanned && now >= *ready_at => {
                    *scanned = true;
                    Some((endpoint.address, *ports))
                }
                _ => None,
            };
            if let Some((hub, ports)) = scan {
                for port in 1..=ports {
                    let _ = self.check_hub_port(hub, port, link);
                }
            }
        }
    }

    fn check_source(&mut self, index: usize, link: &mut Option<Link>) {
        let Some(source) = &mut self.sources[index] else {
            return;
        };
        match &mut source.kind {
            Kind::Keyboard(keyboard) => keyboard.repeat(),
            Kind::Reports {
                buttons: Some(buttons),
                ..
            } => buttons.repeat(),
            _ => {}
        }
        source.touch.tick();
        source.pad.tick();
        let slot = index + 1;
        let Some(result) = self.host.done(slot) else {
            return;
        };
        let mut report = [0; MAX_PACKET];
        let mut hub = None;
        match result {
            Ok(bytes) => {
                let len = bytes.min(report.len());
                self.host.read(slot, &mut report[..len]);
                source.toggle = !source.toggle;
                source.errors = 0;
                match &mut source.kind {
                    _ if bytes == 0 => {}
                    Kind::Keyboard(keyboard) => {
                        keyboard.report(*report.first_chunk().expect("8 bytes"));
                    }
                    Kind::Reports {
                        layouts, buttons, ..
                    } => {
                        let report = &report[..len];
                        if let Some(moved) = layouts.mouse.and_then(|layout| layout.read(report)) {
                            source.touch.handle(moved, layouts.touchpad.is_some());
                        }
                        if let Some(frame) = layouts.touchpad.and_then(|pad| pad.read(report)) {
                            source.pad.handle(frame);
                        }
                        if let Some(buttons) = buttons {
                            buttons.report(report);
                        }
                    }
                    Kind::Hub { .. } => hub = Some(source.endpoint.address),
                }
            }
            Err(_) if source.errors >= MAX_ERRORS => return,
            Err(_) => source.errors += 1,
        }
        self.listen(index);
        if let Some(hub) = hub {
            let changes = u16::from_le_bytes([report[0], report[1]]);
            for port in (1..16).filter(|port| changes & 1 << port != 0) {
                let _ = self.check_hub_port(hub, port, link);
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

    fn check_hub_port(&mut self, hub: u8, port: u8, link: &mut Option<Link>) -> Result<()> {
        let control = self.control_of(hub)?;
        let (state, changes) = self.hub_port(&control, port)?;
        for change in (0..5).filter(|change| changes & 1 << change != 0) {
            self.port_feature(&control, CLEAR, CHANGES + change, port)?;
        }
        let connected = state & CONNECTED != 0;
        let known = self.devices.contains(&Some((hub, port)));
        if changes & CONNECTION_CHANGED == 0 && connected == known {
            return Ok(());
        }
        self.detach((hub, port), link);
        if !connected {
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
            let speed = match state.0 {
                state if state & LOW_SPEED != 0 => Speed::Low,
                state if state & HIGH_SPEED != 0 => Speed::High,
                _ => Speed::Full,
            };
            if self.attach((hub, port), speed).is_ok() {
                break;
            }
        }
        Ok(())
    }

    fn hub_port(&mut self, control: &Endpoint, port: u8) -> Result<(u16, u16)> {
        let mut data = [0; 4];
        let request = [GET | CLASS | TO_PORT, 0, 0, 0, port, 0, 4, 0];
        self.host.request(control, request, &mut data)?;
        let [a, b, c, d] = data;
        Ok((u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d])))
    }

    fn port_feature(&mut self, control: &Endpoint, what: u8, feature: u8, port: u8) -> Result<()> {
        let request = [CLASS | TO_PORT, what, feature, 0, port, 0, 0, 0];
        self.host.request(control, request, &mut [])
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

    fn detach(&mut self, place: Place, link: &mut Option<Link>) {
        let Some(address) = self.devices.iter().position(|d| *d == Some(place)) else {
            return;
        };
        self.devices[address] = None;
        if self
            .network
            .as_ref()
            .is_some_and(|adapter| usize::from(adapter.device()) == address)
        {
            self.host.stop_listening();
            self.host.stop_sending();
            self.network = None;
            if let Some(link) = link.as_mut() {
                link.set_adapter(None);
            }
            sound::play(Sound::Disconnect);
        }
        for disk in &mut self.disks {
            let gone = disk.take_if(|disk| usize::from(disk.address()) == address);
            if gone.is_some_and(|disk| disk.sectors > 0) {
                sound::play(Sound::Disconnect);
            }
        }
        for index in 0..self.sources.len() {
            let source = &mut self.sources[index];
            if let Some(gone) = source.take_if(|s| usize::from(s.endpoint.address) == address) {
                self.host.stop(index + 1);
                let is_silent = matches!(
                    &gone.kind,
                    Kind::Reports { layouts, .. } if layouts.is_empty()
                );
                if !is_silent {
                    sound::play(Sound::Disconnect);
                }
                // Releases the keys.
                match gone.kind {
                    Kind::Keyboard(mut keyboard) => keyboard.report([0; 8]),
                    Kind::Reports {
                        buttons: Some(mut buttons),
                        ..
                    } => buttons.release(),
                    _ => {}
                }
            }
        }
        for port in 1..16 {
            self.detach((address as u8, port), link);
        }
        self.host.forget(address as u8);
    }

    /// Prepares a device that has just been reset.
    fn attach(&mut self, place: Place, speed: Speed) -> Result<()> {
        let free = self.devices[1..].iter().position(|d| d.is_none());
        let address = free.ok_or(errno::ENOMEM)? as u8 + 1;
        let mut control = Endpoint {
            address: 0,
            number: 0,
            speed,
            packet: if speed == Speed::Super { 512 } else { 8 },
        };
        self.host.prepare(address, place, speed)?;
        let mut data = [0; 1024];
        self.descriptor(&control, DEVICE, 0, &mut data[..8])?;
        if speed != Speed::Super {
            control.packet = u16::from(data[7]).clamp(8, MAX_PACKET as u16);
        }
        self.host.set_address(&control, address)?;
        sleep(10);
        control.address = address;
        let mut details = Details {
            speed,
            ..Details::default()
        };
        let mut num_configs = 1u8;
        if self
            .descriptor(&control, DEVICE, 0, &mut data[..18])
            .is_ok()
        {
            details.vendor = u16::from_le_bytes([data[8], data[9]]);
            details.product = u16::from_le_bytes([data[10], data[11]]);
            num_configs = data[17].clamp(1, 8);
        }
        // Scan USB configurations so multi-configuration phones (e.g. iPhone Config 4 for ipheth
        // or Android secondary NCM/RNDIS configs) automatically pick their network configuration.
        let mut chosen_len = self.read_config(&control, 0, &mut data)?;
        let mut net_desc = if H::NETWORK {
            usb_net::find_adapter(details.vendor, &data[..chosen_len])
        } else {
            None
        };
        if H::NETWORK && net_desc.is_none() && num_configs > 1 {
            let mut probe = [0u8; 1024];
            for idx in 1..num_configs {
                if let Ok(len) = self.read_config(&control, idx, &mut probe)
                    && let Some(found) = usb_net::find_adapter(details.vendor, &probe[..len])
                {
                    data[..len].copy_from_slice(&probe[..len]);
                    chosen_len = len;
                    net_desc = Some(found);
                    break;
                }
            }
        }
        let length = chosen_len;
        let number = data[5];
        let request = [0, SET_CONFIGURATION, number, 0, 0, 0, 0, 0];
        self.host.request(&control, request, &mut [])?;
        self.devices[usize::from(address)] = Some(place);
        // The first interface follows the configuration.
        if data[10] == INTERFACE {
            details.class = data[14];
        }
        self.details[usize::from(address)] = details;

        if H::NETWORK
            && self.network.is_none()
            && let Some(desc) = net_desc
        {
            let from = Endpoint {
                number: desc.bulk_in.0,
                packet: desc.bulk_in.1,
                ..control
            };
            let to = Endpoint {
                number: desc.bulk_out.0,
                packet: desc.bulk_out.1,
                ..control
            };
            // Let the phone's USB gadget driver finish binding the new configuration, then
            // negotiate CDC-NCM parameters and select the data alternate setting *before* xHCI
            // CONFIGURE_ENDPOINT (`open_disk`) so endpoints are active and aligned.
            sleep(10);
            match network::prepare_interface(&mut self.host, &control, desc)
                .and_then(|ncm_params| self.host.open_disk(&from, &to).map(|()| ncm_params))
            {
                Ok(ncm_params) => {
                    self.network = Some(Adapter::new(desc, ncm_params, control, from, to));
                    sound::play(Sound::Connect);
                }
                Err(code) => {
                    println!(
                        "[usb]    {} setup failed: error {code}",
                        desc.protocol.name()
                    );
                }
            }
            // Smartphones expose extra audio/HID/usbmux interfaces alongside tethering; skip
            // probing them as HID peripherals so stalled control requests cannot delay attach.
            return Ok(());
        }

        let mut rest = &data[..length];
        // Number of the interface, its kind if we can use it, and optional HID report descriptor len.
        let mut interface = (0u8, None, 0usize);
        // The same for a disk, with its endpoints.
        let mut disk = None;
        let mut ends = [None; 2];
        while let [size, kind, ..] = *rest
            && size >= 2
            && let Some((part, next)) = rest.split_at_checked(size.into())
        {
            rest = next;
            match (kind, part) {
                (INTERFACE, [_, _, number, _, _, class, subclass, protocol, ..]) => {
                    // Commands that are sent as they are, in the first kind of the interface.
                    let is_disk = (class, subclass, protocol, part[3]) == (&8, &6, &0x50, 0);
                    disk = is_disk.then_some(*number);
                    interface = match (class, subclass, protocol) {
                        (3, 1, 1) => (*number, Some(Kind::Keyboard(Keyboard::default())), 0),
                        (3, 1, 2) => (
                            *number,
                            Some(Kind::Reports {
                                layouts: Layouts {
                                    mouse: Some(pointer::BOOT),
                                    touchpad: None,
                                },
                                buttons: None,
                                boot: true,
                            }),
                            0,
                        ),
                        // Non-boot HID interface: touchpad, touchscreen, mouse, or multimedia keys.
                        (3, ..) => (
                            *number,
                            Some(Kind::Reports {
                                layouts: Layouts::default(),
                                buttons: None,
                                boot: false,
                            }),
                            0,
                        ),
                        (9, ..) => (
                            *number,
                            Some(Kind::Hub {
                                ports: 0,
                                ready_at: 0,
                                scanned: false,
                            }),
                            0,
                        ),
                        _ => (*number, None, 0),
                    };
                }
                (HID_DESCRIPTOR, [_, _, _, _, _, _, 0x22, low, high, ..]) => {
                    interface.2 = usize::from(u16::from_le_bytes([*low, *high]));
                }
                (ENDPOINT, [_, _, endpoint, 3, low, high, ..]) if endpoint & GET != 0 => {
                    if let Some(kind) = interface.1.take() {
                        let packet =
                            (u16::from_le_bytes([*low, *high]) & 0x7FF).clamp(1, MAX_PACKET as u16);
                        let endpoint = Endpoint {
                            number: endpoint & 0xF,
                            packet,
                            ..control
                        };
                        // Non-boot HID interfaces may be sensors or vendor endpoints; don't fail
                        // the whole composite device if one extra interface isn't a pointer/keys.
                        let is_extra = matches!(kind, Kind::Reports { boot: false, .. });
                        let added = self.add(&control, interface.0, kind, endpoint, interface.2);
                        if !is_extra {
                            added?;
                        }
                    }
                }
                (ENDPOINT, [_, _, endpoint, 2, low, high, ..]) if disk.is_some() => {
                    ends[usize::from(endpoint & GET != 0)] = Some(Endpoint {
                        number: endpoint & 0xF,
                        packet: (u16::from_le_bytes([*low, *high]) & 0x7FF).max(8),
                        ..control
                    });
                    if let (Some(interface), [Some(to), Some(from)]) = (disk, ends) {
                        disk = None;
                        self.add_disk(Storage::new(control, interface, from, to), &from, &to)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn add_disk(&mut self, mut disk: Storage, from: &Endpoint, to: &Endpoint) -> Result<()> {
        let free = self.disks.iter_mut().find(|disk| disk.is_none());
        let free = free.ok_or(errno::ENOMEM)?;
        self.host.open_disk(from, to)?;
        disk.identify(&mut self.host)?;
        *free = Some(disk);
        Ok(())
    }

    fn add(
        &mut self,
        control: &Endpoint,
        number: u8,
        mut kind: Kind,
        from: Endpoint,
        report_desc_len: usize,
    ) -> Result<()> {
        let free = self.sources.iter().position(Option::is_none);
        let free = free.ok_or(errno::ENOMEM)?;
        let mut ports = 0;
        if let Kind::Hub {
            ports: hub_ports,
            ready_at,
            ..
        } = &mut kind
        {
            let mut data = [0; 8];
            let request = [GET | CLASS, GET_DESCRIPTOR, 0, HUB, 0, 0, 8, 0];
            self.host.request(control, request, &mut data)?;
            ports = data[2].min(15);
            *hub_ports = ports;
            let settle_ms = (u64::from(data[5]) * 2).clamp(20, 200);
            *ready_at = uptime_ms() + settle_ms;
            for port in 1..=ports {
                self.port_feature(control, SET, PORT_POWER, port)?;
            }
        } else {
            // Read HID report descriptors so wireless mice, touchscreens, and USB HID touchpads
            // (including Synaptics 06cb:2239) decode cleanly regardless of boot-protocol support.
            let mut protocol = BOOT_PROTOCOL;
            let mut send_protocol = true;
            if let Kind::Reports {
                layouts,
                buttons,
                boot,
            } = &mut kind
            {
                send_protocol = *boot;
                let ask_len = if report_desc_len > 0 {
                    report_desc_len.min(MAX_REPORT_DESC)
                } else {
                    1024
                };
                let [len_lo, len_hi] = (ask_len as u16).to_le_bytes();
                let mut descriptor = [0u8; MAX_REPORT_DESC];
                let request = [
                    GET | TO_INTERFACE,
                    GET_DESCRIPTOR,
                    0,
                    REPORT,
                    number,
                    0,
                    len_lo,
                    len_hi,
                ];
                if self
                    .host
                    .request(control, request, &mut descriptor[..ask_len])
                    .is_ok()
                {
                    let slice = &descriptor[..ask_len];
                    if let Some(found) = pointer::layouts(slice) {
                        *layouts = found;
                        protocol = REPORT_PROTOCOL;
                    }
                    if !*boot || protocol == REPORT_PROTOCOL {
                        *buttons = media::layout(slice).map(Buttons::new);
                    }
                }
                let others = self.sources.iter().filter(|source| source.is_none());
                match (layouts.is_empty(), buttons.is_some()) {
                    (true, false) => return Ok(()),
                    // Keep the last slot for mice/keyboards/hubs over multimedia keys.
                    (true, true) if others.count() < 2 => return Ok(()),
                    _ => {}
                }
            }
            if send_protocol {
                let request = [
                    CLASS | TO_INTERFACE,
                    SET_PROTOCOL,
                    protocol,
                    0,
                    number,
                    0,
                    0,
                    0,
                ];
                let _ = self.host.request(control, request, &mut []);
            }
            let idle = [CLASS | TO_INTERFACE, SET_IDLE, 0, 0, number, 0, 0, 0];
            let _ = self.host.request(control, idle, &mut []);
        }
        self.host.open(&from, ports)?;
        // Multimedia keys belong to a keyboard, which has its own sound.
        let is_silent = matches!(
            &kind,
            Kind::Reports { layouts, .. } if layouts.is_empty()
        );
        let name = match &kind {
            Kind::Reports { layouts, .. } if layouts.touchpad.is_some() => "Touchpad",
            Kind::Reports { layouts, .. } if layouts.is_touchscreen() => "Touchscreen",
            Kind::Reports { layouts, .. } if !layouts.is_empty() => "Mouse",
            Kind::Reports { .. } => "Multimedia keys",
            Kind::Keyboard(_) => "Keyboard",
            Kind::Hub { .. } => "Hub",
        };
        if let Kind::Reports { layouts, .. } = &kind
            && !layouts.is_empty()
        {
            // Tells the desktop that there is a pointer.
            input::mouse(Moved::default());
        }
        self.sources[free] = Some(Source {
            kind,
            endpoint: from,
            toggle: false,
            errors: 0,
            touch: input::Touch::default(),
            pad: HidTouchpad::default(),
        });
        self.listen(free);
        println!("[usb]    {name}");
        if !is_silent {
            sound::play(Sound::Connect);
        }
        Ok(())
    }

    fn read_config(&mut self, control: &Endpoint, index: u8, data: &mut [u8]) -> Result<usize> {
        self.descriptor(control, CONFIGURATION, index, &mut data[..9])?;
        let length = usize::from(u16::from_le_bytes([data[2], data[3]])).clamp(9, data.len());
        self.descriptor(control, CONFIGURATION, index, &mut data[..length])?;
        Ok(length)
    }

    fn descriptor(
        &mut self,
        control: &Endpoint,
        kind: u8,
        index: u8,
        data: &mut [u8],
    ) -> Result<()> {
        let [low, high] = (data.len() as u16).to_le_bytes();
        let request = [GET, GET_DESCRIPTOR, index, kind, 0, 0, low, high];
        self.host.request(control, request, data)
    }
}

fn answer(
    disk: &mut Storage,
    host: &mut impl Host,
    tag: u64,
    request: &mut SdIoPacket,
) -> Result<()> {
    const SECTOR: usize = 512;
    match tag {
        MSG_SD_INFO => {
            request.lba = disk.sectors;
            // Sector size and flags in the places that Deck uses.
            request.count = SECTOR as u32;
            // The name is for those who bring memory for it.
            if request.shm_id != 0
                && let Ok(mut memory) = Shm::open(request.shm_id as usize)
                && let Some(place) = memory.first_chunk_mut()
            {
                *place = disk.name;
            }
            request.shm_id = if disk.is_reader() { SD_INFO_CARD } else { 0 };
        }
        MSG_SD_FLUSH => disk.flush(host),
        MSG_SD_READ | MSG_SD_WRITE => {
            let end = request.lba.checked_add(request.count.into());
            if end.is_none_or(|end| end > disk.sectors) {
                return Err(errno::EINVAL);
            }
            let mut memory = Shm::open(request.shm_id as usize)?;
            let bytes = request.count as usize * SECTOR;
            let data = memory.get_mut(..bytes).ok_or(errno::EINVAL)?;
            if tag == MSG_SD_READ {
                disk.read(host, request.lba, data)?;
            } else {
                disk.write(host, request.lba, data)?;
            }
        }
        _ => return Err(errno::ENOSYS),
    }
    Ok(())
}
