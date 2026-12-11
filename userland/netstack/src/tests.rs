//! Two stacks connected by a pretend cable that can lose frames.

use super::*;

const A: Ip = [10, 0, 0, 1];
const B: Ip = [10, 0, 0, 2];
const MASK: Ip = [255, 255, 255, 0];

/// Runs `test` on a thread with room for two stacks.
fn big(test: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(test)
        .unwrap()
        .join()
        .unwrap();
}

struct Net {
    a: Box<Stack>,
    b: Box<Stack>,
    now: u64,
    /// Frames sent so far, and those to lose (by number).
    sent: usize,
    lose: Vec<usize>,
}

impl Net {
    fn new() -> Self {
        let mut a = Box::new(Stack::new());
        let mut b = Box::new(Stack::new());
        a.set_mac([2, 0, 0, 0, 0, 1]);
        b.set_mac([2, 0, 0, 0, 0, 2]);
        a.configure(A, MASK, NO_ADDRESS, NO_ADDRESS);
        b.configure(B, MASK, NO_ADDRESS, NO_ADDRESS);
        Self {
            a,
            b,
            now: 1,
            sent: 0,
            lose: Vec::new(),
        }
    }

    /// Moves frames both ways and lets `ms` milliseconds pass, 10 at a time.
    fn run(&mut self, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            for _ in 0..1000 {
                let mut moved = false;
                let mut frame = [0; FRAME];
                while let Some(len) = self.a.transmit(&mut frame) {
                    moved = true;
                    self.sent += 1;
                    if !self.lose.contains(&self.sent) {
                        self.b.receive(&frame[..len], self.now);
                    }
                }
                while let Some(len) = self.b.transmit(&mut frame) {
                    moved = true;
                    self.sent += 1;
                    if !self.lose.contains(&self.sent) {
                        self.a.receive(&frame[..len], self.now);
                    }
                }
                self.a.poll(self.now);
                self.b.poll(self.now);
                if !moved {
                    break;
                }
            }
            self.now += 10;
        }
    }

    /// A connection from A to a listener on B: (client on A, server on B).
    fn connect(&mut self) -> (usize, usize) {
        let listener = self.b.socket(Kind::Tcp).unwrap();
        self.b.bind(listener, NO_ADDRESS, 80).unwrap();
        self.b.listen(listener, 4).unwrap();
        let client = self.a.socket(Kind::Tcp).unwrap();
        self.a.connect(client, B, 80).unwrap();
        assert_eq!(self.a.connected(client), Ok(false));
        self.run(50);
        assert_eq!(self.a.connected(client), Ok(true));
        assert_ne!(self.b.ready(listener) & READABLE, 0);
        let server = self.b.accept(listener).unwrap();
        assert_eq!(self.b.peer(server).unwrap().0, A);
        (client, server)
    }
}

fn read_all(stack: &mut Stack, s: usize, out: &mut Vec<u8>) -> bool {
    let mut part = [0; 3000];
    loop {
        match stack.recv(s, &mut part, false) {
            Ok(0) => return true,
            Ok(count) => out.extend_from_slice(&part[..count]),
            Err(errno::EAGAIN) => return false,
            Err(error) => panic!("recv failed: {error}"),
        }
    }
}

#[test]
fn checksum_of_known_header() {
    // An IPv4 header from RFC 1071 examples: the sum over a correct header is 0.
    let header = [
        0x45, 0x00, 0x00, 0x73, 0x00, 0x00, 0x40, 0x00, 0x40, 0x11, 0xb8, 0x61, 0xc0, 0xa8, 0x00,
        0x01, 0xc0, 0xa8, 0x00, 0xc7,
    ];
    assert_eq!(wire::checksum(wire::sum(&header, 0)), 0);
}

#[test]
fn ring_wraps() {
    let mut ring = Ring::<8>::new();
    assert_eq!(ring.push(b"abcdef"), 6);
    ring.pop(4);
    assert_eq!(ring.push(b"ghijklmn"), 6);
    let mut out = [0; 8];
    assert_eq!(ring.read_at(0, &mut out), 8);
    assert_eq!(&out, b"efghijkl");
}

#[test]
fn ping_and_arp() {
    big(|| {
        let mut net = Net::new();
        let ping = net.a.socket(Kind::Icmp).unwrap();
        let request = [8, 0, 0, 0, 0, 0, 0, 7, b'h', b'i'];
        assert_eq!(net.a.send_to(ping, B, 0, &request), Ok(10));
        net.run(20);
        let mut reply = [0; 64];
        let (len, from, _) = net.a.recv_from(ping, &mut reply, false).unwrap();
        assert_eq!((len, from), (10, B));
        assert_eq!(reply[0], 0);
        assert_eq!(&reply[6..10], &[0, 7, b'h', b'i']);
    });
}

#[test]
fn udp_both_ways() {
    big(|| {
        let mut net = Net::new();
        let server = net.b.socket(Kind::Udp).unwrap();
        net.b.bind(server, NO_ADDRESS, 53).unwrap();
        let client = net.a.socket(Kind::Udp).unwrap();
        net.a.send_to(client, B, 53, b"question").unwrap();
        net.run(20);
        let mut data = [0; 100];
        let (len, from, port) = net.b.recv_from(server, &mut data, false).unwrap();
        assert_eq!((&data[..len], from), (&b"question"[..], A));
        net.b.send_to(server, from, port, b"answer").unwrap();
        net.run(20);
        let (len, from, from_port) = net.a.recv_from(client, &mut data, false).unwrap();
        assert_eq!((&data[..len], from, from_port), (&b"answer"[..], B, 53));
        assert_eq!(
            net.a.recv_from(client, &mut data, false),
            Err(errno::EAGAIN)
        );
        // The port is taken.
        let other = net.b.socket(Kind::Udp).unwrap();
        assert_eq!(net.b.bind(other, NO_ADDRESS, 53), Err(errno::EADDRINUSE));
    });
}

#[test]
fn tcp_transfer_and_close() {
    big(|| {
        let mut net = Net::new();
        let (client, server) = net.connect();
        let data: Vec<u8> = (0..100_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut sent = 0;
        let mut got = Vec::new();
        for _ in 0..2000 {
            if sent < data.len() {
                match net.a.send(client, &data[sent..]) {
                    Ok(count) => sent += count,
                    Err(errno::EAGAIN) => {}
                    Err(error) => panic!("send failed: {error}"),
                }
            } else {
                net.a.close(client).unwrap();
            }
            net.run(10);
            if read_all(&mut net.b, server, &mut got) {
                break;
            }
        }
        assert_eq!(got.len(), data.len());
        assert!(got == data);
        // The server answers and closes too.
        net.b.send(server, b"bye").unwrap();
        net.b.close(server).unwrap();
        net.run(3000);
        assert_eq!(net.a.socket_info(client).map(|s| s.state()), None);
        assert_eq!(net.b.socket_info(server).map(|s| s.state()), None);
    });
}

#[test]
fn tcp_sends_lost_segments_again() {
    big(|| {
        let mut net = Net::new();
        let (client, server) = net.connect();
        // Loses some of the next frames, data and acknowledgements.
        let start = net.sent;
        net.lose = vec![start + 1, start + 3, start + 4, start + 9, start + 15];
        let data: Vec<u8> = (0..40_000u32).map(|i| (i % 253) as u8).collect();
        let mut sent = 0;
        let mut got = Vec::new();
        for _ in 0..3000 {
            if sent < data.len() {
                if let Ok(count) = net.a.send(client, &data[sent..]) {
                    sent += count;
                }
            }
            net.run(10);
            read_all(&mut net.b, server, &mut got);
            if got.len() == data.len() {
                break;
            }
        }
        assert!(got == data);
    });
}

#[test]
fn tcp_refused_and_reset() {
    big(|| {
        let mut net = Net::new();
        let client = net.a.socket(Kind::Tcp).unwrap();
        net.a.connect(client, B, 81).unwrap();
        net.run(50);
        assert_eq!(net.a.connected(client), Err(errno::ECONNREFUSED));

        let (client, server) = net.connect();
        // Closing with unread data sends RST.
        net.a.send(client, b"unread").unwrap();
        net.run(20);
        net.b.close(server).unwrap();
        net.run(20);
        let mut out = [0; 10];
        assert_eq!(net.a.recv(client, &mut out, false), Err(errno::ECONNRESET));
    });
}

#[test]
fn tcp_times_out_without_answer() {
    big(|| {
        let mut net = Net::new();
        let (client, _server) = net.connect();
        // Everything from now on is lost.
        net.lose = (net.sent + 1..net.sent + 1000).collect();
        net.a.send(client, b"lost").unwrap();
        net.run(200_000);
        let mut out = [0; 10];
        assert_eq!(net.a.recv(client, &mut out, false), Err(errno::ETIMEDOUT));
    });
}

#[test]
fn tcp_waits_for_window() {
    big(|| {
        let mut net = Net::new();
        let (client, server) = net.connect();
        // B does not read: A can send only BUFFER bytes, then the window is closed.
        let data = vec![1u8; BUFFER * 3];
        let mut sent = 0;
        for _ in 0..200 {
            if let Ok(count) = net.a.send(client, &data[sent..]) {
                sent += count;
            }
            net.run(10);
        }
        assert_eq!(sent, BUFFER * 2);
        assert_eq!(net.b.ready(server) & READABLE, READABLE);
        let mut got = Vec::new();
        for _ in 0..2000 {
            if let Ok(count) = net.a.send(client, &data[sent..]) {
                sent += count;
            }
            net.run(10);
            read_all(&mut net.b, server, &mut got);
            if got.len() == data.len() {
                break;
            }
        }
        assert_eq!(got.len(), data.len());
    });
}

#[test]
fn loopback_tcp() {
    big(|| {
        let mut stack = Box::new(Stack::new());
        stack.set_mac([2, 0, 0, 0, 0, 3]);
        let listener = stack.socket(Kind::Tcp).unwrap();
        stack.bind(listener, LOOPBACK, 7).unwrap();
        stack.listen(listener, 2).unwrap();
        let client = stack.socket(Kind::Tcp).unwrap();
        stack.connect(client, LOOPBACK, 7).unwrap();
        for now in 0..10 {
            stack.poll(now);
        }
        let server = stack.accept(listener).unwrap();
        stack.send(client, b"echo").unwrap();
        stack.close(client).unwrap();
        for now in 10..20 {
            stack.poll(now);
        }
        let mut out = [0; 10];
        assert_eq!(stack.recv(server, &mut out, false), Ok(4));
        assert_eq!(stack.recv(server, &mut out, false), Ok(0));
        let mut frame = [0; FRAME];
        assert_eq!(stack.transmit(&mut frame), None);
    });
}

#[test]
fn dhcp_gets_an_address() {
    big(|| {
        let mut net = Net::new();
        // B plays a small DHCP server on its port 67.
        net.a
            .configure(NO_ADDRESS, NO_ADDRESS, NO_ADDRESS, NO_ADDRESS);
        let server = net.b.socket(Kind::Udp).unwrap();
        net.b.bind(server, NO_ADDRESS, 67).unwrap();
        net.a.start_dhcp(net.now);
        let mut message = [0; 600];
        for kind in [2u8, 5] {
            net.run(20);
            let (len, ..) = net.b.recv_from(server, &mut message, false).unwrap();
            assert!(len > 240);
            let mut answer = [0; 300];
            answer[..240].copy_from_slice(&message[..240]);
            answer[0] = 2;
            answer[16..20].copy_from_slice(&[10, 0, 0, 9]);
            let options = [
                53, 1, kind, 54, 4, 10, 0, 0, 2, 1, 4, 255, 255, 255, 0, 3, 4, 10, 0, 0, 2, 6, 4,
                10, 0, 0, 3, 255,
            ];
            answer[240..240 + options.len()].copy_from_slice(&options);
            net.b
                .send_to(server, EVERYONE, 68, &answer[..240 + options.len()])
                .unwrap();
        }
        net.run(20);
        assert_eq!(net.a.address, [10, 0, 0, 9]);
        assert_eq!((net.a.gateway, net.a.dns), ([10, 0, 0, 2], [10, 0, 0, 3]));
    });
}
