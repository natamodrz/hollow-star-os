//! Getting an address from a DHCP server (RFC 2131): discover, offer, request, acknowledgement,
//! and asking again in the middle of the lease.

use crate::wire::{be32, ip_at, put32};
use crate::{EVERYONE, Ip, NO_ADDRESS, Stack};

pub const SERVER: u16 = 67;
pub const CLIENT: u16 = 68;
const DISCOVER: u8 = 1;
const OFFER: u8 = 2;
const REQUEST: u8 = 3;
const ACK: u8 = 5;
const NAK: u8 = 6;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Off = 0,
    Discover,
    Request,
    Bound,
}

pub struct Dhcp {
    phase: Phase,
    id: u32,
    /// When to send the next message (or renew, when bound).
    next: u64,
    tries: u32,
    offered: Ip,
    server: Ip,
}

impl Dhcp {
    pub const fn new() -> Self {
        Self {
            phase: Phase::Off,
            id: 0,
            next: 0,
            tries: 0,
            offered: NO_ADDRESS,
            server: NO_ADDRESS,
        }
    }

    pub fn start(&mut self, id: u32, now: u64) {
        *self = Self {
            phase: Phase::Discover,
            id,
            next: now,
            ..Self::new()
        };
    }

    pub fn stop(&mut self) {
        self.phase = Phase::Off;
    }

    /// Waiting for an answer.
    pub fn active(&self) -> bool {
        matches!(self.phase, Phase::Discover | Phase::Request)
    }

    pub fn due(&self, now: u64) -> bool {
        self.phase != Phase::Off && now >= self.next
    }
}

impl Stack {
    pub(crate) fn dhcp_send(&mut self) {
        let now = self.now;
        let dhcp = &mut self.dhcp;
        match dhcp.phase {
            Phase::Bound => {
                // Half of the lease is over: ask for the same address again.
                dhcp.phase = Phase::Request;
                dhcp.tries = 0;
                dhcp.offered = self.address;
            }
            Phase::Request if dhcp.tries >= 4 => {
                dhcp.phase = Phase::Discover;
                dhcp.tries = 0;
            }
            _ => {}
        }
        dhcp.tries += 1;
        // 2, 4, 8 seconds, then every 8.
        dhcp.next = now + 1000 * (1 << dhcp.tries.min(3));
        let kind = if dhcp.phase == Phase::Discover {
            DISCOVER
        } else {
            REQUEST
        };
        let (id, offered, server) = (dhcp.id, dhcp.offered, dhcp.server);
        let mut message = [0; 300];
        message[..4].copy_from_slice(&[1, 1, 6, 0]);
        put32(&mut message, 4, id);
        // Answers to everyone: we may have no address yet.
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
        if kind == REQUEST {
            option(50, &offered);
            if server != NO_ADDRESS {
                option(54, &server);
            }
        }
        // Mask, router, DNS server, lease time, server.
        option(55, &[1, 3, 6, 51, 54]);
        message[at] = 255;
        self.send_udp(NO_ADDRESS, CLIENT, EVERYONE, SERVER, &message[..at + 1]);
    }

    pub(crate) fn dhcp_in(&mut self, answer: &[u8]) {
        let dhcp = &mut self.dhcp;
        if !dhcp.active()
            || answer.len() < 240
            || answer[0] != 2
            || be32(answer, 4) != dhcp.id
            || answer[28..34] != self.mac
        {
            return;
        }
        let offered = ip_at(answer, 16);
        let (mut kind, mut server, mut mask, mut gateway, mut dns, mut lease) =
            (0, NO_ADDRESS, NO_ADDRESS, NO_ADDRESS, NO_ADDRESS, 3600);
        let mut at = 240;
        while at + 1 < answer.len() && answer[at] != 255 {
            if answer[at] == 0 {
                at += 1;
                continue;
            }
            let (code, size) = (answer[at], usize::from(answer[at + 1]));
            let value = &answer[(at + 2).min(answer.len())..(at + 2 + size).min(answer.len())];
            match (code, value.len()) {
                (53, 1) => kind = value[0],
                (54, 4) => server = ip_at(value, 0),
                (1, 4) => mask = ip_at(value, 0),
                (3, 4..) => gateway = ip_at(value, 0),
                (6, 4..) => dns = ip_at(value, 0),
                (51, 4) => lease = be32(value, 0),
                _ => {}
            }
            at += 2 + size;
        }
        match (dhcp.phase, kind) {
            (Phase::Discover, OFFER) => {
                dhcp.phase = Phase::Request;
                (dhcp.offered, dhcp.server) = (offered, server);
                (dhcp.tries, dhcp.next) = (0, self.now);
            }
            (Phase::Request, ACK) => {
                dhcp.phase = Phase::Bound;
                dhcp.next = self.now + u64::from(lease.clamp(60, 86_400)) * 500;
                (self.address, self.mask, self.gateway, self.dns) = (offered, mask, gateway, dns);
            }
            (Phase::Request, NAK) => {
                dhcp.phase = Phase::Discover;
                (dhcp.tries, dhcp.next) = (0, self.now);
                self.address = NO_ADDRESS;
            }
            _ => {}
        }
    }
}
