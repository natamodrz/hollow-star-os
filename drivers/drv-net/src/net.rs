//! A small IPv4 stack: ARP, ICMP echo, UDP for DHCP and DNS, and one TCP connection at a time for
//! HTTP downloads. Everything runs in the driver's single thread, so waiting means polling.

use libdelta::delta_abi::errno;
use libdelta::{Result, sleep, uptime_ms};

use crate::card::{Card, FRAME};

pub type Ip = [u8; 4];
const NO_ADDRESS: Ip = [0; 4];
const EVERYONE: Ip = [255; 4];
const ARP: u16 = 0x0806;
const IPV4: u16 = 0x0800;
const ICMP: u8 = 1;
const TCP: u8 = 6;
const UDP: u8 = 17;
const DHCP_SERVER: u16 = 67;
const DHCP_CLIENT: u16 = 68;
const DNS: u16 = 53;
/// TCP header flags.
const FIN: u8 = 1;
const SYN: u8 = 2;
const RST: u8 = 4;
const PSH: u8 = 8;
const ACK: u8 = 16;
/// What fits into one frame after the Ethernet, IP and TCP headers.
const SEGMENT: usize = 1460;
const INBOX: usize = 32 * 1024;

#[derive(Clone, Copy, PartialEq)]
enum State {
    Closed,
    Connecting,
    Open,
}

struct Tcp {
    remote: Ip,
    remote_port: u16,
    local_port: u16,
    send_next: u32,
    acked: u32,
    receive_next: u32,
    state: State,
    inbox: [u8; INBOX],
    inbox_len: usize,
    finished: bool,
    reset: bool,
}

pub struct Net<C: Card> {
    pub card: C,
    pub mac: [u8; 6],
    pub address: Ip,
    pub mask: Ip,
    pub gateway: Ip,
    pub dns: Ip,
    arp: [(Ip, [u8; 6]); 8],
    arp_next: usize,
    frame: [u8; FRAME],
    ident: u16,
    /// UDP port that someone waits on, and what arrived there.
    udp_port: u16,
    udp: [u8; 1500],
    udp_len: Option<usize>,
    tcp: Tcp,
    next_port: u16,
}

fn sum(data: &[u8], mut total: u32) -> u32 {
    for pair in data.chunks(2) {
        let high = u32::from(pair[0]) << 8;
        total += high | pair.get(1).map_or(0, |b| u32::from(*b));
    }
    total
}

fn checksum(total: u32) -> u16 {
    let mut total = total;
    while total >> 16 != 0 {
        total = (total & 0xFFFF) + (total >> 16);
    }
    !(total as u16)
}

fn be16(data: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([data[at], data[at + 1]])
}

fn be32(data: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

fn ip_at(data: &[u8], at: usize) -> Ip {
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

impl<C: Card> Net<C> {
    pub fn new(card: C) -> Self {
        let mac = card.mac();
        Self {
            card,
            mac,
            address: NO_ADDRESS,
            mask: NO_ADDRESS,
            gateway: NO_ADDRESS,
            dns: NO_ADDRESS,
            arp: [(NO_ADDRESS, [0; 6]); 8],
            arp_next: 0,
            frame: [0; FRAME],
            ident: 1,
            udp_port: 0,
            udp: [0; 1500],
            udp_len: None,
            tcp: Tcp {
                remote: NO_ADDRESS,
                remote_port: 0,
                local_port: 0,
                send_next: 0,
                acked: 0,
                receive_next: 0,
                state: State::Closed,
                inbox: [0; INBOX],
                inbox_len: 0,
                finished: false,
                reset: false,
            },
            next_port: 49152 + (uptime_ms() % 10_000) as u16,
        }
    }

    /// Handles what has arrived. Returns whether there was anything.
    pub fn poll(&mut self) -> bool {
        let mut frame = [0; FRAME];
        let Some(length) = self.card.receive(&mut frame) else {
            return false;
        };
        self.frame = frame;
        self.handle(length);
        true
    }

    /// Polls until `done` or `ms` have passed.
    fn wait(&mut self, ms: u64, mut done: impl FnMut(&mut Self) -> bool) -> bool {
        let end = uptime_ms() + ms;
        loop {
            if done(self) {
                return true;
            }
            if uptime_ms() > end {
                return false;
            }
            if !self.poll() {
                sleep(1);
            }
        }
    }

    fn handle(&mut self, length: usize) {
        if length < 14 {
            return;
        }
        let frame = self.frame;
        let data = &frame[14..length];
        match be16(&frame, 12) {
            ARP if data.len() >= 28 => self.handle_arp(data),
            IPV4 if data.len() >= 20 => self.handle_ip(data),
            _ => {}
        }
    }

    fn handle_arp(&mut self, data: &[u8]) {
        let sender_mac: [u8; 6] = data[8..14].try_into().unwrap_or([0; 6]);
        let sender = ip_at(data, 14);
        let target = ip_at(data, 24);
        if sender != NO_ADDRESS {
            self.learn(sender, sender_mac);
        }
        // A question for our address.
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

    fn learn(&mut self, ip: Ip, mac: [u8; 6]) {
        if let Some(entry) = self.arp.iter_mut().find(|entry| entry.0 == ip) {
            entry.1 = mac;
        } else {
            self.arp[self.arp_next] = (ip, mac);
            self.arp_next = (self.arp_next + 1) % self.arp.len();
        }
    }

    fn handle_ip(&mut self, data: &[u8]) {
        let header = usize::from(data[0] & 0xF) * 4;
        let total = usize::from(be16(data, 2)).min(data.len());
        if data[0] >> 4 != 4 || header < 20 || total < header {
            return;
        }
        // Fragments are not put together.
        if be16(data, 6) & 0x3FFF != 0 {
            return;
        }
        let (protocol, from, to) = (data[9], ip_at(data, 12), ip_at(data, 16));
        let ours = to == self.address || to == EVERYONE || self.address == NO_ADDRESS;
        if !ours {
            return;
        }
        let body = &data[header..total];
        match protocol {
            ICMP if body.len() >= 8 && body[0] == 8 => {
                // Echo: the same message back, as a reply.
                let mut reply = [0; 1500];
                let len = body.len().min(reply.len());
                reply[..len].copy_from_slice(&body[..len]);
                reply[0] = 0;
                reply[2..4].fill(0);
                let check = checksum(sum(&reply[..len], 0));
                reply[2..4].copy_from_slice(&check.to_be_bytes());
                self.send_ip(from, ICMP, &reply[..len]);
            }
            UDP if body.len() >= 8 => {
                if be16(body, 2) == self.udp_port && self.udp_len.is_none() {
                    let payload = &body[8..usize::from(be16(body, 4)).clamp(8, body.len())];
                    let len = payload.len().min(self.udp.len());
                    self.udp[..len].copy_from_slice(&payload[..len]);
                    self.udp_len = Some(len);
                }
            }
            TCP if body.len() >= 20 => self.handle_tcp(from, body),
            _ => {}
        }
    }

    fn send_frame(&mut self, to: [u8; 6], kind: u16, payload: &[u8]) {
        let mut frame = [0; FRAME];
        frame[..6].copy_from_slice(&to);
        frame[6..12].copy_from_slice(&self.mac);
        frame[12..14].copy_from_slice(&kind.to_be_bytes());
        let len = payload.len().min(FRAME - 14);
        frame[14..14 + len].copy_from_slice(&payload[..len]);
        self.card.send(&frame[..14 + len]);
    }

    /// The Ethernet address for `ip`, asking the network if needed.
    fn resolve(&mut self, ip: Ip) -> Option<[u8; 6]> {
        if ip == EVERYONE {
            return Some([0xFF; 6]);
        }
        let local = (0..4).all(|i| ip[i] & self.mask[i] == self.address[i] & self.mask[i]);
        let hop = if local || self.gateway == NO_ADDRESS {
            ip
        } else {
            self.gateway
        };
        let known = |net: &Self| net.arp.iter().find(|entry| entry.0 == hop).map(|e| e.1);
        if let Some(mac) = known(self) {
            return Some(mac);
        }
        for _ in 0..3 {
            let mut question = [0; 28];
            question[..8].copy_from_slice(&[0, 1, 8, 0, 6, 4, 0, 1]);
            question[8..14].copy_from_slice(&self.mac);
            question[14..18].copy_from_slice(&self.address);
            question[24..28].copy_from_slice(&hop);
            self.send_frame([0xFF; 6], ARP, &question);
            if self.wait(500, |net| known(net).is_some()) {
                return known(self);
            }
        }
        None
    }

    fn send_ip(&mut self, to: Ip, protocol: u8, payload: &[u8]) -> bool {
        let Some(mac) = self.resolve(to) else {
            return false;
        };
        let mut packet = [0; FRAME - 14];
        let len = payload.len().min(packet.len() - 20);
        packet[0] = 0x45;
        packet[2..4].copy_from_slice(&((20 + len) as u16).to_be_bytes());
        packet[4..6].copy_from_slice(&self.ident.to_be_bytes());
        self.ident = self.ident.wrapping_add(1);
        // Do not fragment.
        packet[6] = 0x40;
        packet[8] = 64;
        packet[9] = protocol;
        packet[12..16].copy_from_slice(&self.address);
        packet[16..20].copy_from_slice(&to);
        let check = checksum(sum(&packet[..20], 0));
        packet[10..12].copy_from_slice(&check.to_be_bytes());
        packet[20..20 + len].copy_from_slice(&payload[..len]);
        self.send_frame(mac, IPV4, &packet[..20 + len]);
        true
    }

    fn send_udp(&mut self, to: Ip, from_port: u16, to_port: u16, payload: &[u8]) -> bool {
        let mut datagram = [0; 1472];
        let len = payload.len().min(datagram.len() - 8);
        datagram[..2].copy_from_slice(&from_port.to_be_bytes());
        datagram[2..4].copy_from_slice(&to_port.to_be_bytes());
        datagram[4..6].copy_from_slice(&((8 + len) as u16).to_be_bytes());
        // Checksum 0: none, which IPv4 allows.
        datagram[8..8 + len].copy_from_slice(&payload[..len]);
        self.send_ip(to, UDP, &datagram[..8 + len])
    }

    /// Sends a UDP question and waits for the answer on `port`.
    fn ask_udp(
        &mut self,
        to: Ip,
        port: u16,
        server: u16,
        question: &[u8],
        ms: u64,
    ) -> Option<usize> {
        self.udp_port = port;
        self.udp_len = None;
        if !self.send_udp(to, port, server, question) {
            return None;
        }
        self.wait(ms, |net| net.udp_len.is_some());
        self.udp_port = 0;
        self.udp_len.take()
    }

    /// Gets an address from a DHCP server.
    pub fn dhcp(&mut self) -> bool {
        let id = (uptime_ms() as u32)
            ^ u32::from_le_bytes([self.mac[2], self.mac[3], self.mac[4], self.mac[5]]);
        let Some((offered, server)) = self.dhcp_step(id, 1, NO_ADDRESS, NO_ADDRESS) else {
            return false;
        };
        let Some(_) = self.dhcp_step(id, 3, offered, server) else {
            return false;
        };
        true
    }

    /// One question: 1 discovers, 3 requests `wanted` from `server`. Returns the offered address
    /// and the server.
    fn dhcp_step(&mut self, id: u32, kind: u8, wanted: Ip, server: Ip) -> Option<(Ip, Ip)> {
        let mut message = [0; 300];
        message[..4].copy_from_slice(&[1, 1, 6, 0]);
        message[4..8].copy_from_slice(&id.to_be_bytes());
        // Answers to everyone: we have no address yet.
        message[10] = 0x80;
        message[28..34].copy_from_slice(&self.mac);
        message[236..240].copy_from_slice(&[99, 130, 83, 99]);
        let mut at = 240;
        let mut option = |code: u8, value: &[u8]| {
            message[at] = code;
            message[at + 1] = value.len() as u8;
            message[at + 2..at + 2 + value.len()].copy_from_slice(value);
            at += 2 + value.len();
        };
        option(53, &[kind]);
        if kind == 3 {
            option(50, &wanted);
            option(54, &server);
        }
        option(55, &[1, 3, 6, 51, 54]);
        message[at] = 255;
        for _ in 0..3 {
            let Some(len) =
                self.ask_udp(EVERYONE, DHCP_CLIENT, DHCP_SERVER, &message[..at + 1], 2000)
            else {
                continue;
            };
            let answer = self.udp;
            let answer = &answer[..len];
            if len < 240 || be32(answer, 4) != id {
                continue;
            }
            let offered = ip_at(answer, 16);
            let (mut reply, mut from, mut mask, mut gateway, mut dns) =
                (0, server, NO_ADDRESS, NO_ADDRESS, NO_ADDRESS);
            let mut at = 240;
            while at + 1 < len && answer[at] != 255 {
                if answer[at] == 0 {
                    at += 1;
                    continue;
                }
                let (code, size) = (answer[at], usize::from(answer[at + 1]));
                let value = &answer[(at + 2).min(len)..(at + 2 + size).min(len)];
                match (code, value.len()) {
                    (53, 1) => reply = value[0],
                    (54, 4) => from = ip_at(value, 0),
                    (1, 4) => mask = ip_at(value, 0),
                    (3, 4..) => gateway = ip_at(value, 0),
                    (6, 4..) => dns = ip_at(value, 0),
                    _ => {}
                }
                at += 2 + size;
            }
            match (kind, reply) {
                (1, 2) => return Some((offered, from)),
                (3, 5) => {
                    (self.address, self.mask, self.gateway, self.dns) =
                        (offered, mask, gateway, dns);
                    return Some((offered, from));
                }
                (3, 6) => return None,
                _ => {}
            }
        }
        None
    }

    /// The address of a name such as `example.org`, or the address written as numbers.
    pub fn lookup(&mut self, name: &str) -> Option<Ip> {
        let mut parts = name.split('.').map(|p| p.parse::<u8>());
        let numbers: [_; 4] = core::array::from_fn(|_| parts.next().and_then(|p| p.ok()));
        if parts.next().is_none()
            && let [Some(a), Some(b), Some(c), Some(d)] = numbers
        {
            return Some([a, b, c, d]);
        }
        if self.dns == NO_ADDRESS || name.len() > 200 {
            return None;
        }
        let mut question = [0; 256];
        let id = uptime_ms() as u16;
        question[..2].copy_from_slice(&id.to_be_bytes());
        // A normal question that the server may ask others about; one question.
        question[2] = 1;
        question[5] = 1;
        let mut at = 12;
        for label in name.split('.').filter(|l| !l.is_empty()) {
            question[at] = label.len() as u8;
            question[at + 1..at + 1 + label.len()].copy_from_slice(label.as_bytes());
            at += 1 + label.len();
        }
        question[at..at + 5].copy_from_slice(&[0, 0, 1, 0, 1]);
        let port = self.port();
        let len = self.ask_udp(self.dns, port, DNS, &question[..at + 5], 3000)?;
        let answer = self.udp;
        let answer = &answer[..len];
        if len < 12 || be16(answer, 0) != id {
            return None;
        }
        let answers = be16(answer, 6);
        let mut at = skip_name(answer, 12)? + 4;
        for _ in 0..answers {
            at = skip_name(answer, at)?;
            let (kind, size) = (be16(answer, at), usize::from(be16(answer, at + 8)));
            if kind == 1 && size == 4 && at + 14 <= len {
                return Some(ip_at(answer, at + 10));
            }
            at += 10 + size;
        }
        None
    }

    fn port(&mut self) -> u16 {
        self.next_port = if self.next_port >= 65000 {
            49152
        } else {
            self.next_port + 1
        };
        self.next_port
    }

    fn send_tcp(&mut self, flags: u8, payload: &[u8]) -> bool {
        let tcp = &self.tcp;
        let mut segment = [0; 20 + SEGMENT];
        let len = payload.len().min(SEGMENT);
        segment[..2].copy_from_slice(&tcp.local_port.to_be_bytes());
        segment[2..4].copy_from_slice(&tcp.remote_port.to_be_bytes());
        segment[4..8].copy_from_slice(&tcp.send_next.to_be_bytes());
        segment[8..12].copy_from_slice(&tcp.receive_next.to_be_bytes());
        segment[12] = 5 << 4;
        segment[13] = flags;
        let window = (INBOX - tcp.inbox_len).min(0xFFFF) as u16;
        segment[14..16].copy_from_slice(&window.to_be_bytes());
        segment[20..20 + len].copy_from_slice(&payload[..len]);
        let mut pseudo = [0; 12];
        pseudo[..4].copy_from_slice(&self.address);
        pseudo[4..8].copy_from_slice(&tcp.remote);
        pseudo[9] = TCP;
        pseudo[10..12].copy_from_slice(&((20 + len) as u16).to_be_bytes());
        let check = checksum(sum(&segment[..20 + len], sum(&pseudo, 0)));
        segment[16..18].copy_from_slice(&check.to_be_bytes());
        let remote = tcp.remote;
        self.send_ip(remote, TCP, &segment[..20 + len])
    }

    fn handle_tcp(&mut self, from: Ip, segment: &[u8]) {
        let tcp = &mut self.tcp;
        let ours = tcp.state != State::Closed
            && from == tcp.remote
            && be16(segment, 0) == tcp.remote_port
            && be16(segment, 2) == tcp.local_port;
        if !ours {
            return;
        }
        let (seq, ack, flags) = (be32(segment, 4), be32(segment, 8), segment[13]);
        let offset = usize::from(segment[12] >> 4) * 4;
        let payload = &segment[offset.min(segment.len())..];
        if flags & RST != 0 {
            tcp.reset = true;
            tcp.state = State::Closed;
            return;
        }
        if flags & ACK != 0 && ack.wrapping_sub(tcp.acked) as i32 > 0 {
            tcp.acked = ack;
        }
        match tcp.state {
            State::Connecting if flags & SYN != 0 && flags & ACK != 0 && ack == tcp.send_next => {
                tcp.receive_next = seq.wrapping_add(1);
                tcp.state = State::Open;
                self.send_tcp(ACK, &[]);
            }
            State::Open => {
                let mut changed = false;
                if seq == tcp.receive_next && !payload.is_empty() {
                    let room = INBOX - tcp.inbox_len;
                    let take = payload.len().min(room);
                    tcp.inbox[tcp.inbox_len..tcp.inbox_len + take]
                        .copy_from_slice(&payload[..take]);
                    tcp.inbox_len += take;
                    tcp.receive_next = tcp.receive_next.wrapping_add(take as u32);
                    changed = true;
                }
                if flags & FIN != 0 && seq.wrapping_add(payload.len() as u32) == tcp.receive_next {
                    tcp.receive_next = tcp.receive_next.wrapping_add(1);
                    tcp.finished = true;
                    changed = true;
                }
                // Also answers segments out of order, so the server sends the missing one again.
                if changed || !payload.is_empty() {
                    self.send_tcp(ACK, &[]);
                }
            }
            _ => {}
        }
    }

    fn connect(&mut self, to: Ip, port: u16) -> Result<()> {
        let local_port = self.port();
        let start = (uptime_ms() as u32).wrapping_mul(2_654_435_761);
        self.tcp.remote = to;
        self.tcp.remote_port = port;
        self.tcp.local_port = local_port;
        self.tcp.send_next = start;
        self.tcp.acked = start;
        self.tcp.receive_next = 0;
        self.tcp.state = State::Connecting;
        self.tcp.inbox_len = 0;
        self.tcp.finished = false;
        self.tcp.reset = false;
        for _ in 0..4 {
            self.tcp.send_next = start;
            if !self.send_tcp(SYN, &[]) {
                return Err(errno::EIO);
            }
            self.tcp.send_next = start.wrapping_add(1);
            if self.wait(1500, |net| net.tcp.state != State::Connecting) {
                break;
            }
        }
        match self.tcp.state {
            State::Open => Ok(()),
            _ => {
                self.tcp.state = State::Closed;
                Err(errno::EIO)
            }
        }
    }

    /// Sends data on the open connection and waits until it has arrived.
    fn send_data(&mut self, data: &[u8]) -> Result<()> {
        for part in data.chunks(SEGMENT) {
            let start = self.tcp.send_next;
            let end = start.wrapping_add(part.len() as u32);
            let mut arrived = false;
            for _ in 0..5 {
                self.tcp.send_next = start;
                self.send_tcp(PSH | ACK, part);
                self.tcp.send_next = end;
                if self.wait(1000, |net| {
                    net.tcp.acked.wrapping_sub(end) as i32 >= 0 || net.tcp.reset
                }) {
                    arrived = !self.tcp.reset;
                    break;
                }
            }
            if !arrived {
                return Err(errno::EIO);
            }
        }
        Ok(())
    }

    /// Takes received data. Returns `None` at the end of the connection.
    fn receive_data(&mut self, out: &mut [u8], ms: u64) -> Result<Option<usize>> {
        let waited = self.wait(ms, |net| {
            net.tcp.inbox_len > 0 || net.tcp.finished || net.tcp.reset
        });
        if self.tcp.reset {
            return Err(errno::EIO);
        }
        if self.tcp.inbox_len == 0 {
            return if self.tcp.finished {
                Ok(None)
            } else if waited {
                Ok(Some(0))
            } else {
                Err(errno::EAGAIN)
            };
        }
        let was_full = self.tcp.inbox_len > INBOX / 2;
        let count = self.tcp.inbox_len.min(out.len());
        out[..count].copy_from_slice(&self.tcp.inbox[..count]);
        self.tcp.inbox.copy_within(count..self.tcp.inbox_len, 0);
        self.tcp.inbox_len -= count;
        if was_full {
            // Tells the server that there is room again.
            self.send_tcp(ACK, &[]);
        }
        Ok(Some(count))
    }

    fn close(&mut self) {
        if self.tcp.state == State::Open {
            self.send_tcp(FIN | ACK, &[]);
        }
        self.tcp.state = State::Closed;
    }

    /// Downloads `url` (`http://host[:port]/path`) and gives the body to `keep` in parts, after the
    /// length that the server announced, if any.
    pub fn http_get(
        &mut self,
        url: &str,
        mut keep: impl FnMut(Option<usize>, &[u8]) -> Result<()>,
    ) -> Result<usize> {
        let rest = url.strip_prefix("http://").ok_or(errno::EINVAL)?;
        let (host_port, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let path = if path.is_empty() { "/" } else { path };
        let (host, port) = match host_port.rsplit_once(':') {
            Some((host, port)) => (host, port.parse().map_err(|_| errno::EINVAL)?),
            None => (host_port, 80),
        };
        let address = self.lookup(host).ok_or(errno::ENOENT)?;
        self.connect(address, port)?;
        let mut request = [0u8; 512];
        let mut len = 0;
        for part in [
            "GET ",
            path,
            " HTTP/1.0\r\nHost: ",
            host,
            "\r\nUser-Agent: HollowStarOS\r\nConnection: close\r\n\r\n",
        ] {
            let bytes = part.as_bytes();
            if len + bytes.len() > request.len() {
                self.close();
                return Err(errno::EINVAL);
            }
            request[len..len + bytes.len()].copy_from_slice(bytes);
            len += bytes.len();
        }
        if let Err(code) = self.send_data(&request[..len]) {
            self.close();
            return Err(code);
        }
        let result = self.read_response(&mut keep);
        self.close();
        result
    }

    fn read_response(
        &mut self,
        keep: &mut impl FnMut(Option<usize>, &[u8]) -> Result<()>,
    ) -> Result<usize> {
        let mut head = [0u8; 4096];
        let mut head_len = 0;
        let mut part = [0u8; 4096];
        // The headers end with an empty line.
        let body_start = loop {
            let Some(count) = self.receive_data(&mut part, 10_000)? else {
                return Err(errno::EIO);
            };
            let room = head.len() - head_len;
            if count > room {
                return Err(errno::EIO);
            }
            head[head_len..head_len + count].copy_from_slice(&part[..count]);
            head_len += count;
            if let Some(end) = head[..head_len].windows(4).position(|w| w == b"\r\n\r\n") {
                break end + 4;
            }
        };
        let text = core::str::from_utf8(&head[..body_start]).map_err(|_| errno::EIO)?;
        let status = text.split(' ').nth(1).and_then(|s| s.parse::<u16>().ok());
        if status != Some(200) {
            return Err(errno::ENOENT);
        }
        let length = text.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().ok())?
        });
        let mut total = head_len - body_start;
        keep(length, &head[body_start..head_len])?;
        while length.is_none_or(|length| total < length) {
            let Some(count) = self.receive_data(&mut part, 10_000)? else {
                break;
            };
            keep(length, &part[..count])?;
            total += count;
        }
        if length.is_some_and(|length| total < length) {
            return Err(errno::EIO);
        }
        Ok(total)
    }
}

/// Skips a name in a DNS message, which may end with a pointer.
fn skip_name(message: &[u8], mut at: usize) -> Option<usize> {
    loop {
        let len = *message.get(at)?;
        if len == 0 {
            return Some(at + 1);
        }
        if len & 0xC0 == 0xC0 {
            return Some(at + 2);
        }
        at += 1 + usize::from(len);
    }
}
