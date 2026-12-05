#![no_std]
#![no_main]

//! Network server (`svc.net`) for wired cards: Intel PRO/1000, Realtek RTL8139 and RTL8101E/8168.
//! Gets an address by DHCP, answers pings, and downloads files over HTTP for system updates.

mod card;
mod e1000;
mod net;
mod rtl8139;
mod rtl8169;

use libdelta::delta_abi::{
    IpcMessage, MSG_NET_FETCH, MSG_NET_STATUS, NET_E1000, NET_RTL8139, NET_RTL8169, NetStatus,
    SVC_NET, errno, pack_msg,
};
use libdelta::{
    Result, Shm, fs, net_controller, port_create, port_recv_timeout, port_reply, println,
    service_register, uptime_ms,
};

use crate::card::Card;
use crate::net::Net;

/// Largest download whose length the server does not tell.
const UNKNOWN_LENGTH: usize = 12 << 20;
const DHCP_AGAIN_MS: u64 = 10_000;

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    match serve() {
        Ok(()) => 0,
        Err(code) => {
            println!("[net]    Stopped: error {code}");
            1
        }
    }
}

fn serve() -> Result<()> {
    let info = net_controller(0)?;
    match info.kind {
        NET_E1000 => run(e1000::E1000::new(info.virt_base)?, info.kind),
        NET_RTL8139 => run(rtl8139::Rtl8139::new(info.virt_base as u16)?, info.kind),
        NET_RTL8169 => run(rtl8169::Rtl8169::new(info.virt_base)?, info.kind),
        _ => Err(errno::ENODEV),
    }
}

fn run<C: Card>(card: C, kind: u32) -> Result<()> {
    let mut net = Net::new(card);
    let [a, b, c, d, e, f] = net.mac;
    println!("[net]    Card {kind}, address {a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}");
    let port = port_create(8)?;
    service_register(SVC_NET, port)?;
    let mut next_dhcp = 0;
    loop {
        while net.poll() {}
        if net.address == [0; 4] && uptime_ms() >= next_dhcp && net.card.link() {
            next_dhcp = uptime_ms() + DHCP_AGAIN_MS;
            if net.dhcp() {
                let [a, b, c, d] = net.address;
                println!("[net]    Address {a}.{b}.{c}.{d} from DHCP");
            }
        }
        let Ok(msg) = port_recv_timeout(port, 20) else {
            continue;
        };
        let reply = match msg.tag {
            MSG_NET_STATUS => {
                let status = NetStatus {
                    mac: net.mac,
                    link: u8::from(net.card.link()),
                    card: kind as u8,
                    address: net.address,
                    gateway: net.gateway,
                    dns: net.dns,
                };
                pack_msg(MSG_NET_STATUS, &status)
            }
            MSG_NET_FETCH => {
                let result = fetch(&mut net, &msg);
                if let Err(code) = result {
                    println!("[net]    Download failed: error {code}");
                }
                let mut reply = IpcMessage::from_bytes(
                    MSG_NET_FETCH,
                    &(result.unwrap_or(0) as u64).to_le_bytes(),
                );
                reply.flags = result.map_or_else(|code| code.unsigned_abs() as u32, |_| 0);
                reply
            }
            _ => IpcMessage::new(0),
        };
        let _ = port_reply(&msg, &reply);
    }
}

/// Downloads `<URL>\n<path>` from the caller's shared memory into the file.
fn fetch<C: Card>(net: &mut Net<C>, msg: &IpcMessage) -> Result<usize> {
    let id = msg.data[..8].try_into().map_or(0, u64::from_le_bytes) as usize;
    let request = Shm::open(id)?;
    let end = request
        .iter()
        .position(|b| *b == 0)
        .unwrap_or(request.len());
    let text = core::str::from_utf8(&request[..end]).map_err(|_| errno::EINVAL)?;
    let (url, path) = text.split_once('\n').ok_or(errno::EINVAL)?;
    let (url, path) = (url.trim(), path.trim());
    if net.address == [0; 4] && !net.dhcp() {
        return Err(errno::ENODEV);
    }
    let mut body: Option<Shm> = None;
    let mut len = 0;
    net.http_get(url, |length, part| {
        let data = match &mut body {
            Some(data) => data,
            None => body.insert(Shm::new(length.unwrap_or(UNKNOWN_LENGTH).max(1))?),
        };
        let room = data.len() - len;
        if part.len() > room {
            return Err(errno::ENOMEM);
        }
        data[len..len + part.len()].copy_from_slice(part);
        len += part.len();
        Ok(())
    })?;
    let data = body.as_ref().map_or(&[][..], |data| &data[..len]);
    fs::write(path, data)?;
    println!("[net]    {url}: {len} bytes");
    Ok(len)
}
