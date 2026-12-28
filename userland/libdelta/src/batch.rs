//! Many small changes, sent to the file server together.

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicUsize, Ordering};

use delta_abi::{
    BATCH_HEAD, BATCH_MAKE_DIR, BATCH_REMOVE, BATCH_WRITE, MSG_VFS_BATCH, MSG_VFS_WRITE_AT, errno,
};

use crate::fs::{PART, request_part};
use crate::{Result, Shm, thread_create, thread_exit, thread_join, yield_now};

const MEMORY: usize = PART + 4096;

/// Many small changes, sent to the file server together: much faster than one by one. They are done
/// in their order, at the latest in [`Batch::finish`]. After an error, some may be done.
///
/// The server works while the program goes on. So an error may belong to an earlier call.
pub struct Batch {
    request: Request,
    /// Sends one request while the next one is filled. `None` if there is no memory for it.
    helper: Option<Helper>,
}

/// What the server gets.
struct Request {
    memory: Shm,
    len: usize,
    /// The first path, which tells the partition.
    first: ([u8; 255], usize),
    /// [`MSG_VFS_BATCH`], or [`MSG_VFS_WRITE_AT`] with the place in the file.
    tag: u64,
    offset: u64,
}

impl Request {
    fn new() -> Result<Self> {
        Ok(Self {
            memory: Shm::new(MEMORY)?,
            len: 0,
            first: ([0; 255], 0),
            tag: MSG_VFS_BATCH,
            offset: 0,
        })
    }

    fn set_path(&mut self, path: &str) -> Result<()> {
        let to = self.first.0.get_mut(..path.len()).ok_or(errno::EINVAL)?;
        to.copy_from_slice(path.as_bytes());
        self.first.1 = path.len();
        Ok(())
    }

    fn send(&mut self) -> Result<()> {
        let path = core::str::from_utf8(&self.first.0[..self.first.1]);
        let path = path.map_err(|_| errno::EINVAL)?;
        let len = core::mem::take(&mut self.len);
        let offset = match self.tag {
            MSG_VFS_BATCH => len as u64,
            _ => self.offset,
        };
        request_part(self.tag, path, offset, &self.memory, len)
    }
}

/// A thread for each request. Starting one costs little compared to what a request does.
struct Helper {
    /// Its stack.
    stack: Shm,
    /// Belongs to the thread while there is one.
    request: Shared,
    /// Number of the thread that nobody has waited for yet, or 0.
    thread: usize,
}

const STACK: usize = 64 * 1024;

/// In shared memory of its own, as the thread needs a place that does not move with [`Batch`].
struct Shared(Shm);

struct Slot {
    request: UnsafeCell<Option<Request>>,
    /// The error of the last request as a positive number, or 0.
    error: AtomicUsize,
}

impl Shared {
    fn new() -> Result<Self> {
        let memory = Shm::new(size_of::<Slot>())?;
        const { assert!(align_of::<Slot>() <= 4096) };
        let slot = Slot {
            request: UnsafeCell::new(None),
            error: AtomicUsize::new(0),
        };
        // SAFETY: new memory of the right size at the beginning of a page, which nobody else uses.
        unsafe { memory.as_ptr().cast_mut().cast::<Slot>().write(slot) };
        Ok(Self(memory))
    }

    fn slot(&self) -> &Slot {
        // SAFETY: `new` has put it there, and it stays until `drop`.
        unsafe { &*self.0.as_ptr().cast::<Slot>() }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: `Helper::drop` runs before this and has waited for the thread.
        unsafe { self.0.as_ptr().cast_mut().cast::<Slot>().drop_in_place() };
    }
}

extern "C" fn help(slot: usize) -> ! {
    // SAFETY: `Helper::start` gives the address of its slot and waits for this thread before it
    // touches the request or drops the slot.
    let slot = unsafe { &*(slot as *const Slot) };
    // SAFETY: as above.
    if let Some(request) = unsafe { &mut *slot.request.get() }
        && let Err(error) = request.send()
    {
        slot.error.store(error.unsigned_abs(), Ordering::Release);
    }
    thread_exit(0)
}

impl Helper {
    fn new() -> Result<Self> {
        let request = Shared::new()?;
        let second = Request::new()?;
        // SAFETY: there is no thread yet.
        unsafe { *request.slot().request.get() = Some(second) };
        Ok(Self {
            stack: Shm::new(STACK)?,
            request,
            thread: 0,
        })
    }

    /// Waits for the last request and returns its error.
    fn wait(&mut self) -> Result<()> {
        let thread = core::mem::take(&mut self.thread);
        if thread != 0 {
            // A signal may interrupt it.
            while thread_join(thread) == Err(errno::EINTR) {
                yield_now();
            }
        }
        match self.request.slot().error.swap(0, Ordering::Acquire) {
            0 => Ok(()),
            error => Err(-(error as isize)),
        }
    }

    /// Sends `request`, which gets the memory of the one before. The last one is done.
    fn start(&mut self, request: &mut Request) -> Result<()> {
        let slot = self.request.slot();
        // SAFETY: `wait` was called, so no thread uses it.
        let second = unsafe { &mut *slot.request.get() }.as_mut();
        let second = second.ok_or(errno::EINVAL)?;
        core::mem::swap(second, request);
        let top = self.stack.as_ptr() as usize + STACK;
        // SAFETY: the stack belongs to this thread alone, as the last one has ended, and `help`
        // ends with `thread_exit`. The memory stays until `drop`, which waits for the thread.
        match unsafe { thread_create(help, top, &raw const *slot as usize) } {
            Ok(thread) => self.thread = thread,
            // There are too many threads.
            Err(_) => return second.send(),
        }
        Ok(())
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.wait();
    }
}

impl Batch {
    pub fn new() -> Result<Self> {
        Ok(Self {
            request: Request::new()?,
            helper: Helper::new().ok(),
        })
    }

    /// Creates or replaces a file. `data` is at most [`PART`] long.
    pub fn write(&mut self, path: &str, data: &[u8]) -> Result<()> {
        self.add(BATCH_WRITE, path, data)
    }

    /// Writes at most [`PART`] bytes inside a file, as [`crate::fs::write_part`]. The file must be
    /// there already: [`Batch::finish`] comes before creating it.
    pub fn write_part(&mut self, path: &str, offset: u64, data: &[u8]) -> Result<()> {
        self.send()?;
        let place = self.request.memory.get_mut(..data.len());
        place.ok_or(errno::EINVAL)?.copy_from_slice(data);
        self.request.set_path(path)?;
        self.request.len = data.len();
        self.request.tag = MSG_VFS_WRITE_AT;
        self.request.offset = offset;
        self.send()
    }

    /// Creates a folder unless it exists.
    pub fn make_dir(&mut self, path: &str) -> Result<()> {
        self.add(BATCH_MAKE_DIR, path, &[])
    }

    /// Removes a file or an empty folder, if it is there.
    pub fn remove(&mut self, path: &str) -> Result<()> {
        self.add(BATCH_REMOVE, path, &[])
    }

    fn add(&mut self, kind: u32, path: &str, data: &[u8]) -> Result<()> {
        let partition = |path: &[u8]| {
            let end = path.iter().skip(1).position(|b| *b == b'/');
            end.map_or(path.len(), |end| end + 1)
        };
        let bytes = BATCH_HEAD + path.len() + data.len();
        let first = &self.request.first;
        let first = &first.0[..first.1];
        let other = first[..partition(first)] != path.as_bytes()[..partition(path.as_bytes())];
        if self.request.len > 0 && (other || self.request.len + bytes > MEMORY) {
            self.send()?;
        }
        let request = &mut self.request;
        if request.len + bytes > MEMORY {
            return Err(errno::EINVAL);
        }
        if request.len == 0 {
            request.set_path(path)?;
            request.tag = MSG_VFS_BATCH;
        }
        let place = &mut request.memory[request.len..request.len + bytes];
        let numbers = [kind, path.len() as u32, data.len() as u32];
        let (head, rest) = place.split_at_mut(BATCH_HEAD);
        for (to, number) in head.chunks_mut(4).zip(numbers) {
            to.copy_from_slice(&number.to_le_bytes());
        }
        rest[..path.len()].copy_from_slice(path.as_bytes());
        rest[path.len()..].copy_from_slice(data);
        request.len += bytes;
        Ok(())
    }

    /// Lets the server do what is there, after it has done the last request.
    fn send(&mut self) -> Result<()> {
        if self.request.len == 0 {
            return Ok(());
        }
        let Some(helper) = &mut self.helper else {
            return self.request.send();
        };
        if let Err(error) = helper.wait() {
            self.request.len = 0;
            return Err(error);
        }
        helper.start(&mut self.request)
    }

    /// Does what is left, and waits until it is done. More can follow.
    pub fn finish(&mut self) -> Result<()> {
        let last = self.helper.as_mut().map_or(Ok(()), Helper::wait);
        if last.is_err() || self.request.len == 0 {
            self.request.len = 0;
            return last;
        }
        self.request.send()
    }
}
