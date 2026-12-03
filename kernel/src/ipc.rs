//! Blocking IPC on top of `ipc-core`.

use delta_abi::IpcMessage;
use ipc_core::Ipc;

use crate::proc::Current;
use crate::sync::IrqSpinLock;
use crate::{board, proc, sched};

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

pub fn receive(me: Current, port: usize) -> Result<IpcMessage, isize> {
    blocking(|ipc| ipc.receive(me.pid, port, &mut sched::wake))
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
    blocking(|ipc| ipc.send_call(me.pid, me.thread, port, call, msg, &mut sched::wake))?;
    blocking(|ipc| ipc.take_reply(call))
}

pub fn reply(me: Current, port: usize, msg: IpcMessage) -> Result<(), isize> {
    {
        let mut ipc = IPC.lock();
        ipc.reply(me.pid, port, msg, &mut sched::wake)?;
        // Keep only the priority of callers that still wait.
        sched::restore_priority(me.thread);
        if let Some(priority) = ipc.inherited_priority(me.thread) {
            sched::boost_priority(me.thread, priority);
        }
    }
    sched::preempt();
    Ok(())
}

pub fn register(me: Current, name: &[u8], port: usize) -> Result<(), isize> {
    IPC.lock().register(me.pid, name, port)
}

pub fn lookup(me: Current, name: &[u8]) -> Result<usize, isize> {
    IPC.lock().lookup(me.pid, name)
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
    let device = proc::serial(me.pid)?;
    if usize::from(device.irq) == irq {
        Ok(device.irq)
    } else {
        Err(delta_abi::errno::EPERM)
    }
}

/// Called from the interrupt handler.
pub fn irq_fired(irq: u8) {
    IPC.lock().irq_fired(irq.into(), &mut sched::wake);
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
        sched::block();
    }
}
