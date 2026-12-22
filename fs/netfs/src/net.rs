//! Connections of the drives, over `svc.net`.

use libcrypto::Random;
use libdelta::delta_abi::{NET_NONBLOCK, errno};
use libdelta::net::{self, Socket};
use libdelta::{Result, clock, uptime_ms};
use netdrive::{Link, Network};

/// How long a server may take to answer at first, and later.
const CONNECT_MS: u64 = 8000;
const WAIT_MS: u32 = 15_000;
/// `POLLOUT` of `poll.h`: the connection is open, or failed.
const READY: u16 = 4;

pub struct Connection(Socket);

impl Link for Connection {
    fn send(&mut self, mut data: &[u8]) -> Result<()> {
        while !data.is_empty() {
            let count = net::send_raw(self.0.raw(), data, [0; 4], 0, 0, WAIT_MS)?;
            data = &data[count..];
        }
        Ok(())
    }

    fn receive(&mut self, out: &mut [u8]) -> Result<usize> {
        self.0.recv_timeout(out, WAIT_MS.into())
    }

    fn finish(&mut self) {
        let _ = self.0.shutdown(1);
    }
}

pub struct Internet {
    random: Random,
}

impl Internet {
    pub fn new() -> Self {
        let mut numbers = [0u64; 48];
        libdelta::entropy(&mut numbers);
        let mut seed = [0u8; 48 * 8];
        for (part, number) in seed.chunks_mut(8).zip(numbers) {
            part.copy_from_slice(&number.to_le_bytes());
        }
        Self {
            random: Random::new(&seed),
        }
    }
}

impl Network for Internet {
    type Link = Connection;

    fn connect(&mut self, host: &str, port: u16) -> Result<Connection> {
        let address = net::resolve(host)?;
        let socket = Socket::tcp()?;
        match net::connect_raw(socket.raw(), address, port, NET_NONBLOCK) {
            Err(errno::EINPROGRESS) => {
                if net::poll(&[(socket.raw(), READY)], &mut [0], Some(CONNECT_MS))? == 0 {
                    return Err(errno::ETIMEDOUT);
                }
                match net::name(socket.raw(), true)?.result {
                    0 => {}
                    code => return Err(-(code as isize)),
                }
            }
            result => result?,
        }
        Ok(Connection(socket))
    }

    fn now(&self) -> u64 {
        uptime_ms()
    }

    fn date(&self) -> u64 {
        let Some(time) = clock() else { return 0 };
        // Days since 1601: the years before, their leap days, and the days of this year.
        let years = u64::from(time.year).saturating_sub(1601);
        let leap = time.year % 4 == 0 && (time.year % 100 != 0 || time.year % 400 == 0);
        const BEFORE: [u64; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
        let month = usize::from(time.month.clamp(1, 12)) - 1;
        let mut days = years * 365 + years / 4 - years / 100 + years / 400 + BEFORE[month];
        days += u64::from(leap && month > 1) + u64::from(time.day.max(1)) - 1;
        let hours = days * 24 + u64::from(time.hour);
        let seconds = (hours * 60 + u64::from(time.minute)) * 60 + u64::from(time.second);
        seconds * 10_000_000
    }

    fn random(&mut self, out: &mut [u8]) {
        self.random.fill(out);
    }
}
