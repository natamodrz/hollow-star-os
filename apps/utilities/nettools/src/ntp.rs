//! SNTP client over UDP port 123 using `libdelta::net` and `netstack::ntp`.
//! Shared by `nettools`, `settings` and `shell`.

use libdelta::delta_abi::{ClockPacket, errno};
use libdelta::net::{self, Ip, Socket};
use libdelta::{Result, clock, set_clock, uptime_ms};
use netstack::ntp::{
    DEFAULT_SERVER, NTP_UNIX_OFFSET, PORT, build_request, clock_to_unix, parse_reply, unix_to_clock,
};

const ATTEMPTS: usize = 2;
const TIMEOUT_MS: u64 = 2500;

/// Result of a successful clock synchronization.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct SyncResult {
    pub address: Ip,
    pub clock: ClockPacket,
    pub stratum: u8,
}

/// Queries `server` (or `pool.ntp.org` when empty) over SNTP (UDP port 123) and updates the
/// hardware clock (`svc.clock`) to the returned UTC time.
pub fn sync(server: &str) -> Result<SyncResult> {
    let server = server.trim();
    let server = if server.is_empty() {
        DEFAULT_SERVER
    } else {
        server
    };
    if !server.eq_ignore_ascii_case("localhost") && !server.starts_with("127.") {
        let _ = net::wait_for_address(5000);
    }
    let address = net::resolve(server)?;
    let socket = Socket::udp()?;

    let mut reply_buf = [0u8; 68];
    let mut last_err = errno::ETIMEDOUT;
    for attempt in 0..ATTEMPTS {
        let now_ms = uptime_ms();
        let unix_guess = clock()
            .as_ref()
            .and_then(clock_to_unix)
            .unwrap_or(1_700_000_000);
        let orig_secs = (unix_guess + NTP_UNIX_OFFSET) as u32;
        let orig_frac = ((now_ms as u32).wrapping_mul(0x0041_8937)) ^ ((attempt as u32) + 1);
        let req = build_request(orig_secs, orig_frac);
        socket.send_to(&req, address, PORT)?;

        let deadline = uptime_ms() + TIMEOUT_MS;
        while let Some(left) = deadline.checked_sub(uptime_ms()).filter(|&ms| ms > 0) {
            let (count, from, from_port) = match socket.recv_from_timeout(&mut reply_buf, left) {
                Ok(got) => got,
                Err(errno::EAGAIN) => break,
                Err(code) => return Err(code),
            };
            if from != address || from_port != PORT {
                continue;
            }
            match parse_reply(&reply_buf[..count], Some((orig_secs, orig_frac))) {
                Ok(reply) => {
                    let utc = unix_to_clock(reply.unix_seconds);
                    set_clock(&utc, true)?;
                    return Ok(SyncResult {
                        address,
                        clock: utc,
                        stratum: reply.stratum,
                    });
                }
                Err(netstack::ntp::Error::BadOrigin) => continue,
                Err(_) => {
                    last_err = errno::EIO;
                    break;
                }
            }
        }
    }
    Err(last_err)
}
