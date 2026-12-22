//! Network commands: `net`, `host`, `ping`, `wget` and `ntp`.

#[path = "../../../apps/utilities/nettools/src/ntp.rs"]
mod ntp_client;

use libdelta::delta_abi::{NETFS_FTP, NETFS_SMB, errno};
use libdelta::net::{self, Ip, Socket};
use libdelta::{Result, fs, println, sleep, uptime_ms};

fn show(ip: Ip) -> ShowIp {
    ShowIp(ip)
}

struct ShowIp(Ip);

impl core::fmt::Display for ShowIp {
    fn fmt(&self, out: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let [a, b, c, d] = self.0;
        write!(out, "{a}.{b}.{c}.{d}")
    }
}

/// Gives DHCP some time right after the start, unless `name` is this computer.
fn wait(name: &str) {
    if name != "localhost" && !name.starts_with("127.") {
        let _ = net::wait_for_address(10_000);
    }
}

/// Connects `ftp://` or `smb://` as a network drive with the name of its folder or server.
pub fn connect(url: &str) -> Result<()> {
    let (scheme, address) = url.split_once("://").ok_or(errno::EINVAL)?;
    let kind = match scheme {
        "ftp" => NETFS_FTP,
        "smb" => NETFS_SMB,
        _ => return Err(errno::EINVAL),
    };
    // Without the user, the password and the port.
    let place = address.rsplit_once('@').map_or(address, |parts| parts.1);
    let (host, folder) = place.split_once('/').unwrap_or((place, ""));
    let host = host.split_once(':').map_or(host, |parts| parts.0);
    let folder = folder.trim_end_matches('/');
    let name = match folder.rsplit_once('/').map_or(folder, |parts| parts.1) {
        "" => host,
        name => name,
    };
    wait(host);
    let place = fs::connect(kind, name, address, "", "")?;
    println!("{}", &*place);
    Ok(())
}

pub fn status() -> Result<()> {
    let status = net::status()?;
    let [a, b, c, d, e, f] = status.mac;
    let link = if status.link != 0 {
        "connected"
    } else {
        "no cable"
    };
    println!(
        "Card {}, {a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}, {link}",
        status.card
    );
    println!(
        "Address {}, gateway {}, DNS {}",
        show(status.address),
        show(status.gateway),
        show(status.dns)
    );
    Ok(())
}

pub fn host(name: &str) -> Result<()> {
    let ip = net::resolve(name.trim())?;
    println!("{} has address {}", name.trim(), show(ip));
    Ok(())
}

pub fn ping(rest: &str) -> Result<()> {
    let mut words = rest.split_whitespace();
    let name = words.next().ok_or(errno::EINVAL)?;
    let count: u16 = match words.next() {
        Some(count) => count.parse().map_err(|_| errno::EINVAL)?,
        None => 4,
    };
    wait(name);
    let ip = net::resolve(name)?;
    let socket = Socket::icmp()?;
    let mut answered = 0;
    for sequence in 1..=count {
        match net::ping(&socket, ip, sequence, 2000) {
            Ok(ms) => {
                answered += 1;
                println!("Reply from {}: seq={sequence} time={ms} ms", show(ip));
                sleep(500);
            }
            Err(errno::ETIMEDOUT) => println!("No reply from {}: seq={sequence}", show(ip)),
            Err(error) => return Err(error),
        }
    }
    println!("{count} sent, {answered} answered");
    Ok(())
}

pub fn wget(rest: &str) -> Result<()> {
    let mut words = rest.split_whitespace();
    let url = words.next().ok_or(errno::EINVAL)?;
    wait(net::split_url(url)?.0);
    let start = uptime_ms();
    let bytes = match words.next() {
        Some(path) => net::download(url, path)?,
        None => net::http_get(url, |_, _| Ok(()))?,
    };
    let ms = (uptime_ms() - start).max(1);
    println!(
        "wget: {bytes} bytes in {ms} ms ({} KiB/s)",
        bytes as u64 * 1000 / 1024 / ms
    );
    Ok(())
}

pub fn ntp(rest: &str) -> Result<()> {
    let server = rest.split_whitespace().next().unwrap_or("");
    let name = if server.is_empty() {
        netstack::ntp::DEFAULT_SERVER
    } else {
        server
    };
    wait(name);
    let res = ntp_client::sync(name)?;
    let c = res.clock;
    println!(
        "NTP {name} ({}): {:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC (stratum {})",
        show(res.address),
        c.year,
        c.month,
        c.day,
        c.hour,
        c.minute,
        c.second,
        res.stratum
    );
    Ok(())
}
