//! Blocking IPC on top of `ipc-core`.

use delta_abi::{IpcMessage, SVC_GUARDIAN, SVC_UART, errno};
use ipc_core::Ipc;

use crate::proc::Current;
use crate::sync::IrqSpinLock;
use crate::{board, irq, proc, sched};

static IPC: IrqSpinLock<Ipc> = IrqSpinLock::new(Ipc::new());

pub fn create_port(me: Current, capacity: usize) -> Result<usize, isize> {
    IPC.lock().create_port(me.pid, me.thread, capacity)
}

pub fn port_owner(me: Current, port: usize) -> Result<u64, isize> {
    IPC.lock().port_owner(me.pid, port)
}

pub fn send(me: Current, port: usize, msg: IpcMessage) -> Result<(), isize> {
    blocking(|ipc| ipc.send(me.pid, me.thread, port, msg, &mut sched::wake))
}

/// Like [`send`], but `EAGAIN` if the port has no room now.
pub fn try_send(me: Current, port: usize, msg: IpcMessage) -> Result<(), isize> {
    let mut ipc = IPC.lock();
    let sent = ipc.send(me.pid, me.thread, port, msg, &mut sched::wake)?;
    sent.ok_or_else(|| {
        ipc.abandon(me.thread);
        errno::EAGAIN
    })
}

/// Waits for a message, but at most `timeout_ms` unless that is `0`.
pub fn receive(me: Current, port: usize, timeout_ms: usize) -> Result<IpcMessage, isize> {
    let next = |ipc: &mut Ipc| ipc.receive(me.pid, port, &mut sched::wake);
    if timeout_ms == 0 {
        return blocking(next);
    }
    // The current tick has already begun.
    let ticks = (timeout_ms as u64 * u64::from(irq::TIMER_HZ)).div_ceil(1000) + 1;
    let deadline = irq::timer_ticks() + ticks;
    loop {
        if let Some(msg) = next(&mut IPC.lock())? {
            return Ok(msg);
        }
        if irq::timer_ticks() >= deadline {
            return Err(errno::EAGAIN);
        }
        if sched::doomed() || crate::signal::interrupted_timed() {
            return Err(errno::EINTR);
        }
        sched::block_until(deadline);
    }
}

/// Sends a request and waits for the answer. Meanwhile the server has at least our priority.
pub fn call(me: Current, port: usize, msg: IpcMessage) -> Result<IpcMessage, isize> {
    let priority = sched::priority(me.thread);
    let call = {
        let mut ipc = IPC.lock();
        let (call, server) = ipc.begin_call(me.pid, me.thread, priority, port)?;
        sched::boost_priority(server, priority);
        call
    };
    let sent = blocking(|ipc| ipc.send_call(me.pid, me.thread, port, call, msg, &mut sched::wake));
    if let Err(code) = sent {
        // Other errors have ended the call already.
        if code == errno::EINTR {
            IPC.lock().cancel_call(call, me.thread);
        }
        return Err(code);
    }
    let answer = blocking(|ipc| ipc.take_reply(call));
    if matches!(answer, Err(errno::EINTR)) {
        // A signal came: the answer, when it comes, goes away.
        IPC.lock().abandon(me.thread);
    }
    answer
}

/// `EPIPE` when the caller no longer waits (a signal or its end let go of the call).
pub fn reply(me: Current, port: usize, msg: IpcMessage) -> Result<(), isize> {
    let result = {
        let mut ipc = IPC.lock();
        let result = ipc.reply(me.pid, port, msg, &mut sched::wake);
        if matches!(result, Ok(()) | Err(errno::EPIPE)) {
            // Keep only the priority of callers that still wait.
            sched::restore_priority(me.thread);
            if let Some(priority) = ipc.inherited_priority(me.thread) {
                sched::boost_priority(me.thread, priority);
            }
        }
        result
    };
    sched::preempt();
    result
}

/// Publishes a port, either for everybody or only `for_children` of the caller. Only programs of the
/// system offer everybody a service of the system (`svc.*`), and nobody has a Guardian of its own.
pub fn register(me: Current, name: &[u8], port: usize, for_children: bool) -> Result<(), isize> {
    let false_service = match for_children {
        true => name == SVC_GUARDIAN.as_bytes(),
        false => name.starts_with(b"svc.") && proc::user(me, 0) != Ok(0),
    };
    if false_service {
        return Err(errno::EPERM);
    }
    let scope = if for_children { me.pid } else { 0 };
    IPC.lock().register(me.pid, name, port, scope)
}

pub fn lookup(me: Current, name: &[u8]) -> Result<usize, isize> {
    // What a program writes and reads belongs to the terminal in which it was started.
    let ancestors = proc::ancestors(me.pid, name != SVC_UART.as_bytes());
    IPC.lock().lookup(me.pid, &ancestors, name)
}

/// Whether the process offers the public service `name`.
pub fn offers(pid: u64, name: &[u8]) -> bool {
    IPC.lock().offers(pid, name)
}

/// Whether the process offers services to its children, or did until it ended.
pub fn has_private_services(pid: u64) -> bool {
    IPC.lock().has_private_services(pid)
}

/// Delivers the IRQ of the caller's device to `port`.
pub fn bind_irq(me: Current, port: usize, irq: usize) -> Result<(), isize> {
    let irq = own_irq(me, irq)?;
    IPC.lock().bind_irq(me.pid, port, irq.into())?;
    board::enable_irq(irq);
    Ok(())
}

/// Allows the next interrupt after the driver handled one.
pub fn ack_irq(me: Current, irq: usize) -> Result<(), isize> {
    board::enable_irq(own_irq(me, irq)?);
    Ok(())
}

fn own_irq(me: Current, irq: usize) -> Result<u8, isize> {
    let devices = proc::devices(me.pid);
    let mut own = devices.iter().map(|d| d.irq);
    // 0 is the timer. Devices without a line report 0 or 255.
    own.find(|own| usize::from(*own) == irq && (1..16).contains(&irq))
        .ok_or(errno::EPERM)
}

/// Called from the interrupt handler.
pub fn irq_fired(irq: u8) {
    IPC.lock().irq_fired(irq.into(), &mut sched::wake);
}

/// Forgets the calls of a thread that was ended while it waited.
pub fn abandon(thread: crate::sched::ThreadId) {
    IPC.lock().abandon(thread);
}

/// Frees everything an exiting process owns.
pub fn release(pid: u64) {
    IPC.lock().release(pid, &mut sched::wake);
}

/// Repeats `operation` until it finishes, sleeping in between.
fn blocking<R>(
    mut operation: impl FnMut(&mut Ipc) -> Result<Option<R>, isize>,
) -> Result<R, isize> {
    loop {
        if let Some(result) = operation(&mut IPC.lock())? {
            return Ok(result);
        }
        if sched::doomed() || crate::signal::interrupted() {
            return Err(errno::EINTR);
        }
        sched::block();
    }
}
