#![no_std]
#![no_main]

//! Network server (`svc.net`) for wired cards: Intel PRO/100, PRO/1000 and I210, Realtek
//! RTL8139 and RTL8101E/8168, Atheros AR8131 and AR8132.
//! Gets an address by DHCP (or uses the one in `NET_CONFIG`) and offers TCP, UDP and ping sockets to programs (`MSG_NET_*`) with the
//! stack of `userland/netstack`. Requests that cannot be answered yet wait here, so one waiting
//! program does not stop the others. `firewall` decides who gets sockets.

mod atheros;
mod card;
mod e100;
mod e1000;
mod firewall;
mod frames;
mod rtl8139;
mod rtl8169;
mod usb;

use core::cell::UnsafeCell;

use libdelta::delta_abi::{
    IpcMessage, MSG_NET_ACCEPT, MSG_NET_APPS, MSG_NET_BIND, MSG_NET_CLOSE, MSG_NET_CONNECT,
    MSG_NET_FETCH, MSG_NET_LISTEN, MSG_NET_NAME, MSG_NET_POLL, MSG_NET_RECV, MSG_NET_RELOAD,
    MSG_NET_RULE, MSG_NET_SEND, MSG_NET_SHARE, MSG_NET_SHUTDOWN, MSG_NET_SOCKET, MSG_NET_STATUS,
    MSG_USB_WAKE, NET_ATHEROS, NET_ATHEROS_FAST, NET_AUTO, NET_CONFIG, NET_E100, NET_E1000,
    NET_ICMP, NET_IGB, NET_INLINE, NET_MANUAL, NET_NONBLOCK, NET_OFF, NET_PEEK, NET_POLL_MOST,
    NET_REPLY_INLINE, NET_RTL8139, NET_RTL8169, NET_TCP, NET_UDP, NET_USB, NetReply, NetRequest,
    NetStatus, ProcessInfo, SVC_NET, errno, pack_msg, unpack_msg,
};
use libdelta::{
    Result, Shm, fs, net_controller, port_create, port_recv_timeout, port_reply, println,
    process_user, processes, service_register, uptime_ms,
};
use netstack::config::Config;
use netstack::{FAILED, HANGUP, Kind, NO_ADDRESS, SOCKETS, Stack};

use crate::card::{Card, FRAME};
use crate::firewall::Firewall;

/// Requests that wait for data, room or a connection.
const WAITING: usize = if cfg!(target_pointer_width = "64") {
    256
} else {
    32
};
/// Programs that may use one socket (after `fork`).
const OWNERS: usize = 4;
const CLEANUP_MS: u64 = 2000;
/// How long the server waits for the file server before it uses DHCP without the settings.
const CONFIG_MS: u64 = 8000;

/// The settings, while they are being read and after.
struct Settings {
    config: Config,
    read: bool,
    next_try: u64,
    dhcp_started: bool,
}

impl Settings {
    /// Reads [`NET_CONFIG`]. Returns `false` if the file server cannot answer yet, unless the
    /// server should `give_up` and use DHCP.
    fn load(&mut self, stack: &mut Stack, give_up: bool) -> bool {
        let config = match fs::read(NET_CONFIG) {
            Ok(text) => Config::parse(core::str::from_utf8(&text).unwrap_or("")),
            Err(errno::ENOENT) => Config::default(),
            Err(_) if !give_up => return false,
            Err(_) => Config::default(),
        };
        self.config = config;
        self.read = true;
        match config.mode {
            NET_MANUAL => {
                stack.configure(config.address, config.mask, config.gateway, config.dns);
                println!("[net]    Fixed address from the settings");
            }
            NET_OFF => {
                stack.stop();
                println!("[net]    The network is off in the settings");
            }
            _ => {
                // DHCP starts again as soon as there is a cable.
                stack.stop();
                self.dhcp_started = false;
            }
        }
        self.dhcp_started &= config.mode == NET_AUTO;
        true
    }
}

struct Shared<T>(UnsafeCell<T>);

// SAFETY: the server has one thread.
unsafe impl<T> Sync for Shared<T> {}

/// Too large for the stack of the thread, like [`USERS`]. All zero at the start, so it takes no room in
/// the file; nothing that is not may join it.
static STACK: Shared<Stack> = Shared(UnsafeCell::new(Stack::new()));

static USERS: Shared<(Users, [Option<Waiting>; WAITING])> = Shared(UnsafeCell::new((
    Users {
        firewall: Firewall::new(),
        refs: [0; SOCKETS],
        owners: [[0; OWNERS]; SOCKETS],
    },
    [None; WAITING],
)));

#[derive(Clone, Copy)]
struct Waiting {
    msg: IpcMessage,
    deadline: u64,
}

/// Who uses each socket, and who may.
struct Users {
    firewall: Firewall,
    refs: [u32; SOCKETS],
    owners: [[u64; OWNERS]; SOCKETS],
}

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
    let Ok(info) = net_controller(0) else {
        return run(usb::Usb::open()?, NET_USB);
    };
    match info.kind {
        NET_E1000 => run(
            usb::Combo::new(e1000::E1000::new(info.virt_base, false)?),
            info.kind,
        ),
        NET_IGB => run(
            usb::Combo::new(e1000::E1000::new(info.virt_base, true)?),
            info.kind,
        ),
        NET_E100 => run(usb::Combo::new(e100::E100::new(info.virt_base)?), info.kind),
        NET_ATHEROS | NET_ATHEROS_FAST => {
            let gigabit = info.kind == NET_ATHEROS;
            run(
                usb::Combo::new(atheros::Atheros::new(info.virt_base, gigabit)?),
                info.kind,
            )
        }
        NET_RTL8139 => run(
            usb::Combo::new(rtl8139::Rtl8139::new(info.virt_base as u16)?),
            info.kind,
        ),
        NET_RTL8169 => run(
            usb::Combo::new(rtl8169::Rtl8169::new(info.virt_base)?),
            info.kind,
        ),
        NET_USB => run(usb::Usb::open()?, NET_USB),
        _ => Err(errno::ENODEV),
    }
}

fn run<C: Card>(mut card: C, kind: u32) -> Result<()> {
    // SAFETY: the only reference, for the whole life of the server, which has one thread.
    let stack = unsafe { &mut *STACK.0.get() };
    // SAFETY: as above.
    let (users, waiting) = unsafe { &mut *USERS.0.get() };
    let mut mac = card.mac();
    if mac != [0; 6] {
        stack.set_mac(mac);
        let [a, b, c, d, e, f] = mac;
        println!("[net]    Card {kind}, address {a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}");
    }
    let port = port_create(16)?;
    service_register(SVC_NET, port)?;
    let mut frame = [0; FRAME];
    let (mut shown, mut cleanup) = (NO_ADDRESS, 0);
    let mut was_linked = false;
    let mut settings = Settings {
        config: Config::default(),
        read: false,
        next_try: 0,
        dhcp_started: false,
    };
    let (mut received, mut sent) = (0u32, 0u32);
    loop {
        let now = uptime_ms();
        let linked = card.link();
        let current_mac = card.mac();
        if current_mac != mac && current_mac != [0; 6] {
            mac = current_mac;
            stack.set_mac(mac);
            let active = card.active_kind(kind);
            let [a, b, c, d, e, f] = mac;
            println!(
                "[net]    Card {active}, address {a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}"
            );
            if settings.config.mode == NET_AUTO {
                stack.stop();
                settings.dhcp_started = false;
            }
        }
        if !linked && was_linked && settings.config.mode == NET_AUTO {
            stack.stop();
            settings.dhcp_started = false;
        }
        was_linked = linked;
        let mut busy = false;
        for _ in 0..32 {
            let Some(len) = card.receive(&mut frame) else {
                break;
            };
            received = received.wrapping_add(1);
            if settings.config.mode != NET_OFF {
                stack.receive(&frame[..len], now);
            }
            busy = true;
        }
        if !settings.read && now >= settings.next_try && !settings.load(stack, now >= CONFIG_MS) {
            settings.next_try = now + 300;
        }
        if settings.read
            && settings.config.mode == NET_AUTO
            && !settings.dhcp_started
            && linked
            && mac != [0; 6]
        {
            stack.start_dhcp(now);
            settings.dhcp_started = true;
        }
        stack.poll(now);
        for slot in waiting.iter_mut() {
            let Some(wait) = slot else { continue };
            let reply = match handle(stack, users, &wait.msg, true) {
                Some(reply) => reply,
                None if now >= wait.deadline => expired(&wait.msg),
                None => continue,
            };
            let _ = port_reply(&wait.msg, &reply);
            *slot = None;
            busy = true;
        }
        for _ in 0..32 {
            let Some(len) = stack.transmit(&mut frame) else {
                break;
            };
            if settings.config.mode != NET_OFF {
                card.send(&frame[..len]);
                sent = sent.wrapping_add(1);
            }
            busy = true;
        }
        if stack.address != shown {
            shown = stack.address;
            if shown != NO_ADDRESS {
                let [a, b, c, d] = shown;
                let from = if settings.config.mode == NET_AUTO {
                    "from DHCP"
                } else {
                    "fixed"
                };
                println!("[net]    Address {a}.{b}.{c}.{d} {from}");
            }
        }
        if now >= cleanup {
            cleanup = now + CLEANUP_MS;
            forget_ended(stack, users, waiting);
        }
        let pause = if busy || stack.busy() || waiting.iter().any(Option::is_some) {
            1
        } else {
            20
        };
        let Ok(msg) = port_recv_timeout(port, pause) else {
            continue;
        };
        let reply = match msg.tag {
            MSG_USB_WAKE => continue,
            MSG_NET_STATUS => pack_msg(
                MSG_NET_STATUS,
                &NetStatus {
                    mac,
                    link: u8::from(card.link()),
                    card: card.active_kind(kind) as u8,
                    address: stack.address,
                    gateway: stack.gateway,
                    dns: stack.dns,
                    mask: stack.mask,
                    mode: settings.config.mode,
                    _pad: [0; 3],
                    received,
                    sent,
                },
            ),
            MSG_NET_RELOAD => {
                let mut reply = IpcMessage::new(MSG_NET_RELOAD);
                if !settings.load(stack, false) {
                    reply.flags = errno::EAGAIN.unsigned_abs() as u32;
                }
                reply
            }
            MSG_NET_RULE => {
                let mut reply = IpcMessage::new(MSG_NET_RULE);
                if process_user(msg.sender_pid as usize) != Ok(0) {
                    reply.flags = errno::EPERM.unsigned_abs() as u32;
                } else {
                    match msg.payload() {
                        [] => users.firewall.load(),
                        app => users.firewall.answer(app, msg.flags != 0),
                    }
                    users.close_forbidden(stack, now);
                }
                reply
            }
            MSG_NET_APPS => users.firewall.list(msg.flags),
            MSG_NET_FETCH => {
                let mut reply = IpcMessage::new(MSG_NET_FETCH);
                reply.flags = errno::ENOSYS.unsigned_abs() as u32;
                reply
            }
            _ => match handle(stack, users, &msg, false) {
                Some(reply) => reply,
                None => {
                    let request: NetRequest = unpack_msg(&msg).unwrap_or_default();
                    let deadline = match request.timeout_ms {
                        0 => u64::MAX,
                        ms => now + u64::from(ms),
                    };
                    match waiting.iter_mut().find(|slot| slot.is_none()) {
                        Some(slot) => {
                            *slot = Some(Waiting { msg, deadline });
                            continue;
                        }
                        None => answer(msg.tag, Err(errno::EAGAIN)),
                    }
                }
            },
        };
        let _ = port_reply(&msg, &reply);
    }
}

fn answer(tag: u64, result: Result<NetReply>) -> IpcMessage {
    let reply = result.unwrap_or_else(|error| NetReply {
        result: error as i64,
        ..NetReply::default()
    });
    pack_msg(tag, &reply)
}

fn expired(msg: &IpcMessage) -> IpcMessage {
    let result = if msg.tag == MSG_NET_POLL {
        // Nothing became ready in time.
        Ok(NetReply::default())
    } else if msg.tag == MSG_NET_CONNECT {
        Err(errno::ETIMEDOUT)
    } else {
        Err(errno::EAGAIN)
    };
    answer(msg.tag, result)
}

fn value(result: i64) -> NetReply {
    NetReply {
        result,
        ..NetReply::default()
    }
}

/// Answers a request, or `None` if it has to wait.
fn handle(
    stack: &mut Stack,
    users: &mut Users,
    msg: &IpcMessage,
    again: bool,
) -> Option<IpcMessage> {
    let Some(request) = unpack_msg::<NetRequest>(msg) else {
        return Some(answer(msg.tag, Err(errno::EINVAL)));
    };
    if msg.tag == MSG_NET_SOCKET {
        // Also a program that does not want to wait does it here: it asked for a socket, not whether
        // there is one.
        match users.firewall.allows(msg.sender_pid, uptime_ms())? {
            true => {}
            false => return Some(answer(msg.tag, Err(errno::EACCES))),
        }
    }
    let result = act(stack, users, msg, &request, again);
    match result {
        Err(errno::EAGAIN) if request.flags & NET_NONBLOCK == 0 => None,
        result => Some(answer(msg.tag, result)),
    }
}

fn act(
    stack: &mut Stack,
    users: &mut Users,
    msg: &IpcMessage,
    request: &NetRequest,
    again: bool,
) -> Result<NetReply> {
    let s = request.socket as usize;
    let pid = msg.sender_pid;
    if msg.tag == MSG_NET_SOCKET {
        let kind = match request.len {
            NET_TCP => Kind::Tcp,
            NET_UDP => Kind::Udp,
            NET_ICMP => Kind::Icmp,
            _ => return Err(errno::EPROTONOSUPPORT),
        };
        let s = stack.socket(kind)?;
        users.take(s, pid);
        return Ok(value(s as i64));
    }
    if msg.tag == MSG_NET_POLL {
        return poll(stack, users, pid, request);
    }
    if !users.allowed(s, pid) {
        return Err(errno::EBADF);
    }
    let (ip, port) = (request.address, request.port);
    match msg.tag {
        MSG_NET_BIND => stack.bind(s, ip, port).map(|()| value(0)),
        MSG_NET_CONNECT => {
            match stack.connect(s, ip, port) {
                Ok(()) | Err(errno::EALREADY) => {}
                Err(errno::EISCONN) if again => {}
                Err(error) => return Err(error),
            }
            match stack.connected(s)? {
                true => Ok(value(0)),
                false if request.flags & NET_NONBLOCK != 0 => Err(errno::EINPROGRESS),
                false => Err(errno::EAGAIN),
            }
        }
        MSG_NET_LISTEN => stack.listen(s, request.len as usize).map(|()| value(0)),
        MSG_NET_ACCEPT => {
            let child = stack.accept(s)?;
            users.take(child, pid);
            let (address, port) = stack.peer(child)?;
            Ok(NetReply {
                result: child as i64,
                address,
                port,
                ..NetReply::default()
            })
        }
        MSG_NET_SEND => {
            let len = request.len as usize;
            let shared;
            let data = if request.shm != 0 {
                shared = Shm::open(request.shm as usize)?;
                shared.get(..len).ok_or(errno::EINVAL)?
            } else {
                request.inline.get(..len).ok_or(errno::EINVAL)?
            };
            let sent = if ip == NO_ADDRESS {
                stack.send(s, data)?
            } else {
                stack.send_to(s, ip, port, data)?
            };
            Ok(value(sent as i64))
        }
        MSG_NET_RECV => receive(stack, s, request),
        MSG_NET_CLOSE => {
            users.refs[s] = users.refs[s].saturating_sub(1);
            if users.refs[s] == 0 {
                users.owners[s] = [0; OWNERS];
                stack.close(s)?;
            }
            Ok(value(0))
        }
        MSG_NET_SHUTDOWN => stack.shutdown(s, request.len).map(|()| value(0)),
        MSG_NET_NAME => {
            let (address, port) = stack.local(s)?;
            let (peer, peer_port) = stack.peer(s)?;
            let error = if request.flags & 1 != 0 {
                stack.take_error(s)?
            } else {
                0
            };
            let mut reply = NetReply {
                result: -(error as i64),
                address,
                port,
                ..NetReply::default()
            };
            reply.inline[..4].copy_from_slice(&peer);
            reply.inline[4..6].copy_from_slice(&peer_port.to_le_bytes());
            Ok(reply)
        }
        MSG_NET_SHARE => {
            users.refs[s] += 1;
            Ok(value(0))
        }
        _ => Err(errno::ENOSYS),
    }
}

fn receive(stack: &mut Stack, s: usize, request: &NetRequest) -> Result<NetReply> {
    let peek = request.flags & NET_PEEK != 0;
    let len = request.len as usize;
    let mut reply = NetReply::default();
    let (count, address, port) = if request.shm != 0 {
        let mut shared = Shm::open(request.shm as usize)?;
        let out = shared.get_mut(..len).ok_or(errno::EINVAL)?;
        stack.recv_from(s, out, peek)?
    } else {
        let out = reply
            .inline
            .get_mut(..len.min(NET_REPLY_INLINE))
            .ok_or(errno::EINVAL)?;
        stack.recv_from(s, out, peek)?
    };
    reply.result = count as i64;
    (reply.address, reply.port) = (address, port);
    Ok(reply)
}

fn poll(stack: &Stack, users: &mut Users, pid: u64, request: &NetRequest) -> Result<NetReply> {
    let count = (request.len as usize).min(NET_POLL_MOST);
    let mut reply = NetReply::default();
    let mut ready = 0;
    for i in 0..count {
        let entry = &request.inline[i * 8..i * 8 + 8];
        let s = u32::from_le_bytes([entry[0], entry[1], entry[2], entry[3]]) as usize;
        let events = u16::from_le_bytes([entry[4], entry[5]]);
        let revents = if users.allowed(s, pid) {
            stack.ready(s) & (events | FAILED | HANGUP)
        } else {
            // POLLNVAL
            0x020
        };
        reply.inline[i * 2..i * 2 + 2].copy_from_slice(&revents.to_le_bytes());
        ready += i64::from(revents != 0);
    }
    if ready == 0 {
        return Err(errno::EAGAIN);
    }
    reply.result = ready;
    Ok(reply)
}

impl Users {
    fn take(&mut self, s: usize, pid: u64) {
        self.refs[s] = 1;
        self.owners[s] = [0; OWNERS];
        self.owners[s][0] = pid;
    }

    /// Whether `pid` may use socket `s`: one of its programs, or a child of one (after `fork`).
    fn allowed(&mut self, s: usize, pid: u64) -> bool {
        if s >= SOCKETS || self.refs[s] == 0 {
            return false;
        }
        if self.owners[s].contains(&pid) {
            return true;
        }
        let mut list = [ProcessInfo::default(); 64];
        let count = processes(&mut list).unwrap_or(0).min(list.len());
        let parent = list[..count]
            .iter()
            .find(|p| u64::from(p.pid) == pid)
            .map(|p| u64::from(p.parent));
        if !parent.is_some_and(|parent| self.owners[s].contains(&parent)) {
            return false;
        }
        // Remembers the child, in place of a program that has ended if necessary.
        let alive = |owner: u64| list[..count].iter().any(|p| u64::from(p.pid) == owner);
        let slot = self.owners[s]
            .iter()
            .position(|owner| *owner == 0 || !alive(*owner))
            .unwrap_or(OWNERS - 1);
        self.owners[s][slot] = pid;
        true
    }
}

impl Users {
    /// Closes the sockets of programs that may no longer use the network, after a change of the rules.
    fn close_forbidden(&mut self, stack: &mut Stack, now: u64) {
        for s in 0..SOCKETS {
            let running = |pid: &u64| *pid != 0 && process_user(*pid as usize).is_ok();
            let mut owners = self.owners[s].into_iter().filter(running);
            let firewall = &mut self.firewall;
            if self.refs[s] != 0 && owners.any(|pid| firewall.allows(pid, now) == Some(false)) {
                self.refs[s] = 0;
                self.owners[s] = [0; OWNERS];
                let _ = stack.close(s);
            }
        }
    }
}

/// Closes the sockets of programs that ended without closing them, and forgets their requests.
fn forget_ended(stack: &mut Stack, users: &mut Users, waiting: &mut [Option<Waiting>]) {
    let mut list = [ProcessInfo::default(); 64];
    let Ok(count) = processes(&mut list) else {
        return;
    };
    let list = &list[..count.min(64)];
    let alive = |pid: u64| list.iter().any(|p| u64::from(p.pid) == pid);
    for s in 0..SOCKETS {
        if users.refs[s] != 0
            && !users.owners[s]
                .iter()
                .any(|owner| *owner != 0 && alive(*owner))
        {
            users.refs[s] = 0;
            users.owners[s] = [0; OWNERS];
            let _ = stack.close(s);
        }
    }
    for slot in waiting {
        if slot.is_some_and(|wait| !alive(wait.msg.sender_pid)) {
            *slot = None;
        }
    }
}

const _: () = assert!(NET_INLINE >= NET_POLL_MOST * 8);
