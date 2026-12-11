//! TCP: connections, sending again after losses, the window of the other side, FIN and RST.

use crate::wire::{be16, be32, checksum, pseudo, put16, put32, sum};
use crate::{Ip, Kind, PACKET, Socket, Stack, State, TCP, errno};

const FIN: u8 = 1;
const SYN: u8 = 2;
const RST: u8 = 4;
const PSH: u8 = 8;
const ACK: u8 = 16;
/// Our largest segment on Ethernet.
const MSS: u16 = 1460;
/// Without the option, RFC 1122 says 536.
const DEFAULT_MSS: u16 = 536;
const FIRST_RTO: u64 = 1000;
const MAX_RTO: u64 = 16_000;
const SYN_TRIES: u32 = 5;
const DATA_TRIES: u32 = 8;
/// Short, because nothing here needs the full two minutes.
const TIME_WAIT: u64 = 2000;
/// How long a closed socket waits for the other side's FIN.
const FIN_WAIT: u64 = 30_000;

/// Sets the sequence numbers of a connection that we open.
pub(crate) fn start(socket: &mut Socket, iss: u32) {
    socket.iss = iss;
    socket.snd_una = iss;
    socket.snd_nxt = iss.wrapping_add(1);
    socket.snd_max = socket.snd_nxt;
    socket.mss = DEFAULT_MSS;
    socket.rto = FIRST_RTO;
    socket.retries = 0;
}

/// Whether `a` comes after `b` in sequence space.
fn after(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) > 0
}

/// The MSS option of a SYN, if any.
fn mss_option(segment: &[u8], offset: usize) -> Option<u16> {
    let mut at = 20;
    while at < offset {
        match segment[at] {
            0 => break,
            1 => at += 1,
            2 if at + 4 <= offset && segment[at + 1] == 4 => return Some(be16(segment, at + 2)),
            _ => at += usize::from(segment[at + 1].max(2)),
        }
    }
    None
}

impl Stack {
    /// Sends one segment of socket `s`; `data` are `(offset in tx, length)`.
    fn tcp_segment(&mut self, s: usize, flags: u8, seq: u32, data: (usize, usize)) {
        let mut segment = [0; PACKET - 20];
        let socket = &mut self.sockets[s];
        let header = if flags & SYN != 0 { 24 } else { 20 };
        let (offset, len) = data;
        let len = socket
            .tx
            .read_at(offset, &mut segment[header..header + len]);
        put16(&mut segment, 0, socket.local_port);
        put16(&mut segment, 2, socket.remote_port);
        put32(&mut segment, 4, seq);
        let ack = if flags & ACK != 0 { socket.rcv_nxt } else { 0 };
        put32(&mut segment, 8, ack);
        segment[12] = (header as u8 / 4) << 4;
        segment[13] = flags;
        let window = socket.rx.free().min(0xFFFF) as u32;
        socket.window_sent = window;
        put16(&mut segment, 14, window as u16);
        if flags & SYN != 0 {
            segment[20..22].copy_from_slice(&[2, 4]);
            put16(&mut segment, 22, MSS);
        }
        let total = header + len;
        let (from, to) = (socket.local, socket.remote);
        let check = checksum(sum(&segment[..total], pseudo(from, to, TCP, total)));
        put16(&mut segment, 16, check);
        self.send_ip(from, to, TCP, &segment[..total]);
    }

    pub(crate) fn tcp_ack(&mut self, s: usize) {
        let seq = self.sockets[s].snd_nxt;
        self.tcp_segment(s, ACK, seq, (0, 0));
    }

    pub(crate) fn tcp_send_syn(&mut self, s: usize) {
        let socket = &mut self.sockets[s];
        let iss = socket.iss;
        let flags = if socket.state == State::SynReceived {
            SYN | ACK
        } else {
            SYN
        };
        socket.timer = self.now + socket.rto;
        self.tcp_segment(s, flags, iss, (0, 0));
    }

    /// Answers a segment that belongs to no connection with RST.
    fn tcp_refuse(&mut self, from: Ip, to: Ip, segment: &[u8], payload: usize) {
        let flags = segment[13];
        if flags & RST != 0 {
            return;
        }
        let mut reply = [0; 20];
        reply[..2].copy_from_slice(&segment[2..4]);
        reply[2..4].copy_from_slice(&segment[..2]);
        if flags & ACK != 0 {
            reply[4..8].copy_from_slice(&segment[8..12]);
            reply[13] = RST;
        } else {
            let length = payload as u32 + u32::from(flags & SYN != 0) + u32::from(flags & FIN != 0);
            put32(&mut reply, 8, be32(segment, 4).wrapping_add(length));
            reply[13] = RST | ACK;
        }
        reply[12] = 5 << 4;
        let check = checksum(sum(&reply, pseudo(to, from, TCP, 20)));
        put16(&mut reply, 16, check);
        self.send_ip(to, from, TCP, &reply);
    }

    /// Ends a connection at once with RST and lets go of the socket.
    pub(crate) fn tcp_abort(&mut self, s: usize) {
        let socket = &self.sockets[s];
        if !matches!(
            socket.state,
            State::Closed | State::Listen | State::SynSent | State::TimeWait
        ) {
            let seq = socket.snd_nxt;
            self.tcp_segment(s, RST | ACK, seq, (0, 0));
        }
        self.sockets[s].reset();
    }

    /// The connection broke: the program learns `error`.
    fn tcp_fail(&mut self, s: usize, error: isize) {
        let socket = &mut self.sockets[s];
        if socket.released || socket.parent != 0 {
            socket.reset();
            return;
        }
        socket.state = State::Closed;
        socket.error = error;
        socket.timer = 0;
        socket.tx.clear();
    }

    /// A connection is completely finished.
    fn tcp_finished(&mut self, s: usize) {
        let socket = &mut self.sockets[s];
        if socket.released {
            socket.reset();
        } else {
            socket.state = State::Closed;
            socket.timer = 0;
        }
    }

    pub(crate) fn tcp_in(&mut self, from: Ip, to: Ip, segment: &[u8]) {
        if segment.len() < 20 || checksum(sum(segment, pseudo(from, to, TCP, segment.len()))) != 0 {
            return;
        }
        let offset = usize::from(segment[12] >> 4) * 4;
        if offset < 20 || offset > segment.len() {
            return;
        }
        let (from_port, to_port) = (be16(segment, 0), be16(segment, 2));
        let payload = &segment[offset..];
        let connection = self.sockets.iter().position(|s| {
            s.kind == Kind::Tcp
                && !matches!(s.state, State::Closed | State::Listen)
                && s.local_port == to_port
                && s.remote_port == from_port
                && s.remote == from
                && (s.local == to || s.local[0] == 127 && to[0] == 127)
        });
        if let Some(s) = connection {
            self.tcp_segment_in(s, segment, offset);
            return;
        }
        let listener = self.sockets.iter().position(|s| {
            s.kind == Kind::Tcp
                && s.state == State::Listen
                && s.local_port == to_port
                && (s.local == crate::NO_ADDRESS || s.local == to)
        });
        match listener {
            Some(l) if segment[13] & (SYN | ACK | RST) == SYN => {
                self.tcp_open_child(l, from, to, segment, offset);
            }
            Some(_) if segment[13] & RST != 0 => {}
            _ => self.tcp_refuse(from, to, segment, payload.len()),
        }
    }

    /// A SYN for a listening socket: a new connection waits in its queue.
    fn tcp_open_child(&mut self, l: usize, from: Ip, to: Ip, segment: &[u8], offset: usize) {
        let waiting = self.sockets.iter().filter(|c| c.parent == l + 1).count();
        if waiting >= self.sockets[l].backlog {
            return;
        }
        let Some(c) = self.sockets.iter().position(|s| s.kind == Kind::Free) else {
            return;
        };
        let iss = self.random();
        let local_port = self.sockets[l].local_port;
        let child = &mut self.sockets[c];
        child.reset();
        child.kind = Kind::Tcp;
        child.state = State::SynReceived;
        child.parent = l + 1;
        (child.local, child.local_port) = (to, local_port);
        (child.remote, child.remote_port) = (from, be16(segment, 0));
        start(child, iss);
        child.rcv_nxt = be32(segment, 4).wrapping_add(1);
        child.snd_wnd = u32::from(be16(segment, 14));
        child.mss = mss_option(segment, offset).unwrap_or(DEFAULT_MSS).min(MSS);
        self.tcp_send_syn(c);
    }

    fn tcp_segment_in(&mut self, s: usize, segment: &[u8], offset: usize) {
        let (seq, ack, flags) = (be32(segment, 4), be32(segment, 8), segment[13]);
        let window = u32::from(be16(segment, 14));
        let payload = &segment[offset..];
        let now = self.now;
        let socket = &mut self.sockets[s];

        if socket.state == State::SynSent {
            if flags & ACK != 0 && ack != socket.iss.wrapping_add(1) {
                if flags & RST == 0 {
                    let (from, to) = (socket.remote, socket.local);
                    self.tcp_refuse(from, to, segment, payload.len());
                }
                return;
            }
            if flags & RST != 0 {
                if flags & ACK != 0 {
                    self.tcp_fail(s, errno::ECONNREFUSED);
                }
                return;
            }
            if flags & SYN != 0 && flags & ACK != 0 {
                socket.rcv_nxt = seq.wrapping_add(1);
                socket.snd_una = ack;
                socket.snd_wnd = window;
                socket.mss = mss_option(segment, offset).unwrap_or(DEFAULT_MSS).min(MSS);
                socket.state = State::Established;
                (socket.timer, socket.retries, socket.rto) = (0, 0, FIRST_RTO);
                self.tcp_ack(s);
                self.tcp_output(s);
            }
            return;
        }

        // Is the segment inside our receive window?
        let room = (socket.rx.free() as u32).max(1);
        let acceptable = seq.wrapping_sub(socket.rcv_nxt) < room
            || (payload.is_empty() && seq == socket.rcv_nxt);
        if flags & RST != 0 {
            if acceptable {
                if socket.state == State::TimeWait {
                    self.tcp_finished(s);
                } else {
                    self.tcp_fail(s, errno::ECONNRESET);
                }
            }
            return;
        }
        if flags & SYN != 0 {
            // A SYN sent again because our SYN-ACK was lost; otherwise only an ACK.
            if socket.state == State::SynReceived && seq.wrapping_add(1) == socket.rcv_nxt {
                self.tcp_send_syn(s);
            } else {
                self.tcp_ack(s);
            }
            return;
        }
        if flags & ACK == 0 {
            return;
        }
        if socket.state == State::SynReceived {
            if ack != socket.snd_nxt {
                let (from, to) = (socket.remote, socket.local);
                self.tcp_refuse(from, to, segment, payload.len());
                return;
            }
            socket.state = State::Established;
            socket.snd_una = ack;
            socket.snd_wnd = window;
            (socket.timer, socket.retries, socket.rto) = (0, 0, FIRST_RTO);
        }

        // What the other side has received.
        let data_end = socket.snd_una.wrapping_add(socket.tx.len() as u32);
        if after(ack, socket.snd_una) && !after(ack, socket.snd_max) {
            let acked = ack.wrapping_sub(socket.snd_una) as usize;
            socket.tx.pop(acked);
            let fin_acked = socket.shut_write && ack == data_end.wrapping_add(1);
            socket.snd_una = ack;
            if after(ack, socket.snd_nxt) {
                socket.snd_nxt = ack;
            }
            if fin_acked {
                socket.fin_sent = true;
            }
            (socket.retries, socket.rto, socket.dup_acks) = (0, FIRST_RTO, 0);
            socket.timer = if socket.snd_nxt != socket.snd_una {
                now + socket.rto
            } else {
                0
            };
            if fin_acked {
                match socket.state {
                    State::FinWait1 => {
                        socket.state = State::FinWait2;
                        if socket.released {
                            socket.timer = now + FIN_WAIT;
                        }
                    }
                    State::Closing => {
                        socket.state = State::TimeWait;
                        socket.timer = now + TIME_WAIT;
                    }
                    State::LastAck => {
                        self.tcp_finished(s);
                        return;
                    }
                    _ => {}
                }
            }
        } else if ack == socket.snd_una
            && payload.is_empty()
            && flags & FIN == 0
            && socket.snd_max != socket.snd_una
            && window == socket.snd_wnd
        {
            // Three equal ACKs: a segment was lost, send again from there.
            socket.dup_acks += 1;
            if socket.dup_acks == 3 {
                socket.snd_nxt = socket.snd_una;
                socket.fin_sent = false;
            }
        } else if after(ack, socket.snd_max) {
            self.tcp_ack(s);
            return;
        }
        socket.snd_wnd = window;

        // Data.
        let mut answer = false;
        let receiving = matches!(
            socket.state,
            State::Established | State::FinWait1 | State::FinWait2
        );
        if !payload.is_empty() {
            answer = true;
            // Parts that came before are skipped, segments from the future dropped.
            let skip = socket.rcv_nxt.wrapping_sub(seq) as i32;
            if receiving && skip >= 0 && (skip as usize) < payload.len() {
                let new = &payload[skip as usize..];
                let count = if socket.shut_read {
                    new.len()
                } else {
                    socket.rx.push(new)
                };
                socket.rcv_nxt = socket.rcv_nxt.wrapping_add(count as u32);
            }
        }
        if flags & FIN != 0 {
            answer = true;
            let fin_seq = seq.wrapping_add(payload.len() as u32);
            if !socket.peer_fin && fin_seq == socket.rcv_nxt {
                socket.rcv_nxt = socket.rcv_nxt.wrapping_add(1);
                socket.peer_fin = true;
                let our_fin_acked = socket.fin_sent && socket.snd_una == socket.snd_nxt;
                match socket.state {
                    State::Established | State::SynReceived => socket.state = State::CloseWait,
                    State::FinWait1 if our_fin_acked => {
                        socket.state = State::TimeWait;
                        socket.timer = now + TIME_WAIT;
                    }
                    State::FinWait1 => socket.state = State::Closing,
                    State::FinWait2 => {
                        socket.state = State::TimeWait;
                        socket.timer = now + TIME_WAIT;
                    }
                    _ => {}
                }
            }
        }
        if answer {
            self.tcp_ack(s);
        }
        self.tcp_output(s);
    }

    /// Sends what the window allows, then FIN when everything is out.
    pub(crate) fn tcp_output(&mut self, s: usize) {
        let now = self.now;
        loop {
            let socket = &mut self.sockets[s];
            if !matches!(
                socket.state,
                State::Established
                    | State::CloseWait
                    | State::FinWait1
                    | State::Closing
                    | State::LastAck
            ) {
                return;
            }
            let in_flight = socket.snd_nxt.wrapping_sub(socket.snd_una) as usize;
            let sent = in_flight.min(socket.tx.len());
            let unsent = socket.tx.len() - sent;
            if unsent > 0 {
                let room = (socket.snd_wnd as usize).saturating_sub(in_flight);
                if room == 0 {
                    // The other side has no room: ask again later (persist timer).
                    if socket.timer == 0 {
                        socket.timer = now + socket.rto;
                    }
                    return;
                }
                let len = unsent.min(room).min(usize::from(socket.mss.max(1)));
                let seq = socket.snd_nxt;
                socket.snd_nxt = seq.wrapping_add(len as u32);
                if after(socket.snd_nxt, socket.snd_max) {
                    socket.snd_max = socket.snd_nxt;
                }
                if socket.timer == 0 {
                    socket.timer = now + socket.rto;
                }
                self.tcp_segment(s, PSH | ACK, seq, (sent, len));
                continue;
            }
            if socket.shut_write && !socket.fin_sent {
                let seq = socket.snd_nxt;
                socket.snd_nxt = seq.wrapping_add(1);
                if after(socket.snd_nxt, socket.snd_max) {
                    socket.snd_max = socket.snd_nxt;
                }
                socket.fin_sent = true;
                socket.state = match socket.state {
                    State::Established => State::FinWait1,
                    State::CloseWait => State::LastAck,
                    state => state,
                };
                if socket.timer == 0 {
                    socket.timer = now + socket.rto;
                }
                self.tcp_segment(s, FIN | ACK, seq, (0, 0));
            }
            return;
        }
    }

    pub(crate) fn tcp_timeout(&mut self, s: usize) {
        let socket = &mut self.sockets[s];
        socket.timer = 0;
        match socket.state {
            State::TimeWait => self.tcp_finished(s),
            State::FinWait2 => {
                if socket.released {
                    socket.reset();
                }
            }
            State::SynSent | State::SynReceived => {
                socket.retries += 1;
                if socket.retries > SYN_TRIES {
                    self.tcp_fail(s, errno::ETIMEDOUT);
                } else {
                    socket.rto = (socket.rto * 2).min(MAX_RTO);
                    self.tcp_send_syn(s);
                }
            }
            _ => {
                let in_flight = socket.snd_max != socket.snd_una;
                if !in_flight && socket.tx.is_empty() {
                    return;
                }
                socket.retries += 1;
                if socket.retries > DATA_TRIES {
                    let seq = socket.snd_nxt;
                    self.tcp_segment(s, RST | ACK, seq, (0, 0));
                    self.tcp_fail(s, errno::ETIMEDOUT);
                    return;
                }
                socket.rto = (socket.rto * 2).min(MAX_RTO);
                // Go back to the first segment without an answer.
                socket.snd_nxt = socket.snd_una;
                socket.fin_sent = false;
                if socket.snd_wnd == 0 && !socket.tx.is_empty() {
                    // Probe a closed window with one byte.
                    socket.snd_wnd = 1;
                }
                self.tcp_output(s);
                let socket = &mut self.sockets[s];
                if socket.timer == 0 && socket.snd_nxt != socket.snd_una {
                    socket.timer = self.now + socket.rto;
                }
            }
        }
    }
}
