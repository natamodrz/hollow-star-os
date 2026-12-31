#![cfg_attr(not(test), no_std)]

//! The IPv4 network stack of `svc.net` (Standard edition): ARP, IPv4, ICMP echo, UDP, TCP and a
//! DHCP client, for up to [`SOCKETS`] sockets of programs.
//!
//! It owns no card and no clock. The driver gives it received frames with [`Stack::receive`],
//! calls [`Stack::poll`] often with the time in milliseconds, and sends what
//! [`Stack::transmit`] returns. Nothing waits inside: calls that cannot finish yet return
//! `EAGAIN`, and the server asks again later. Everything is in fixed arrays, so a `Stack` can be a
//! `static` (32 KiB for each socket, all zero at the start).
//!
//! Not done: IP fragments, IPv6, TCP window scaling, selective acknowledgements and congestion
//! control (the window of the other side is respected, lost segments are sent again).

pub mod config;
mod dhcp;
pub mod ntp;
mod ring;
mod tcp;
pub mod usb;
pub mod wire;

#[cfg(test)]
mod tests;

pub use delta_abi::errno;
pub use ring::Ring;

use dhcp::Dhcp;
use slots::Slots;
use wire::{be16, checksum, ip_at, pseudo, put16, sum};

pub type Ip = [u8; 4];
pub type Mac = [u8; 6];
pub type Result<T> = core::result::Result<T, isize>;

pub const NO_ADDRESS: Ip = [0; 4];
pub const EVERYONE: Ip = [255; 4];
pub const LOOPBACK: Ip = [127, 0, 0, 1];

/// Sockets at the same time, for all programs.
pub const SOCKETS: usize = if cfg!(test) {
    32
} else if cfg!(target_pointer_width = "64") {
    // A browser alone may have more than a hundred. Those that nobody uses need no memory.
    512
} else {
    64
};
/// Bytes each socket keeps for receiving, and TCP sockets also for sending.
pub const BUFFER: usize = 16 * 1024;
/// Largest Ethernet frame without its checksum.
pub const FRAME: usize = 1514;
/// Largest IP packet.
pub const PACKET: usize = FRAME - 14;
/// Largest UDP datagram.
pub const DATAGRAM: usize = PACKET - 28;

const ARP: u16 = 0x0806;
const IPV4: u16 = 0x0800;
const ICMP: u8 = 1;
const TCP: u8 = 6;
const UDP: u8 = 17;
const FIRST_PORT: u16 = 49152;
/// Bytes before each datagram in the receive buffer: address, port and length.
const DATAGRAM_HEAD: usize = 8;

/// What [`Stack::ready`] reports, with the values of `poll.h`.
pub const READABLE: u16 = 0x001;
pub const WRITABLE: u16 = 0x004;
pub const FAILED: u16 = 0x008;
pub const HANGUP: u16 = 0x010;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Free = 0,
    Tcp,
    Udp,
    /// Echo messages (ping): datagrams are whole ICMP messages, and the local port is the
    /// identifier of the echo requests.
    Icmp,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Closed = 0,
    Listen,
    SynSent,
    SynReceived,
    Established,
    FinWait1,
    FinWait2,
    CloseWait,
    Closing,
    LastAck,
    TimeWait,
}

pub struct Socket {
    kind: Kind,
    state: State,
    local: Ip,
    local_port: u16,
    remote: Ip,
    remote_port: u16,
    rx: Ring<BUFFER>,
    tx: Ring<BUFFER>,
    /// Error to report once (`SO_ERROR`), 0 if none.
    error: isize,
    /// The program has closed it; it goes away when TCP is done.
    released: bool,
    /// Nothing more to send: FIN goes out after the data.
    shut_write: bool,
    shut_read: bool,
    /// The other side sent FIN.
    peer_fin: bool,
    /// Listening socket + 1 for connections that `accept` has not taken yet.
    parent: usize,
    backlog: usize,
    // TCP, as in RFC 793.
    iss: u32,
    snd_una: u32,
    snd_nxt: u32,
    snd_max: u32,
    snd_wnd: u32,
    rcv_nxt: u32,
    mss: u16,
    /// FIN lies between `snd_una` and `snd_nxt`.
    fin_sent: bool,
    /// Milliseconds until sending again, and when; 0 = no timer.
    rto: u64,
    timer: u64,
    retries: u32,
    dup_acks: u32,
    /// Window in our last segment.
    window_sent: u32,
}

impl Socket {
    const EMPTY: Self = Self {
        kind: Kind::Free,
        state: State::Closed,
        local: NO_ADDRESS,
        local_port: 0,
        remote: NO_ADDRESS,
        remote_port: 0,
        rx: Ring::new(),
        tx: Ring::new(),
        error: 0,
        released: false,
        shut_write: false,
        shut_read: false,
        peer_fin: false,
        parent: 0,
        backlog: 0,
        iss: 0,
        snd_una: 0,
        snd_nxt: 0,
        snd_max: 0,
        snd_wnd: 0,
        rcv_nxt: 0,
        mss: 0,
        fin_sent: false,
        rto: 0,
        timer: 0,
        retries: 0,
        dup_acks: 0,
        window_sent: 0,
    };

    /// Makes it unused without clearing the buffers.
    fn reset(&mut self) {
        self.rx.clear();
        self.tx.clear();
        self.kind = Kind::Free;
        self.state = State::Closed;
        (self.local, self.local_port) = (NO_ADDRESS, 0);
        (self.remote, self.remote_port) = (NO_ADDRESS, 0);
        self.error = 0;
        self.released = false;
        self.shut_write = false;
        self.shut_read = false;
        self.peer_fin = false;
        (self.parent, self.backlog) = (0, 0);
        (self.iss, self.snd_una, self.snd_nxt, self.snd_max) = (0, 0, 0, 0);
        (self.snd_wnd, self.rcv_nxt, self.mss) = (0, 0, 0);
        self.fin_sent = false;
        (self.rto, self.timer, self.retries, self.dup_acks) = (0, 0, 0, 0);
        self.window_sent = 0;
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    pub fn state(&self) -> State {
        self.state
    }
}

/// Frames or packets waiting to go out.
struct Queue<const N: usize> {
    data: [[u8; FRAME]; N],
    lens: [usize; N],
    head: usize,
    count: usize,
}

impl<const N: usize> Queue<N> {
    const fn new() -> Self {
        Self {
            data: [[0; FRAME]; N],
            lens: [0; N],
            head: 0,
            count: 0,
        }
    }

    fn push(&mut self, bytes: &[u8]) -> bool {
        if self.count == N || bytes.len() > FRAME {
            return false;
        }
        let at = (self.head + self.count) % N;
        self.data[at][..bytes.len()].copy_from_slice(bytes);
        self.lens[at] = bytes.len();
        self.count += 1;
        true
    }

    fn pop(&mut self, out: &mut [u8]) -> Option<usize> {
        if self.count == 0 {
            return None;
        }
        let len = self.lens[self.head].min(out.len());
        out[..len].copy_from_slice(&self.data[self.head][..len]);
        self.head = (self.head + 1) % N;
        self.count -= 1;
        Some(len)
    }
}

#[derive(Clone, Copy)]
struct Neighbour {
    ip: Ip,
    mac: Mac,
    /// When we last asked for it, if it is not known yet.
    asked: u64,
    known: bool,
}

/// A packet that waits for the Ethernet address of `hop`.
struct Waiting {
    hop: Ip,
    since: u64,
    len: usize,
    packet: [u8; PACKET],
}

pub struct Stack {
    pub mac: Mac,
    pub address: Ip,
    pub mask: Ip,
    pub gateway: Ip,
    pub dns: Ip,
    sockets: Slots<Socket, SOCKETS>,
    neighbours: [Neighbour; 16],
    next_neighbour: usize,
    waiting: [Waiting; 4],
    out: Queue<48>,
    looped: Queue<48>,
    ident: u16,
    next_port: u16,
    seed: u32,
    now: u64,
    dhcp: Dhcp,
}

impl Default for Stack {
    fn default() -> Self {
        Self::new()
    }
}

impl Stack {
    pub const fn new() -> Self {
        Self {
            mac: [0; 6],
            address: NO_ADDRESS,
            mask: NO_ADDRESS,
            gateway: NO_ADDRESS,
            dns: NO_ADDRESS,
            sockets: Slots::new([const { Socket::EMPTY }; SOCKETS]),
            neighbours: [Neighbour {
                ip: NO_ADDRESS,
                mac: [0; 6],
                asked: 0,
                known: false,
            }; 16],
            next_neighbour: 0,
            waiting: [const {
                Waiting {
                    hop: NO_ADDRESS,
                    since: 0,
                    len: 0,
                    packet: [0; PACKET],
                }
            }; 4],
            out: Queue::new(),
            looped: Queue::new(),
            ident: 0,
            next_port: 0,
            seed: 0,
            now: 0,
            dhcp: Dhcp::new(),
        }
    }

    pub fn set_mac(&mut self, mac: Mac) {
        self.mac = mac;
        self.seed ^= u32::from_le_bytes([mac[2], mac[3], mac[4], mac[5]]);
    }

    /// Sets a fixed address instead of DHCP.
    pub fn configure(&mut self, address: Ip, mask: Ip, gateway: Ip, dns: Ip) {
        self.dhcp.stop();
        (self.address, self.mask, self.gateway, self.dns) = (address, mask, gateway, dns);
    }

    /// Forgets the address and stops asking for one: the network is off.
    pub fn stop(&mut self) {
        self.configure(NO_ADDRESS, NO_ADDRESS, NO_ADDRESS, NO_ADDRESS);
    }

    /// Asks a DHCP server for an address, again and again until one answers.
    pub fn start_dhcp(&mut self, now: u64) {
        self.now = now;
        let id = self.random();
        self.dhcp.start(id, now);
    }

    pub fn socket_info(&self, s: usize) -> Option<&Socket> {
        self.sockets
            .get(s)
            .filter(|socket| socket.kind != Kind::Free)
    }

    /// Whether timers run or data waits, so that the driver should look again soon.
    pub fn busy(&self) -> bool {
        self.out.count > 0
            || self.looped.count > 0
            || self.dhcp.active()
            || self
                .sockets
                .iter()
                .any(|s| s.timer != 0 || !s.tx.is_empty())
    }

    /// Takes the next frame to send.
    pub fn transmit(&mut self, out: &mut [u8]) -> Option<usize> {
        self.out.pop(out)
    }

    fn random(&mut self) -> u32 {
        self.seed = self
            .seed
            .wrapping_mul(1_103_515_245)
            .wrapping_add(12_345)
            .wrapping_add(self.now as u32);
        self.seed.rotate_left(13) ^ (self.now as u32).wrapping_mul(2_654_435_761)
    }

    /// Handles a received Ethernet frame.
    pub fn receive(&mut self, frame: &[u8], now: u64) {
        self.now = now;
        if frame.len() < 14 {
            return;
        }
        let to = &frame[..6];
        if to != self.mac && to != [0xFF; 6] {
            return;
        }
        let data = &frame[14..];
        match be16(frame, 12) {
            ARP if data.len() >= 28 => self.arp_in(data),
            IPV4 => self.ip_in(data, false),
            _ => {}
        }
    }

    /// Runs timers and delivers packets that this computer sent to itself.
    pub fn poll(&mut self, now: u64) {
        self.now = now;
        self.sockets.tidy(|socket| socket.kind == Kind::Free);
        let mut packet = [0; FRAME];
        for _ in 0..64 {
            let Some(len) = self.looped.pop(&mut packet) else {
                break;
            };
            self.ip_in(&packet[..len], true);
        }
        if self.dhcp.due(now) {
            self.dhcp_send();
        }
        for waiting in &mut self.waiting {
            if waiting.len != 0 && now.saturating_sub(waiting.since) > 3000 {
                waiting.len = 0;
            }
        }
        for s in 0..self.sockets.len() {
            let socket = &self.sockets[s];
            if socket.kind == Kind::Tcp && socket.timer != 0 && now >= socket.timer {
                self.tcp_timeout(s);
            }
        }
    }

    // ARP.

    fn arp_in(&mut self, data: &[u8]) {
        if be16(data, 0) != 1 || be16(data, 2) != IPV4 {
            return;
        }
        let sender_mac: Mac = [data[8], data[9], data[10], data[11], data[12], data[13]];
        let (sender, target) = (ip_at(data, 14), ip_at(data, 24));
        if sender != NO_ADDRESS {
            self.learn(sender, sender_mac);
        }
        if be16(data, 6) == 1 && target == self.address && self.address != NO_ADDRESS {
            let mut reply = [0; 28];
            reply[..8].copy_from_slice(&[0, 1, 8, 0, 6, 4, 0, 2]);
            reply[8..14].copy_from_slice(&self.mac);
            reply[14..18].copy_from_slice(&self.address);
            reply[18..24].copy_from_slice(&sender_mac);
            reply[24..28].copy_from_slice(&sender);
            self.send_frame(sender_mac, ARP, &reply);
        }
    }

    fn learn(&mut self, ip: Ip, mac: Mac) {
        let entry = match self.neighbours.iter().position(|n| n.ip == ip) {
            Some(at) => at,
            None => {
                let at = self.next_neighbour;
                self.next_neighbour = (at + 1) % self.neighbours.len();
                at
            }
        };
        self.neighbours[entry] = Neighbour {
            ip,
            mac,
            asked: 0,
            known: true,
        };
        // Packets that waited for this address.
        for i in 0..self.waiting.len() {
            if self.waiting[i].len != 0 && self.waiting[i].hop == ip {
                let mut frame = [0; FRAME];
                let len = self.waiting[i].len;
                frame[14..14 + len].copy_from_slice(&self.waiting[i].packet[..len]);
                self.waiting[i].len = 0;
                self.frame_to(mac, IPV4, &mut frame, len);
            }
        }
    }

    fn ask(&mut self, hop: Ip) {
        let now = self.now;
        let entry = match self.neighbours.iter().position(|n| n.ip == hop) {
            Some(at) => at,
            None => {
                let at = self.next_neighbour;
                self.next_neighbour = (at + 1) % self.neighbours.len();
                self.neighbours[at] = Neighbour {
                    ip: hop,
                    mac: [0; 6],
                    asked: 0,
                    known: false,
                };
                at
            }
        };
        let neighbour = &mut self.neighbours[entry];
        if neighbour.asked != 0 && now.saturating_sub(neighbour.asked) < 500 {
            return;
        }
        neighbour.asked = now.max(1);
        let mut question = [0; 28];
        question[..8].copy_from_slice(&[0, 1, 8, 0, 6, 4, 0, 1]);
        question[8..14].copy_from_slice(&self.mac);
        question[14..18].copy_from_slice(&self.address);
        question[24..28].copy_from_slice(&hop);
        self.send_frame([0xFF; 6], ARP, &question);
    }

    fn send_frame(&mut self, to: Mac, kind: u16, payload: &[u8]) {
        let mut frame = [0; FRAME];
        let len = payload.len().min(FRAME - 14);
        frame[14..14 + len].copy_from_slice(&payload[..len]);
        self.frame_to(to, kind, &mut frame, len);
    }

    /// Sends `frame`, whose payload of `len` bytes starts at 14.
    fn frame_to(&mut self, to: Mac, kind: u16, frame: &mut [u8; FRAME], len: usize) {
        frame[..6].copy_from_slice(&to);
        frame[6..12].copy_from_slice(&self.mac);
        put16(frame, 12, kind);
        // Ethernet frames have at least 60 bytes.
        let total = (14 + len).max(60);
        frame[14 + len..total].fill(0);
        self.out.push(&frame[..total]);
    }

    // IPv4.

    fn on_link(&self, ip: Ip) -> bool {
        (0..4).all(|i| ip[i] & self.mask[i] == self.address[i] & self.mask[i])
    }

    fn is_local(&self, ip: Ip) -> bool {
        ip[0] == 127 || (ip == self.address && ip != NO_ADDRESS)
    }

    /// Our address for talking to `to`.
    fn source_for(&self, to: Ip) -> Ip {
        if to[0] == 127 { LOOPBACK } else { self.address }
    }

    /// Sends an IP packet. Returns `false` if it cannot go anywhere.
    fn send_ip(&mut self, from: Ip, to: Ip, protocol: u8, payload: &[u8]) -> bool {
        let mut frame = [0; FRAME];
        let len = payload.len().min(PACKET - 20);
        let packet = &mut frame[14..14 + 20 + len];
        packet[0] = 0x45;
        put16(packet, 2, (20 + len) as u16);
        put16(packet, 4, self.ident);
        self.ident = self.ident.wrapping_add(1);
        // Do not fragment.
        packet[6] = 0x40;
        packet[8] = 64;
        packet[9] = protocol;
        packet[12..16].copy_from_slice(&from);
        packet[16..20].copy_from_slice(&to);
        let check = checksum(sum(&packet[..20], 0));
        put16(packet, 10, check);
        packet[20..].copy_from_slice(&payload[..len]);
        let total = 20 + len;
        if self.is_local(to) {
            return self.looped.push(&frame[14..14 + total]);
        }
        let broadcast = to == EVERYONE
            || (self.mask != NO_ADDRESS && (0..4).all(|i| to[i] | self.mask[i] == 0xFF));
        if broadcast {
            self.frame_to([0xFF; 6], IPV4, &mut frame, total);
            return true;
        }
        if self.address == NO_ADDRESS {
            return false;
        }
        let hop = if self.on_link(to) || self.gateway == NO_ADDRESS {
            to
        } else {
            self.gateway
        };
        let known = self.neighbours.iter().find(|n| n.known && n.ip == hop);
        if let Some(neighbour) = known {
            let mac = neighbour.mac;
            self.frame_to(mac, IPV4, &mut frame, total);
            return true;
        }
        // Waits for the answer to an ARP question, in place of the oldest waiting packet.
        let slot = (0..self.waiting.len())
            .min_by_key(|&i| (self.waiting[i].len != 0, self.waiting[i].since))
            .unwrap_or(0);
        let waiting = &mut self.waiting[slot];
        waiting.hop = hop;
        waiting.since = self.now;
        waiting.len = total;
        waiting.packet[..total].copy_from_slice(&frame[14..14 + total]);
        self.ask(hop);
        true
    }

    fn ip_in(&mut self, data: &[u8], looped: bool) {
        if data.len() < 20 || data[0] >> 4 != 4 {
            return;
        }
        let header = usize::from(data[0] & 0xF) * 4;
        let total = usize::from(be16(data, 2)).min(data.len());
        if header < 20 || total < header || checksum(sum(&data[..header], 0)) != 0 {
            return;
        }
        // Fragments are not put together.
        if be16(data, 6) & 0x3FFF != 0 {
            return;
        }
        let (protocol, from, to) = (data[9], ip_at(data, 12), ip_at(data, 16));
        let broadcast = to == EVERYONE
            || (self.mask != NO_ADDRESS && (0..4).all(|i| to[i] | self.mask[i] == 0xFF));
        let ours =
            (to == self.address && to != NO_ADDRESS) || broadcast || (looped && to[0] == 127);
        if !ours {
            return;
        }
        let body = &data[header..total];
        match protocol {
            ICMP => self.icmp_in(from, to, body),
            UDP => self.udp_in(from, to, body),
            TCP if !broadcast => self.tcp_in(from, to, body),
            _ => {}
        }
    }

    // ICMP.

    fn icmp_in(&mut self, from: Ip, to: Ip, body: &[u8]) {
        if body.len() < 8 || checksum(sum(body, 0)) != 0 {
            return;
        }
        match body[0] {
            // Echo request: the same message back, as a reply.
            8 if to != EVERYONE => {
                let mut reply = [0; PACKET - 20];
                let len = body.len().min(reply.len());
                reply[..len].copy_from_slice(&body[..len]);
                reply[0] = 0;
                reply[2..4].fill(0);
                let check = checksum(sum(&reply[..len], 0));
                put16(&mut reply, 2, check);
                self.send_ip(to, from, ICMP, &reply[..len]);
            }
            // Echo reply: for the socket with this identifier.
            0 => {
                let id = be16(body, 4);
                let found = self
                    .sockets
                    .iter()
                    .position(|s| s.kind == Kind::Icmp && s.local_port == id);
                if let Some(s) = found {
                    self.deliver(s, from, 0, body);
                }
            }
            _ => {}
        }
    }

    // UDP.

    fn udp_in(&mut self, from: Ip, to: Ip, body: &[u8]) {
        if body.len() < 8 {
            return;
        }
        let len = usize::from(be16(body, 4));
        if len < 8 || len > body.len() {
            return;
        }
        let body = &body[..len];
        if be16(body, 6) != 0 && checksum(sum(body, pseudo(from, to, UDP, len))) != 0 {
            return;
        }
        let (from_port, to_port) = (be16(body, 0), be16(body, 2));
        if to_port == dhcp::CLIENT && from_port == dhcp::SERVER {
            self.dhcp_in(&body[8..]);
            return;
        }
        let found = self.sockets.iter().position(|s| {
            s.kind == Kind::Udp
                && s.local_port == to_port
                && (s.local == NO_ADDRESS || s.local == to || to == EVERYONE)
                && (s.remote_port == 0 || (s.remote == from && s.remote_port == from_port))
        });
        if let Some(s) = found {
            self.deliver(s, from, from_port, &body[8..]);
        }
    }

    /// Keeps a datagram for the socket, if there is room.
    fn deliver(&mut self, s: usize, from: Ip, port: u16, payload: &[u8]) {
        let socket = &mut self.sockets[s];
        if socket.shut_read || socket.rx.free() < DATAGRAM_HEAD + payload.len() {
            return;
        }
        let mut head = [0; DATAGRAM_HEAD];
        head[..4].copy_from_slice(&from);
        put16(&mut head, 4, port);
        put16(&mut head, 6, payload.len() as u16);
        socket.rx.push(&head);
        socket.rx.push(payload);
    }

    fn send_udp(&mut self, from: Ip, from_port: u16, to: Ip, to_port: u16, data: &[u8]) -> bool {
        let mut datagram = [0; PACKET - 20];
        let len = 8 + data.len();
        put16(&mut datagram, 0, from_port);
        put16(&mut datagram, 2, to_port);
        put16(&mut datagram, 4, len as u16);
        datagram[8..len].copy_from_slice(data);
        let check = match checksum(sum(&datagram[..len], pseudo(from, to, UDP, len))) {
            0 => 0xFFFF,
            check => check,
        };
        put16(&mut datagram, 6, check);
        self.send_ip(from, to, UDP, &datagram[..len])
    }

    // Sockets of programs.

    fn get(&self, s: usize) -> Result<&Socket> {
        self.socket_info(s).ok_or(errno::EBADF)
    }

    fn get_mut(&mut self, s: usize) -> Result<&mut Socket> {
        match self.sockets.get_mut(s) {
            Some(socket) if socket.kind != Kind::Free => Ok(socket),
            _ => Err(errno::EBADF),
        }
    }

    fn free_port(&mut self, kind: Kind) -> u16 {
        for _ in 0..(u16::MAX - FIRST_PORT) {
            self.next_port = match self.next_port {
                port if port < FIRST_PORT || port == u16::MAX => {
                    FIRST_PORT + (self.random() % 1000) as u16
                }
                port => port + 1,
            };
            let port = self.next_port;
            if !self
                .sockets
                .iter()
                .any(|s| s.kind == kind && s.local_port == port)
            {
                return port;
            }
        }
        0
    }

    /// A new socket. Returns its number.
    pub fn socket(&mut self, kind: Kind) -> Result<usize> {
        let s = self
            .sockets
            .find_free(|s| s.kind == Kind::Free)
            .ok_or(errno::ENOBUFS)?;
        self.sockets[s].reset();
        self.sockets[s].kind = kind;
        if kind == Kind::Icmp {
            let id = self.free_port(kind);
            self.sockets[s].local_port = id;
        }
        Ok(s)
    }

    /// Gives the socket an address and port (0 = any).
    pub fn bind(&mut self, s: usize, ip: Ip, port: u16) -> Result<()> {
        let kind = self.get(s)?.kind;
        if kind == Kind::Icmp {
            return Ok(());
        }
        if self.sockets[s].local_port != 0 {
            return Err(errno::EINVAL);
        }
        if ip != NO_ADDRESS && !self.is_local(ip) {
            return Err(errno::EADDRNOTAVAIL);
        }
        let port = if port == 0 {
            self.free_port(kind)
        } else {
            port
        };
        let taken = self.sockets.iter().enumerate().any(|(other, o)| {
            other != s
                && o.kind == kind
                && o.local_port == port
                && (o.local == NO_ADDRESS || ip == NO_ADDRESS || o.local == ip)
                && (kind != Kind::Tcp
                    || o.state == State::Listen
                    || (o.state == State::Closed && o.remote_port == 0))
        });
        if taken {
            return Err(errno::EADDRINUSE);
        }
        let socket = &mut self.sockets[s];
        socket.local = ip;
        socket.local_port = port;
        Ok(())
    }

    /// Connects: TCP starts the handshake (see [`Stack::connected`]); UDP and ICMP only remember
    /// the address.
    pub fn connect(&mut self, s: usize, ip: Ip, port: u16) -> Result<()> {
        let kind = self.get(s)?.kind;
        if !self.is_local(ip) && self.address == NO_ADDRESS {
            return Err(errno::ENETUNREACH);
        }
        if kind != Kind::Tcp {
            if kind == Kind::Udp && self.sockets[s].local_port == 0 {
                self.bind(s, NO_ADDRESS, 0)?;
            }
            let socket = &mut self.sockets[s];
            socket.remote = ip;
            socket.remote_port = port;
            return Ok(());
        }
        match self.sockets[s].state {
            State::Closed if self.sockets[s].remote_port == 0 => {}
            State::SynSent => return Err(errno::EALREADY),
            _ => return Err(errno::EISCONN),
        }
        if ip == NO_ADDRESS || port == 0 {
            return Err(errno::EINVAL);
        }
        if self.sockets[s].local_port == 0 {
            let port = self.free_port(Kind::Tcp);
            self.sockets[s].local_port = port;
        }
        let iss = self.random();
        let source = self.source_for(ip);
        let socket = &mut self.sockets[s];
        if socket.local == NO_ADDRESS {
            socket.local = source;
        }
        socket.remote = ip;
        socket.remote_port = port;
        socket.state = State::SynSent;
        tcp::start(socket, iss);
        self.tcp_send_syn(s);
        Ok(())
    }

    /// `Ok(true)` when the connection is open, `Ok(false)` while TCP still connects.
    pub fn connected(&mut self, s: usize) -> Result<bool> {
        let socket = self.get_mut(s)?;
        match socket.state {
            State::SynSent | State::SynReceived => Ok(false),
            State::Closed | State::Listen if socket.kind == Kind::Tcp => {
                Err(match core::mem::take(&mut socket.error) {
                    0 => errno::ENOTCONN,
                    error => error,
                })
            }
            _ => Ok(true),
        }
    }

    pub fn listen(&mut self, s: usize, backlog: usize) -> Result<()> {
        let socket = self.get(s)?;
        if socket.kind != Kind::Tcp {
            return Err(errno::EOPNOTSUPP);
        }
        match socket.state {
            State::Listen => {}
            State::Closed if socket.remote_port == 0 => {}
            _ => return Err(errno::EISCONN),
        }
        if socket.local_port == 0 {
            self.bind(s, NO_ADDRESS, 0)?;
        }
        let socket = &mut self.sockets[s];
        socket.state = State::Listen;
        socket.backlog = backlog.clamp(1, 8);
        Ok(())
    }

    /// Takes an open connection from a listening socket. `EAGAIN` if there is none yet.
    pub fn accept(&mut self, s: usize) -> Result<usize> {
        if self.get(s)?.state != State::Listen {
            return Err(errno::EINVAL);
        }
        let found = self
            .sockets
            .iter()
            .position(|c| c.parent == s + 1 && c.state != State::SynReceived);
        let child = found.ok_or(errno::EAGAIN)?;
        self.sockets[child].parent = 0;
        Ok(child)
    }

    /// Sends on a connected socket. Returns how much was taken, `EAGAIN` if nothing fits.
    pub fn send(&mut self, s: usize, data: &[u8]) -> Result<usize> {
        let socket = self.get_mut(s)?;
        if socket.kind != Kind::Tcp {
            if socket.remote_port == 0 && socket.kind == Kind::Udp {
                return Err(errno::ENOTCONN);
            }
            let (ip, port) = (socket.remote, socket.remote_port);
            return self.send_to(s, ip, port, data);
        }
        match socket.state {
            State::Established | State::CloseWait if !socket.shut_write => {}
            State::SynSent | State::SynReceived => return Err(errno::EAGAIN),
            State::Closed if socket.error != 0 => return Err(core::mem::take(&mut socket.error)),
            State::Closed if socket.remote_port == 0 => return Err(errno::ENOTCONN),
            _ => return Err(errno::EPIPE),
        }
        let count = socket.tx.push(data);
        if count == 0 && !data.is_empty() {
            return Err(errno::EAGAIN);
        }
        self.tcp_output(s);
        Ok(count)
    }

    /// Sends a datagram to `ip`:`port` (for ICMP, a whole echo request).
    pub fn send_to(&mut self, s: usize, ip: Ip, port: u16, data: &[u8]) -> Result<usize> {
        let kind = self.get(s)?.kind;
        if kind == Kind::Tcp {
            return self.send(s, data);
        }
        if ip == NO_ADDRESS {
            return Err(errno::EINVAL);
        }
        if !self.is_local(ip) && self.address == NO_ADDRESS && ip != EVERYONE {
            return Err(errno::ENETUNREACH);
        }
        if data.len() > DATAGRAM {
            return Err(errno::EMSGSIZE);
        }
        if kind == Kind::Udp && self.sockets[s].local_port == 0 {
            self.bind(s, NO_ADDRESS, 0)?;
        }
        let socket = &self.sockets[s];
        let from = match socket.local {
            NO_ADDRESS => self.source_for(ip),
            local => local,
        };
        let sent = if kind == Kind::Udp {
            let from_port = socket.local_port;
            self.send_udp(from, from_port, ip, port, data)
        } else {
            if data.len() < 8 || data[0] != 8 {
                return Err(errno::EINVAL);
            }
            let mut message = [0; DATAGRAM];
            message[..data.len()].copy_from_slice(data);
            put16(&mut message, 4, socket.local_port);
            message[2..4].fill(0);
            let check = checksum(sum(&message[..data.len()], 0));
            put16(&mut message, 2, check);
            self.send_ip(from, ip, ICMP, &message[..data.len()])
        };
        if sent {
            Ok(data.len())
        } else {
            Err(errno::EHOSTUNREACH)
        }
    }

    /// Receives on a connected socket: the number of bytes, 0 at the end of a TCP stream, or
    /// `EAGAIN` if nothing has come yet.
    pub fn recv(&mut self, s: usize, out: &mut [u8], peek: bool) -> Result<usize> {
        if self.get(s)?.kind != Kind::Tcp {
            return self.recv_from(s, out, peek).map(|(count, ..)| count);
        }
        let socket = &mut self.sockets[s];
        if !socket.rx.is_empty() {
            let count = socket.rx.read_at(0, out);
            if !peek {
                socket.rx.pop(count);
                // Tells the other side about the room, if it was about to stop.
                let free = socket.rx.free() as u32;
                let mss = u32::from(socket.mss.max(536));
                if socket.window_sent < mss && free >= mss.min(BUFFER as u32 / 2) {
                    self.tcp_ack(s);
                }
            }
            return Ok(count);
        }
        if socket.peer_fin || socket.shut_read {
            return Ok(0);
        }
        match socket.state {
            State::Closed if socket.error != 0 => Err(core::mem::take(&mut socket.error)),
            State::Closed if socket.remote_port != 0 => Ok(0),
            State::Closed | State::Listen => Err(errno::ENOTCONN),
            _ => Err(errno::EAGAIN),
        }
    }

    /// Receives a datagram: its length (cut to `out`), sender and port.
    pub fn recv_from(&mut self, s: usize, out: &mut [u8], peek: bool) -> Result<(usize, Ip, u16)> {
        let socket = self.get_mut(s)?;
        if socket.kind == Kind::Tcp {
            let (ip, port) = (socket.remote, socket.remote_port);
            return self.recv(s, out, peek).map(|count| (count, ip, port));
        }
        if socket.rx.is_empty() {
            return Err(errno::EAGAIN);
        }
        let mut head = [0; DATAGRAM_HEAD];
        socket.rx.read_at(0, &mut head);
        let len = usize::from(be16(&head, 6));
        let count = len.min(out.len());
        socket.rx.read_at(DATAGRAM_HEAD, &mut out[..count]);
        if !peek {
            socket.rx.pop(DATAGRAM_HEAD + len);
        }
        Ok((count, ip_at(&head, 0), be16(&head, 4)))
    }

    /// `how`: 0 = no more receiving, 1 = no more sending (FIN), 2 = both.
    pub fn shutdown(&mut self, s: usize, how: u32) -> Result<()> {
        let socket = self.get_mut(s)?;
        if how != 1 {
            socket.shut_read = true;
            socket.rx.clear();
        }
        if how != 0 && socket.kind == Kind::Tcp {
            match socket.state {
                State::Established | State::CloseWait => socket.shut_write = true,
                State::SynSent | State::Listen | State::Closed => return Err(errno::ENOTCONN),
                _ => {}
            }
            self.tcp_output(s);
        }
        Ok(())
    }

    /// The program lets go of the socket. TCP closes the connection in the background.
    pub fn close(&mut self, s: usize) -> Result<()> {
        let socket = self.get_mut(s)?;
        if socket.kind != Kind::Tcp {
            socket.reset();
            return Ok(());
        }
        socket.released = true;
        match socket.state {
            State::Listen => {
                for c in 0..self.sockets.len() {
                    if self.sockets[c].parent == s + 1 {
                        self.tcp_abort(c);
                    }
                }
                self.sockets[s].reset();
            }
            State::Closed | State::SynSent | State::SynReceived => self.sockets[s].reset(),
            // Unread data: the other side must learn that it was lost.
            State::Established | State::CloseWait if !socket.rx.is_empty() => self.tcp_abort(s),
            State::Established | State::CloseWait => {
                socket.shut_write = true;
                self.tcp_output(s);
            }
            _ => {}
        }
        Ok(())
    }

    /// What the socket is ready for: [`READABLE`], [`WRITABLE`], [`FAILED`], [`HANGUP`].
    pub fn ready(&self, s: usize) -> u16 {
        let Some(socket) = self.socket_info(s) else {
            return FAILED;
        };
        let mut ready = 0;
        if socket.error != 0 {
            ready |= FAILED | READABLE | WRITABLE;
        }
        if socket.kind != Kind::Tcp {
            ready |= WRITABLE;
            if !socket.rx.is_empty() {
                ready |= READABLE;
            }
            return ready;
        }
        match socket.state {
            State::Listen => {
                let waiting = self
                    .sockets
                    .iter()
                    .any(|c| c.parent == s + 1 && c.state != State::SynReceived);
                if waiting {
                    ready |= READABLE;
                }
            }
            State::SynSent | State::SynReceived => {}
            State::Established | State::CloseWait if !socket.shut_write => {
                if socket.tx.free() > 0 {
                    ready |= WRITABLE;
                }
            }
            State::Closed => ready |= HANGUP | READABLE,
            _ => {}
        }
        if !socket.rx.is_empty() || socket.peer_fin || socket.shut_read {
            ready |= READABLE;
        }
        if socket.peer_fin && socket.shut_write {
            ready |= HANGUP;
        }
        ready
    }

    /// Our address and port.
    pub fn local(&self, s: usize) -> Result<(Ip, u16)> {
        let socket = self.get(s)?;
        Ok((socket.local, socket.local_port))
    }

    /// The other side's address and port.
    pub fn peer(&self, s: usize) -> Result<(Ip, u16)> {
        let socket = self.get(s)?;
        Ok((socket.remote, socket.remote_port))
    }

    /// The error that the socket had (`SO_ERROR`), once.
    pub fn take_error(&mut self, s: usize) -> Result<isize> {
        Ok(core::mem::take(&mut self.get_mut(s)?.error))
    }
}
