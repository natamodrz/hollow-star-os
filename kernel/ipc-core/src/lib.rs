#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

//! Ports, capabilities, services and synchronous calls, without locks or context switches.
//!
//! Operations that cannot finish yet return `None` after registering the calling thread. The
//! kernel then blocks the thread and repeats the operation when it wakes. Threads to wake are
//! reported through the `wake` callback.

use delta_abi::{IpcMessage, MSG_IRQ_NOTIFY, errno, rights};
use sched_core::{MAX_THREADS, Priority, ThreadId};

const MAX_PORTS: usize = 64;
const QUEUE_LEN: usize = 16;
const MAX_CAPS: usize = 1 << CAP_INDEX_BITS;
const CAP_INDEX_BITS: usize = 9;
const MAX_SERVICES: usize = 32;
/// A thread makes one call at a time.
const MAX_CALLS: usize = MAX_THREADS;
const IRQ_LINES: usize = 16;
pub const MAX_NAME: usize = 32;

pub type Wake<'a> = &'a mut dyn FnMut(ThreadId);

#[derive(Clone, Copy)]
struct Port {
    /// `None` = unused.
    owner: Option<(u64, ThreadId)>,
    receiving: bool,
    capacity: usize,
    queue: [IpcMessage; QUEUE_LEN],
    head: usize,
    count: usize,
}

impl Port {
    const UNUSED: Self = Self {
        owner: None,
        receiving: false,
        capacity: 0,
        queue: [IpcMessage::new(0); QUEUE_LEN],
        head: 0,
        count: 0,
    };
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Port(usize),
    /// Right to answer one call.
    Call(usize),
}

#[derive(Clone, Copy)]
struct Cap {
    /// `0` = unused.
    pid: u64,
    /// Changes on every reuse, so old handles stop working.
    generation: usize,
    target: Target,
    rights: u32,
}

#[derive(Clone, Copy)]
enum CallState {
    Unused,
    Waiting,
    Answered,
    /// The server died or dropped the request.
    Lost,
}

#[derive(Clone, Copy)]
struct Call {
    state: CallState,
    caller: Option<(ThreadId, Priority)>,
    server: Option<ThreadId>,
    reply: IpcMessage,
}

#[derive(Clone, Copy)]
struct Service {
    /// `None` = unused, or a private service whose process has ended. The place of that one stays
    /// taken until another service needs it.
    port: Option<usize>,
    /// Process whose descendants can find the service. `0` = everybody can.
    scope: u64,
    name: [u8; MAX_NAME],
    name_len: usize,
}

impl Service {
    fn name(&self) -> &[u8] {
        &self.name[..self.name_len]
    }
}

#[derive(Clone, Copy)]
struct IrqLine {
    port: Option<usize>,
    pending: bool,
}

/// Handle of a call in progress.
#[derive(Debug, Clone, Copy)]
pub struct CallId(usize);

pub struct Ipc {
    ports: [Port; MAX_PORTS],
    caps: [Cap; MAX_CAPS],
    calls: [Call; MAX_CALLS],
    services: [Service; MAX_SERVICES],
    irqs: [IrqLine; IRQ_LINES],
    /// Port whose queue a thread waits for, by thread slot.
    senders: [Option<(usize, ThreadId)>; MAX_THREADS],
}

impl Default for Ipc {
    fn default() -> Self {
        Self::new()
    }
}

impl Ipc {
    pub const fn new() -> Self {
        Self {
            ports: [Port::UNUSED; MAX_PORTS],
            caps: [Cap {
                pid: 0,
                generation: 0,
                target: Target::Port(0),
                rights: 0,
            }; MAX_CAPS],
            calls: [Call {
                state: CallState::Unused,
                caller: None,
                server: None,
                reply: IpcMessage::new(0),
            }; MAX_CALLS],
            services: [Service {
                port: None,
                scope: 0,
                name: [0; MAX_NAME],
                name_len: 0,
            }; MAX_SERVICES],
            irqs: [IrqLine {
                port: None,
                pending: false,
            }; IRQ_LINES],
            senders: [None; MAX_THREADS],
        }
    }

    /// Creates a port received by `thread` and returns a handle with all rights.
    pub fn create_port(
        &mut self,
        pid: u64,
        thread: ThreadId,
        capacity: usize,
    ) -> Result<usize, isize> {
        let port = self
            .ports
            .iter()
            .position(|p| p.owner.is_none())
            .ok_or(errno::ENOMEM)?;
        let handle = self.grant(pid, Target::Port(port), rights::ALL)?;
        let p = &mut self.ports[port];
        p.owner = Some((pid, thread));
        p.receiving = false;
        p.capacity = capacity.clamp(1, QUEUE_LEN);
        p.count = 0;
        Ok(handle)
    }

    /// Process that receives from the port behind `handle`.
    pub fn port_owner(&self, pid: u64, handle: usize) -> Result<u64, isize> {
        let port = self.port(pid, handle, rights::SEND)?;
        self.ports[port].owner.map(|o| o.0).ok_or(errno::ENOENT)
    }

    /// Queues a message. `None`: the queue is full.
    pub fn send(
        &mut self,
        pid: u64,
        me: ThreadId,
        handle: usize,
        mut msg: IpcMessage,
        wake: Wake,
    ) -> Result<Option<()>, isize> {
        let port = self.port(pid, handle, rights::SEND)?;
        msg.reply_port = 0;
        msg.sender_pid = pid;
        Ok(self.push(port, me, msg, wake))
    }

    /// Takes the next message. `None`: there is none yet.
    pub fn receive(
        &mut self,
        pid: u64,
        handle: usize,
        wake: Wake,
    ) -> Result<Option<IpcMessage>, isize> {
        let port = self.port(pid, handle, rights::RECEIVE)?;
        // Interrupts are not queued, so a full queue cannot lose them.
        let fired = |line: &IrqLine| line.port == Some(port) && line.pending;
        if let Some(irq) = self.irqs.iter().position(fired) {
            self.irqs[irq].pending = false;
            let mut msg = IpcMessage::new(MSG_IRQ_NOTIFY);
            msg.flags = irq as u32;
            return Ok(Some(msg));
        }
        if self.ports[port].count == 0 {
            self.ports[port].receiving = true;
            return Ok(None);
        }
        let mut msg = self.ports[port].queue[self.ports[port].head];
        if msg.reply_port != 0 {
            let call = msg.reply_port as usize - 1;
            msg.reply_port = self.grant(pid, Target::Call(call), 0)? as u64;
        }
        let p = &mut self.ports[port];
        p.head = (p.head + 1) % QUEUE_LEN;
        p.count -= 1;
        let waiting = |s: &&mut Option<(usize, ThreadId)>| s.is_some_and(|(at, _)| at == port);
        if let Some((_, sender)) = self.senders.iter_mut().find(waiting).and_then(Option::take) {
            wake(sender);
        }
        Ok(Some(msg))
    }

    /// Starts a synchronous call. Continue with [`Self::send_call`] and [`Self::take_reply`].
    /// Also returns the server's thread, which inherits the caller's priority.
    pub fn begin_call(
        &mut self,
        pid: u64,
        me: ThreadId,
        priority: Priority,
        handle: usize,
    ) -> Result<(CallId, ThreadId), isize> {
        let port = self.port(pid, handle, rights::SEND)?;
        let (_, server) = self.ports[port].owner.ok_or(errno::ENOENT)?;
        let unused = |c: &Call| matches!(c.state, CallState::Unused);
        let id = self.calls.iter().position(unused).ok_or(errno::ENOMEM)?;
        let call = &mut self.calls[id];
        call.state = CallState::Waiting;
        call.caller = Some((me, priority));
        call.server = Some(server);
        Ok((CallId(id), server))
    }

    /// Queues the request. `None`: the queue is full. An error ends the call.
    pub fn send_call(
        &mut self,
        pid: u64,
        me: ThreadId,
        handle: usize,
        call: CallId,
        mut msg: IpcMessage,
        wake: Wake,
    ) -> Result<Option<()>, isize> {
        let port = self
            .port(pid, handle, rights::SEND)
            .inspect_err(|_| self.calls[call.0].state = CallState::Unused)?;
        msg.reply_port = call.0 as u64 + 1;
        msg.sender_pid = pid;
        Ok(self.push(port, me, msg, wake))
    }

    /// Ends a call whose request never got into the queue: its caller stopped waiting for room.
    pub fn cancel_call(&mut self, call: CallId, me: ThreadId) {
        self.calls[call.0].state = CallState::Unused;
        self.calls[call.0].caller = None;
        self.senders[me.slot()] = None;
    }

    /// Takes the answer. `None`: there is none yet. `EIO`: the server will never answer.
    pub fn take_reply(&mut self, call: CallId) -> Result<Option<IpcMessage>, isize> {
        let call = &mut self.calls[call.0];
        let result = match call.state {
            CallState::Waiting | CallState::Unused => return Ok(None),
            CallState::Answered => Ok(Some(call.reply)),
            CallState::Lost => Err(errno::EIO),
        };
        call.state = CallState::Unused;
        result
    }

    /// Answers a call. `handle` is the `reply_port` of the received message.
    pub fn reply(
        &mut self,
        pid: u64,
        handle: usize,
        mut msg: IpcMessage,
        wake: Wake,
    ) -> Result<(), isize> {
        let cap = self.cap(pid, handle)?;
        let Target::Call(call) = self.caps[cap].target else {
            return Err(errno::ENOENT);
        };
        self.caps[cap].pid = 0;
        msg.sender_pid = pid;
        msg.reply_port = 0;
        // A signal or the end of the caller let go of the call: the server keeps what it would
        // have sent (the Terminal keeps typed keys for the next reader).
        let gone = self.calls[call].caller.is_none();
        self.calls[call].reply = msg;
        self.finish_call(call, CallState::Answered, wake);
        if gone { Err(errno::EPIPE) } else { Ok(()) }
    }

    /// Highest priority among threads that wait for an answer from `server`.
    pub fn inherited_priority(&self, server: ThreadId) -> Option<Priority> {
        self.calls
            .iter()
            .filter(|c| matches!(c.state, CallState::Waiting) && c.server == Some(server))
            .filter_map(|c| c.caller.map(|(_, priority)| priority))
            .max()
    }

    /// Publishes a port. A name stays with its process until that process exits.
    ///
    /// With `scope = pid`, only programs started by the process (and by those) find the service,
    /// instead of a public one with the same name.
    pub fn register(
        &mut self,
        pid: u64,
        name: &[u8],
        handle: usize,
        scope: u64,
    ) -> Result<(), isize> {
        let port = self.port(pid, handle, rights::MANAGE)?;
        if name.is_empty() || name.len() > MAX_NAME {
            return Err(errno::EINVAL);
        }
        let slot = match self.service(name, scope) {
            Some(slot) => {
                let holder = self.services[slot].port.and_then(|p| self.ports[p].owner);
                if holder.is_some_and(|(holder, _)| holder != pid) {
                    return Err(errno::EBUSY);
                }
                slot
            }
            None => {
                let unused = |s: &Service| s.port.is_none() && s.scope == 0;
                let ended = |s: &Service| s.port.is_none();
                let mut services = self.services.iter();
                let slot = services.position(unused);
                slot.or_else(|| self.services.iter().position(ended))
                    .ok_or(errno::ENOMEM)?
            }
        };
        let service = &mut self.services[slot];
        service.port = Some(port);
        service.scope = scope;
        service.name[..name.len()].copy_from_slice(name);
        service.name_len = name.len();
        Ok(())
    }

    /// Handle for sending to a named service. Repeated lookups return the same handle. The nearest
    /// of `ancestors` that offers the service comes first. If that one has ended, there is no
    /// service: the public one is not for programs that had their own.
    pub fn lookup(&mut self, pid: u64, ancestors: &[u64], name: &[u8]) -> Result<usize, isize> {
        let mut scopes = ancestors.iter().copied().chain([0]);
        let slot = scopes.find_map(|scope| {
            let ended = |s: &Service| s.port.is_none() && s.scope == scope && s.name() == name;
            let ended = || self.services.iter().position(ended);
            let found = self.service(name, scope);
            if scope == 0 {
                found
            } else {
                found.or_else(ended)
            }
        });
        let slot = slot.ok_or(errno::ENOENT)?;
        let port = self.services[slot].port.ok_or(errno::ENOENT)?;
        let known = self.caps.iter().position(|c| {
            c.pid == pid && c.target == Target::Port(port) && c.rights & rights::SEND != 0
        });
        match known {
            Some(cap) => Ok(self.handle(cap)),
            None => self.grant(pid, Target::Port(port), rights::SEND),
        }
    }

    /// Whether the process offers the service `name` to everybody.
    pub fn offers(&self, pid: u64, name: &[u8]) -> bool {
        let port = self
            .service(name, 0)
            .and_then(|slot| self.services[slot].port);
        let owner = port.and_then(|port| self.ports[port].owner);
        owner.is_some_and(|(owner, _)| owner == pid)
    }

    /// Whether the process offers services to its children, or did until it ended.
    pub fn has_private_services(&self, pid: u64) -> bool {
        pid != 0 && self.services.iter().any(|s| s.scope == pid)
    }

    /// Delivers hardware interrupt `irq` to a port.
    pub fn bind_irq(&mut self, pid: u64, handle: usize, irq: usize) -> Result<(), isize> {
        let port = self.port(pid, handle, rights::RECEIVE)?;
        let line = self.irqs.get_mut(irq).ok_or(errno::EINVAL)?;
        line.port = Some(port);
        line.pending = false;
        Ok(())
    }

    pub fn irq_fired(&mut self, irq: usize, wake: Wake) {
        let line = &mut self.irqs[irq];
        if let Some(port) = line.port {
            line.pending = true;
            self.wake_receiver(port, wake);
        }
    }

    /// Frees everything an exiting process owns. Its callers get an error instead of waiting
    /// forever.
    pub fn release(&mut self, pid: u64, wake: Wake) {
        for port in 0..MAX_PORTS {
            if self.ports[port]
                .owner
                .is_some_and(|(owner, _)| owner == pid)
            {
                self.close_port(port, wake);
            }
        }
        for cap in 0..MAX_CAPS {
            if self.caps[cap].pid == pid {
                self.caps[cap].pid = 0;
                if let Target::Call(call) = self.caps[cap].target {
                    self.finish_call(call, CallState::Lost, wake);
                }
            }
        }
    }

    fn close_port(&mut self, port: usize, wake: Wake) {
        while self.ports[port].count > 0 {
            let p = &mut self.ports[port];
            let msg = p.queue[p.head];
            p.head = (p.head + 1) % QUEUE_LEN;
            p.count -= 1;
            if msg.reply_port != 0 {
                self.finish_call(msg.reply_port as usize - 1, CallState::Lost, wake);
            }
        }
        self.ports[port].owner = None;
        for cap in &mut self.caps {
            if cap.target == Target::Port(port) {
                cap.pid = 0;
            }
        }
        for service in &mut self.services {
            if service.port == Some(port) {
                service.port = None;
            }
        }
        for line in &mut self.irqs {
            if line.port == Some(port) {
                line.port = None;
            }
        }
        // Blocked senders repeat their operation and find the port gone.
        for sender in &mut self.senders {
            if let Some((_, thread)) = sender.take_if(|(at, _)| *at == port) {
                wake(thread);
            }
        }
    }

    fn finish_call(&mut self, call: usize, state: CallState, wake: Wake) {
        self.calls[call].state = state;
        match self.calls[call].caller {
            Some((caller, _)) => wake(caller),
            // The caller was ended: nobody takes the answer.
            None => self.calls[call].state = CallState::Unused,
        }
    }

    /// Forgets a thread that was ended while it waited: its calls and its place among senders.
    pub fn abandon(&mut self, thread: ThreadId) {
        for call in &mut self.calls {
            if call.caller.is_some_and(|(caller, _)| caller == thread) {
                call.caller = None;
                if !matches!(call.state, CallState::Waiting) {
                    call.state = CallState::Unused;
                }
            }
        }
        self.senders[thread.slot()] = None;
    }

    fn push(&mut self, port: usize, me: ThreadId, msg: IpcMessage, wake: Wake) -> Option<()> {
        let p = &mut self.ports[port];
        let full = p.count == p.capacity;
        self.senders[me.slot()] = full.then_some((port, me));
        if full {
            return None;
        }
        p.queue[(p.head + p.count) % QUEUE_LEN] = msg;
        p.count += 1;
        self.wake_receiver(port, wake);
        Some(())
    }

    fn wake_receiver(&mut self, port: usize, wake: Wake) {
        let p = &mut self.ports[port];
        if core::mem::take(&mut p.receiving)
            && let Some((_, receiver)) = p.owner
        {
            wake(receiver);
        }
    }

    fn service(&self, name: &[u8], scope: u64) -> Option<usize> {
        self.services
            .iter()
            .position(|s| s.port.is_some() && s.scope == scope && s.name() == name)
    }

    fn handle(&self, cap: usize) -> usize {
        (self.caps[cap].generation << CAP_INDEX_BITS | cap) + 1
    }

    fn grant(&mut self, pid: u64, target: Target, rights: u32) -> Result<usize, isize> {
        let slot = self.caps.iter().position(|c| c.pid == 0);
        let slot = slot.ok_or(errno::ENOMEM)?;
        self.caps[slot] = Cap {
            pid,
            // Handles must stay positive in 32 bits.
            generation: (self.caps[slot].generation + 1) % (1 << (30 - CAP_INDEX_BITS)),
            target,
            rights,
        };
        Ok(self.handle(slot))
    }

    fn cap(&self, pid: u64, handle: usize) -> Result<usize, isize> {
        let slot = handle.wrapping_sub(1) % MAX_CAPS;
        if self.caps[slot].pid == pid && self.handle(slot) == handle {
            Ok(slot)
        } else {
            Err(errno::ENOENT)
        }
    }

    fn port(&self, pid: u64, handle: usize, needed: u32) -> Result<usize, isize> {
        let cap = &self.caps[self.cap(pid, handle)?];
        match cap.target {
            Target::Port(port) if cap.rights & needed == needed => Ok(port),
            Target::Port(_) => Err(errno::EPERM),
            Target::Call(_) => Err(errno::ENOENT),
        }
    }
}

#[cfg(test)]
mod tests;
