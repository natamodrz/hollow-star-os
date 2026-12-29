use super::*;
use sched_core::Scheduler;

const SERVER: u64 = 1;
const CLIENT: u64 = 2;

struct World {
    ipc: Box<Ipc>,
    server: ThreadId,
    client: ThreadId,
    /// Receiving handle of the server and sending handle of the client.
    port: usize,
    to_server: usize,
    woken: Vec<ThreadId>,
}

fn world(capacity: usize) -> World {
    let mut sched = Scheduler::new();
    let mut thread = || sched.spawn(Priority::NORMAL, None, 0).unwrap();
    let (server, client) = (thread(), thread());
    let mut ipc = Box::new(Ipc::new());
    let port = ipc.create_port(SERVER, server, capacity).unwrap();
    ipc.register(SERVER, b"svc.test", port, 0).unwrap();
    let to_server = ipc.lookup(CLIENT, &[], b"svc.test").unwrap();
    World {
        ipc,
        server,
        client,
        port,
        to_server,
        woken: Vec::new(),
    }
}

impl World {
    fn send(&mut self, tag: u64) -> Result<Option<()>, isize> {
        let wake = &mut |t| self.woken.push(t);
        let msg = IpcMessage::new(tag);
        self.ipc
            .send(CLIENT, self.client, self.to_server, msg, wake)
    }

    fn receive(&mut self) -> Result<Option<IpcMessage>, isize> {
        let wake = &mut |t| self.woken.push(t);
        self.ipc.receive(SERVER, self.port, wake)
    }

    fn call(&mut self) -> CallId {
        let to = self.to_server;
        let (call, server) = self
            .ipc
            .begin_call(CLIENT, self.client, Priority::URGENT, to)
            .unwrap();
        assert_eq!(server, self.server);
        let wake = &mut |t| self.woken.push(t);
        let msg = IpcMessage::new(7);
        let sent = self.ipc.send_call(CLIENT, self.client, to, call, msg, wake);
        assert_eq!(sent, Ok(Some(())));
        call
    }

    fn release(&mut self, pid: u64) {
        self.ipc.release(pid, &mut |t| self.woken.push(t));
    }
}

#[test]
fn messages_arrive_in_order_and_wake_the_receiver() {
    let mut w = world(4);
    assert!(w.receive().unwrap().is_none());
    w.send(10).unwrap().unwrap();
    w.send(11).unwrap().unwrap();
    assert_eq!(w.woken, [w.server]);
    let first = w.receive().unwrap().unwrap();
    assert_eq!((first.tag, first.sender_pid), (10, CLIENT));
    assert_eq!(w.receive().unwrap().unwrap().tag, 11);
}

#[test]
fn full_queue_blocks_the_sender_until_there_is_room() {
    let mut w = world(1);
    w.send(1).unwrap().unwrap();
    assert_eq!(w.send(2), Ok(None));
    assert_eq!(w.send(2), Ok(None));
    w.receive().unwrap().unwrap();
    assert_eq!(w.woken, [w.client]);
    assert_eq!(w.send(2), Ok(Some(())));
}

#[test]
fn call_returns_the_answer_and_lends_priority() {
    let mut w = world(4);
    let call = w.call();
    assert_eq!(w.ipc.inherited_priority(w.server), Some(Priority::URGENT));
    assert!(w.ipc.take_reply(call).unwrap().is_none());

    let request = w.receive().unwrap().unwrap();
    let handle = request.reply_port as usize;
    let answer = IpcMessage::new(8);
    let wake = &mut |t| w.woken.push(t);
    w.ipc.reply(SERVER, handle, answer, wake).unwrap();
    assert_eq!(
        w.ipc.reply(SERVER, handle, answer, wake),
        Err(errno::ENOENT)
    );

    assert_eq!(w.woken, [w.client]);
    assert_eq!(w.ipc.inherited_priority(w.server), None);
    assert_eq!(w.ipc.take_reply(call).unwrap().unwrap().tag, 8);
}

#[test]
fn dying_server_fails_queued_and_received_calls() {
    for received in [false, true] {
        let mut w = world(4);
        let call = w.call();
        if received {
            w.receive().unwrap().unwrap();
        }
        w.release(SERVER);
        assert_eq!(w.woken, [w.client]);
        assert_eq!(w.ipc.take_reply(call).err(), Some(errno::EIO));
        assert_eq!(w.send(1), Err(errno::ENOENT));
        assert_eq!(w.ipc.lookup(CLIENT, &[], b"svc.test"), Err(errno::ENOENT));
    }
}

#[test]
fn dying_server_wakes_blocked_senders() {
    let mut w = world(1);
    w.send(1).unwrap().unwrap();
    assert_eq!(w.send(2), Ok(None));
    w.release(SERVER);
    assert_eq!(w.woken, [w.client]);
    assert_eq!(w.send(2), Err(errno::ENOENT));
}

#[test]
fn rights_are_enforced() {
    let mut w = world(4);
    let wake = &mut |_| ();
    // Clients cannot receive, and handles work only for their process.
    let stolen = w.ipc.receive(CLIENT, w.to_server, wake);
    assert_eq!(stolen.err(), Some(errno::EPERM));
    assert_eq!(
        w.ipc.receive(CLIENT, w.port, wake).err(),
        Some(errno::ENOENT)
    );
    assert_eq!(w.ipc.receive(SERVER, 0, wake).err(), Some(errno::ENOENT));
    // A second process cannot take over a service name.
    let mine = w.ipc.create_port(CLIENT, w.client, 1).unwrap();
    let taken = w.ipc.register(CLIENT, b"svc.test", mine, 0);
    assert_eq!(taken, Err(errno::EBUSY));
    w.release(SERVER);
    assert_eq!(w.ipc.register(CLIENT, b"svc.test", mine, 0), Ok(()));
}

#[test]
fn interrupts_survive_a_full_queue() {
    let mut w = world(1);
    w.ipc.bind_irq(SERVER, w.port, 4).unwrap();
    w.send(1).unwrap().unwrap();
    w.ipc.irq_fired(4, &mut |_| ());
    let msg = w.receive().unwrap().unwrap();
    assert_eq!((msg.tag, msg.flags), (MSG_IRQ_NOTIFY, 4));
    assert_eq!(w.receive().unwrap().unwrap().tag, 1);
}

#[test]
fn msi_irq_lines_deliver_notifications() {
    let mut w = world(2);
    w.ipc.bind_irq(SERVER, w.port, 16).unwrap();
    w.ipc.bind_irq(SERVER, w.port, 23).unwrap();
    assert_eq!(w.ipc.bind_irq(SERVER, w.port, 24), Err(errno::EINVAL));
    w.ipc.irq_fired(16, &mut |_| ());
    w.ipc.irq_fired(23, &mut |_| ());
    let first = w.receive().unwrap().unwrap();
    let second = w.receive().unwrap().unwrap();
    assert_eq!((first.tag, first.flags), (MSG_IRQ_NOTIFY, 16));
    assert_eq!((second.tag, second.flags), (MSG_IRQ_NOTIFY, 23));
}

#[test]
fn nothing_leaks_over_many_process_lifetimes() {
    let mut w = world(4);
    for pid in 10..5000 {
        let port = w.ipc.create_port(pid, w.client, 4).unwrap();
        w.ipc.register(pid, b"svc.short", port, 0).unwrap();
        w.ipc.lookup(pid, &[], b"svc.test").unwrap();
        w.ipc.lookup(CLIENT, &[], b"svc.short").unwrap();
        assert!(i32::try_from(port).is_ok());
        w.release(pid);
    }
}

#[test]
fn scoped_services_are_seen_only_below_their_process() {
    const TERMINAL: u64 = 3;
    const SHELL: u64 = 4;
    let mut w = world(4);
    let private = w.ipc.create_port(TERMINAL, w.client, 1).unwrap();
    let name = b"svc.test";
    w.ipc.register(TERMINAL, name, private, TERMINAL).unwrap();

    let wake = &mut |_| ();
    let msg = IpcMessage::new(5);
    let found = w.ipc.lookup(SHELL, &[TERMINAL, CLIENT], name).unwrap();
    w.ipc.send(SHELL, w.client, found, msg, wake).unwrap();
    let received = w.ipc.receive(TERMINAL, private, wake).unwrap();
    assert_eq!(received.map(|m| m.tag), Some(5));

    // Other programs get the public service, but not the shell once the terminal is gone.
    let public = |w: &mut World, pid, ancestors: &[u64]| {
        let found = w.ipc.lookup(pid, ancestors, name).unwrap();
        w.ipc.send(pid, w.client, found, msg, &mut |_| ()).unwrap();
        let received = w.ipc.receive(SERVER, w.port, &mut |_| ()).unwrap();
        assert_eq!(received.map(|m| m.tag), Some(5));
    };
    public(&mut w, CLIENT, &[]);
    assert!(w.ipc.has_private_services(TERMINAL));
    w.release(TERMINAL);
    assert!(w.ipc.has_private_services(TERMINAL));
    let gone = w.ipc.lookup(SHELL, &[TERMINAL], name);
    assert_eq!(gone, Err(errno::ENOENT));
    public(&mut w, CLIENT, &[]);

    // Places of ended services do not run out.
    for pid in 10..10 + 2 * MAX_SERVICES as u64 {
        let port = w.ipc.create_port(pid, w.client, 1).unwrap();
        w.ipc.register(pid, name, port, pid).unwrap();
        w.ipc.lookup(SHELL, &[pid], name).unwrap();
        w.release(pid);
        assert_eq!(w.ipc.lookup(SHELL, &[pid], name), Err(errno::ENOENT));
    }
    public(&mut w, CLIENT, &[]);
}
