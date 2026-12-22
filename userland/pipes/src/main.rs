//! Pipes between programs in C (`svc.pipe`). Each pipe keeps up to 4 KiB. Readers of an empty
//! pipe and writers of a full one get their answer later, when there is something to do.

#![no_std]
#![no_main]

use libdelta::delta_abi::{
    IPC_MAX_DATA, IpcMessage, MSG_PIPE_CLOSE, MSG_PIPE_CREATE, MSG_PIPE_READ, MSG_PIPE_SHARE,
    MSG_PIPE_WRITE, SVC_PIPE, errno,
};
use libdelta::{port_create, port_recv, port_reply, println, service_register};

const MOST: usize = 32;
const SIZE: usize = 4096;
const WAITING: usize = 8;
const EPIPE: isize = -32;
const EBADF: isize = -9;

struct Pipe {
    bytes: [u8; SIZE],
    start: usize,
    len: usize,
    /// Open ends.
    readers: u32,
    writers: u32,
    waiting: [Option<IpcMessage>; WAITING],
}

impl Pipe {
    const EMPTY: Self = Self {
        bytes: [0; SIZE],
        start: 0,
        len: 0,
        readers: 0,
        writers: 0,
        waiting: [None; WAITING],
    };

    fn used(&self) -> bool {
        self.readers > 0 || self.writers > 0
    }

    /// The answer to a request, or `None` if it must wait.
    fn answer(&mut self, request: &IpcMessage) -> Option<IpcMessage> {
        let mut reply = IpcMessage::new(request.tag);
        let status: isize = match request.tag {
            MSG_PIPE_WRITE if self.readers == 0 => EPIPE,
            MSG_PIPE_WRITE => {
                let data = &request.data[..(request.len as usize).min(IPC_MAX_DATA)];
                if SIZE - self.len < data.len() {
                    return None;
                }
                for byte in data {
                    self.bytes[(self.start + self.len) % SIZE] = *byte;
                    self.len += 1;
                }
                data.len() as isize
            }
            MSG_PIPE_READ if self.len == 0 && self.writers > 0 => return None,
            MSG_PIPE_READ => {
                // The reader may want fewer bytes, in `data[0]`.
                let most = match request.len {
                    0 => IPC_MAX_DATA,
                    _ => usize::from(request.data[0]).clamp(1, IPC_MAX_DATA),
                };
                let count = self.len.min(most);
                for place in &mut reply.data[..count] {
                    *place = self.bytes[self.start];
                    self.start = (self.start + 1) % SIZE;
                }
                self.len -= count;
                reply.len = count as u32;
                count as isize
            }
            _ => errno::EINVAL,
        };
        reply.flags = status as i32 as u32;
        Some(reply)
    }

    /// Answers a request if that is possible now. A reader that is gone takes nothing out.
    fn try_answer(&mut self, request: &IpcMessage) -> bool {
        let before = (self.start, self.len);
        let Some(reply) = self.answer(request) else {
            return false;
        };
        if port_reply(request, &reply).is_err() && request.tag == MSG_PIPE_READ {
            (self.start, self.len) = before;
        }
        true
    }

    /// Answers those that waited, as far as possible now.
    fn serve(&mut self) {
        loop {
            let mut served = false;
            for place in 0..WAITING {
                let Some(request) = self.waiting[place] else {
                    continue;
                };
                if self.try_answer(&request) {
                    self.waiting[place] = None;
                    served = true;
                }
            }
            if !served {
                return;
            }
        }
    }
}

/// All pipes. Too large for the stack.
struct Pipes(core::cell::UnsafeCell<[Pipe; MOST]>);

// SAFETY: this program has one thread.
unsafe impl Sync for Pipes {}

static PIPES: Pipes = Pipes(core::cell::UnsafeCell::new([const { Pipe::EMPTY }; MOST]));

#[unsafe(no_mangle)]
fn delta_main() -> usize {
    let Ok(port) = port_create(16) else {
        return 1;
    };
    if service_register(SVC_PIPE, port).is_err() {
        println!("[pipes] svc.pipe is taken");
        return 1;
    }
    // SAFETY: this program has one thread, and this is the only reference.
    let pipes = unsafe { &mut *PIPES.0.get() };
    loop {
        let Ok(request) = port_recv(port) else {
            continue;
        };
        let reply = handle(pipes, &request);
        if let Some(status) = reply {
            let mut reply = IpcMessage::new(request.tag);
            reply.flags = status as i32 as u32;
            let _ = port_reply(&request, &reply);
        }
    }
}

/// A status to answer with now, or `None` if the pipe answers itself.
fn handle(pipes: &mut [Pipe; MOST], request: &IpcMessage) -> Option<isize> {
    if request.tag == MSG_PIPE_CREATE {
        let Some(id) = pipes.iter().position(|p| !p.used()) else {
            return Some(-24);
        };
        pipes[id] = Pipe::EMPTY;
        (pipes[id].readers, pipes[id].writers) = (1, 1);
        return Some(id as isize);
    }
    let Some(pipe) = pipes.get_mut(request.flags as usize).filter(|p| p.used()) else {
        return Some(EBADF);
    };
    let writing = request.data[0] != 0;
    match request.tag {
        MSG_PIPE_SHARE | MSG_PIPE_CLOSE => {
            let ends = if writing {
                &mut pipe.writers
            } else {
                &mut pipe.readers
            };
            if request.tag == MSG_PIPE_SHARE {
                *ends += 1;
            } else {
                *ends = ends.saturating_sub(1);
            }
            // Readers see the end, writers see that nobody reads.
            pipe.serve();
            if pipe.readers == 0 {
                for waiting in pipe.waiting.iter_mut() {
                    if let Some(request) = waiting.take() {
                        let mut reply = IpcMessage::new(request.tag);
                        reply.flags = EPIPE as i32 as u32;
                        let _ = port_reply(&request, &reply);
                    }
                }
            }
            Some(0)
        }
        MSG_PIPE_READ | MSG_PIPE_WRITE => {
            if pipe.try_answer(request) {
                pipe.serve();
                return None;
            }
            match pipe.waiting.iter_mut().find(|w| w.is_none()) {
                Some(free) => *free = Some(*request),
                None => return Some(errno::EAGAIN),
            }
            None
        }
        _ => Some(errno::EINVAL),
    }
}
