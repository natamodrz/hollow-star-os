//! The parts of `libdelta-posix` that this server uses: sockets, descriptors and memory.

use alloc::ffi::CString;
use alloc::vec::Vec;
use core::alloc::{GlobalAlloc, Layout};
use core::ffi::{CStr, c_char, c_int, c_ulong, c_void};
use core::ptr::null_mut;

use libdelta::delta_abi::FOREIGN_PREFIX;

// The library with the functions below.
extern crate libdelta_posix;

pub const POLLIN: i16 = 1;
pub const POLLOUT: i16 = 4;
const AF_UNIX: c_int = 1;
const SOCK_STREAM: c_int = 1;
const SOL_SOCKET: c_int = 1;
const SCM_RIGHTS: c_int = 1;
const DONTWAIT: c_int = 0x40;
const NOSIGNAL: c_int = 0x4000;
const F_SETFD: c_int = 2;
const FD_CLOEXEC: c_int = 1;
const F_GETFL: c_int = 3;
const F_SETFL: c_int = 4;
const O_NONBLOCK: c_int = 0o4000;
const F_GET_SEALS: c_int = 1034;
const PROT_READ: c_int = 1;
const MAP_SHARED: c_int = 1;
/// Most descriptors in one message.
const PASS: usize = 28;
const EAGAIN: c_int = 11;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pollfd {
    pub fd: c_int,
    pub events: i16,
    pub revents: i16,
}

#[repr(C)]
struct Iovec {
    base: *mut c_void,
    len: usize,
}

#[repr(C)]
struct Msghdr {
    name: *mut c_void,
    name_len: u32,
    iov: *mut Iovec,
    iov_len: c_int,
    control: *mut c_void,
    control_len: u32,
    flags: c_int,
}

/// `struct cmsghdr` with room for descriptors.
#[repr(C, align(8))]
struct Control {
    len: u32,
    level: c_int,
    kind: c_int,
    /// On 64-bit computers the descriptors begin at a multiple of 8.
    #[cfg(target_pointer_width = "64")]
    gap: u32,
    fds: [c_int; PASS],
}

const CONTROL_HEAD: usize = core::mem::offset_of!(Control, fds);

impl Control {
    fn new() -> Self {
        Self {
            len: 0,
            level: SOL_SOCKET,
            kind: SCM_RIGHTS,
            #[cfg(target_pointer_width = "64")]
            gap: 0,
            fds: [0; PASS],
        }
    }
}

unsafe extern "C" {
    fn socket(domain: c_int, kind: c_int, protocol: c_int) -> c_int;
    fn bind(fd: c_int, address: *const c_void, length: u32) -> c_int;
    fn listen(fd: c_int, backlog: c_int) -> c_int;
    fn accept(fd: c_int, address: *mut c_void, length: *mut u32) -> c_int;
    fn poll(fds: *mut Pollfd, count: usize, timeout_ms: c_int) -> c_int;
    fn sendmsg(fd: c_int, message: *const Msghdr, flags: c_int) -> isize;
    fn recvmsg(fd: c_int, message: *mut Msghdr, flags: c_int) -> isize;
    fn read(fd: c_int, out: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, data: *const c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
    fn getsockopt(
        fd: c_int,
        level: c_int,
        name: c_int,
        value: *mut c_void,
        length: *mut u32,
    ) -> c_int;
    fn pipe(fds: *mut c_int) -> c_int;
    fn socketpair(domain: c_int, kind: c_int, protocol: c_int, fds: *mut c_int) -> c_int;
    fn setenv(name: *const c_char, value: *const c_char, replace: c_int) -> c_int;
    fn unsetenv(name: *const c_char) -> c_int;
    fn posix_spawn(
        pid: *mut c_int,
        path: *const c_char,
        actions: *const c_void,
        attributes: *const c_void,
        arguments: *const *const c_char,
        environment: *const *const c_char,
    ) -> c_int;
    fn kill(pid: c_int, signal: c_int) -> c_int;
    fn signal(number: c_int, handler: usize) -> usize;
    fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
    static environ: *const *const c_char;
    fn lseek(fd: c_int, offset: i64, whence: c_int) -> i64;
    fn fcntl(fd: c_int, command: c_int, arg: c_int) -> c_int;
    fn memfd_create(name: *const c_char, flags: u32) -> c_int;
    fn mmap(
        address: *mut c_void,
        length: usize,
        protection: c_int,
        flags: c_int,
        fd: c_int,
        offset: i64,
    ) -> *mut c_void;
    fn munmap(address: *mut c_void, length: usize) -> c_int;
    fn malloc(size: usize) -> *mut c_void;
    fn realloc(data: *mut c_void, size: usize) -> *mut c_void;
    fn free(data: *mut c_void);
    fn pthread_create(
        thread: *mut c_ulong,
        attributes: *const c_void,
        start: extern "C" fn(*mut c_void) -> *mut c_void,
        argument: *mut c_void,
    ) -> c_int;
    static errno: c_int;
}

struct Heap;

/// What `malloc` aligns to on both architectures.
const ALIGN: usize = 8;

// SAFETY: `malloc` and the others keep the promises of an allocator for layouts up to `ALIGN`, and
// others get nothing.
unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.align() > ALIGN {
            return null_mut();
        }
        // SAFETY: any size is allowed.
        unsafe { malloc(layout.size()).cast() }
    }

    unsafe fn dealloc(&self, data: *mut u8, _: Layout) {
        // SAFETY: `data` comes from `alloc` or `realloc`.
        unsafe { free(data.cast()) }
    }

    unsafe fn realloc(&self, data: *mut u8, _: Layout, size: usize) -> *mut u8 {
        // SAFETY: as above.
        unsafe { realloc(data.cast(), size).cast() }
    }
}

#[global_allocator]
static HEAP: Heap = Heap;

/// A descriptor that is closed when nobody has it any more.
pub struct Owned(c_int);

impl Owned {
    pub fn number(&self) -> c_int {
        self.0
    }

    fn some(fd: c_int) -> Option<Self> {
        (fd >= 0).then(|| Self::private(fd))
    }

    /// Programs that this one starts do not get the descriptor.
    fn private(fd: c_int) -> Self {
        let this = Self(fd);
        this.pass_on(false);
        this
    }

    /// Writing returns at once when there is no room.
    pub fn never_wait(&self) {
        // SAFETY: no memory is passed.
        unsafe { fcntl(self.0, F_SETFL, fcntl(self.0, F_GETFL, 0) | O_NONBLOCK) };
    }

    fn pass_on(&self, on: bool) {
        // SAFETY: no memory is passed.
        unsafe { fcntl(self.0, F_SETFD, if on { 0 } else { FD_CLOEXEC }) };
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the descriptor belongs to this value.
        unsafe { close(self.0) };
    }
}

/// A socket that listens with the name `path`.
pub fn listen_at(path: &str) -> Option<Owned> {
    let mut address = [0u8; 110];
    address[..2].copy_from_slice(&(AF_UNIX as u16).to_ne_bytes());
    address
        .get_mut(2..2 + path.len())?
        .copy_from_slice(path.as_bytes());
    // SAFETY: no memory is passed.
    let fd = Owned::some(unsafe { socket(AF_UNIX, SOCK_STREAM, 0) })?;
    let length = path.len() as u32 + 3;
    // SAFETY: `address` is a `sockaddr_un` with a zero after the path.
    let bound = unsafe { bind(fd.0, address.as_ptr().cast(), length) } == 0;
    // SAFETY: no memory is passed.
    (bound && unsafe { listen(fd.0, 8) } == 0).then_some(fd)
}

pub fn accept_one(fd: &Owned) -> Option<Owned> {
    // SAFETY: the address of the other end is not asked for.
    Owned::some(unsafe { accept(fd.0, null_mut(), null_mut()) })
}

/// The process at the other end of a socket.
pub fn peer(fd: &Owned) -> Option<u32> {
    const SOL_SOCKET: c_int = 1;
    const SO_PEERCRED: c_int = 17;
    // Process, user and group.
    let mut about = [0u32; 3];
    let mut length = size_of_val(&about) as u32;
    // SAFETY: `about` is writable and as long as `length` says.
    let code = unsafe {
        let about = about.as_mut_ptr().cast();
        getsockopt(fd.0, SOL_SOCKET, SO_PEERCRED, about, &mut length)
    };
    (code == 0).then_some(about[0])
}

/// Whether `lin-compat` (`/system/bin/linux`) runs in this process, so a program made for Linux.
pub fn is_linux(process: u32) -> bool {
    let status = libdelta::process_status(process as usize, &mut []);
    status.is_ok_and(|(status, _)| {
        // An older `linux` does not tell what it runs.
        let name = status.name.get(..status.name_len.into()).unwrap_or(&[]);
        name == b"linux" || name.starts_with(FOREIGN_PREFIX.as_bytes())
    })
}

/// Waits until one of `fds` is ready.
pub fn wait(fds: &mut [Pollfd], ms: i32) {
    // SAFETY: the slice is valid for its length.
    unsafe { poll(fds.as_mut_ptr(), fds.len(), ms) };
}

pub enum Io {
    Done(usize),
    /// Nothing is possible now.
    Later,
    /// The other end is gone.
    End,
}

fn result(count: isize) -> Io {
    match count {
        1.. => Io::Done(count as usize),
        0 => Io::End,
        // SAFETY: the second thread sets it only when its pipe is broken.
        _ if unsafe { errno } == EAGAIN => Io::Later,
        _ => Io::End,
    }
}

pub fn send(fd: &Owned, data: &[u8], pass: Option<c_int>) -> Io {
    let mut part = Iovec {
        base: data.as_ptr().cast_mut().cast(),
        len: data.len(),
    };
    let mut control = Control::new();
    let mut length = 0;
    if let Some(pass) = pass {
        control.fds[0] = pass;
        control.len = (CONTROL_HEAD + size_of::<c_int>()) as u32;
        length = control.len.next_multiple_of(size_of::<usize>() as u32);
    }
    let message = Msghdr {
        name: null_mut(),
        name_len: 0,
        iov: &mut part,
        iov_len: 1,
        control: (&raw mut control).cast(),
        control_len: length,
        flags: 0,
    };
    // SAFETY: all parts live until the call returns; `sendmsg` only reads them.
    result(unsafe { sendmsg(fd.0, &message, DONTWAIT | NOSIGNAL) })
}

/// Appends what has arrived, and the descriptors that came with it.
pub fn receive(fd: &Owned, data: &mut Vec<u8>, fds: &mut Vec<Owned>) -> Io {
    let mut buffer = [0u8; 4096];
    let mut part = Iovec {
        base: buffer.as_mut_ptr().cast(),
        len: buffer.len(),
    };
    let mut control = Control::new();
    let mut message = Msghdr {
        name: null_mut(),
        name_len: 0,
        iov: &mut part,
        iov_len: 1,
        control: (&raw mut control).cast(),
        control_len: size_of::<Control>() as u32,
        flags: 0,
    };
    // SAFETY: all parts are writable and live until the call returns.
    let result = result(unsafe { recvmsg(fd.0, &mut message, DONTWAIT) });
    if let Io::Done(count) = result {
        data.extend_from_slice(&buffer[..count.min(buffer.len())]);
        if message.control_len as usize >= CONTROL_HEAD {
            let bytes = (control.len as usize).saturating_sub(CONTROL_HEAD);
            let count = (bytes / size_of::<c_int>()).min(PASS);
            fds.extend(control.fds[..count].iter().map(|fd| Owned::private(*fd)));
        }
    }
    result
}

/// Both ends of a new pipe: to read and to write.
pub fn new_pipe() -> Option<(Owned, Owned)> {
    let mut fds = [-1; 2];
    // SAFETY: there is room for two descriptors.
    (unsafe { pipe(fds.as_mut_ptr()) } == 0)
        .then(|| (Owned::private(fds[0]), Owned::private(fds[1])))
}

/// Two sockets that are connected with each other.
pub fn new_pair() -> Option<(Owned, Owned)> {
    let mut fds = [-1; 2];
    // SAFETY: there is room for two descriptors.
    (unsafe { socketpair(AF_UNIX, SOCK_STREAM, 0, fds.as_mut_ptr()) } == 0)
        .then(|| (Owned::private(fds[0]), Owned::private(fds[1])))
}

/// Starts a program and returns its number. Some arguments are followed by the number of a
/// descriptor, which the program gets, as well as the one in the variable.
pub fn start(
    path: &CStr,
    arguments: &[(&CStr, Option<&Owned>)],
    variable: (&CStr, &Owned),
) -> Option<c_int> {
    let number = |fd: &Owned| CString::new(alloc::format!("{}", fd.0)).ok();
    let mut texts = Vec::from([CString::from(path)]);
    let passed = || arguments.iter().filter_map(|(_, fd)| *fd);
    for (text, fd) in arguments {
        texts.push(CString::from(*text));
        if let Some(fd) = fd {
            texts.push(number(fd)?);
        }
    }
    let mut list: Vec<*const c_char> = texts.iter().map(|text| text.as_ptr()).collect();
    list.push(core::ptr::null());
    let value = number(variable.1)?;
    passed().chain([variable.1]).for_each(|fd| fd.pass_on(true));
    let mut pid = 0;
    // SAFETY: all texts end with a zero and the lists with null, and they live until the call
    // returns. The other thread does not use the environment.
    let error = unsafe {
        setenv(variable.0.as_ptr(), value.as_ptr(), 1);
        let none = core::ptr::null();
        let error = posix_spawn(&mut pid, path.as_ptr(), none, none, list.as_ptr(), environ);
        unsetenv(variable.0.as_ptr());
        error
    };
    passed()
        .chain([variable.1])
        .for_each(|fd| fd.pass_on(false));
    (error == 0).then_some(pid)
}

/// Ends a program that has lost its connection, unless it is gone already.
pub fn end(pid: c_int) {
    const SIGKILL: c_int = 9;
    // SAFETY: the status is not asked for.
    unsafe {
        kill(pid, SIGKILL);
        waitpid(pid, null_mut(), 0);
    }
}

/// A program that closes its pipe or ends does not end this one, and those that this one starts do
/// not learn about it (`SIGPIPE`).
pub fn survive_clients() {
    extern "C" fn nothing(_: c_int) {}
    // SAFETY: the handler does nothing.
    unsafe { signal(13, nothing as *const () as usize) };
}

pub fn read_some(fd: &Owned, out: &mut [u8]) -> usize {
    // SAFETY: the slice is writable for its length.
    let count = unsafe { read(fd.0, out.as_mut_ptr().cast(), out.len()) };
    (count.max(0) as usize).min(out.len())
}

/// Writes as much as there is room for.
pub fn write_some(fd: &Owned, data: &[u8]) -> Io {
    // SAFETY: the slice is readable for its length.
    result(unsafe { write(fd.0, data.as_ptr().cast(), data.len()) })
}

/// Used by the second thread, so only with the number of a descriptor that is never closed.
pub fn write_all(fd: c_int, data: &[u8]) -> bool {
    // SAFETY: the slice is readable for its length.
    unsafe { write(fd, data.as_ptr().cast(), data.len()) == data.len() as isize }
}

/// Starts a thread that ends with the program.
pub fn start_thread(start: extern "C" fn(*mut c_void) -> *mut c_void, argument: usize) -> bool {
    let mut thread = 0;
    // SAFETY: `thread` is writable, and `start` takes a number and no memory.
    unsafe { pthread_create(&mut thread, null_mut(), start, argument as *mut c_void) == 0 }
}

/// Shared memory of a program, mapped for reading. The program may write there at any time, so
/// there are never references to the bytes.
pub struct Map {
    start: *const u8,
    len: usize,
}

impl Map {
    /// `None` if `fd` is no shared memory or has fewer bytes.
    pub fn new(fd: &Owned, len: usize) -> Option<Self> {
        // SAFETY: no memory is passed. Files have no seals, and their maps would be copies.
        if len == 0 || unsafe { fcntl(fd.0, F_GET_SEALS, 0) } < 0 {
            return None;
        }
        // SAFETY: as above; the common place of the descriptor stays the same.
        let size = unsafe {
            let place = lseek(fd.0, 0, 1);
            let size = lseek(fd.0, 0, 2);
            lseek(fd.0, place, 0);
            size
        };
        if size < len as i64 {
            return None;
        }
        // SAFETY: a new mapping that nothing else uses.
        let start = unsafe { mmap(null_mut(), len, PROT_READ, MAP_SHARED, fd.0, 0) };
        (start as isize != -1).then_some(Self {
            start: start.cast(),
            len,
        })
    }

    pub fn len(&self) -> usize {
        self.len
    }

    /// Copies bytes from `from` on. Nothing happens if they are not all in the map.
    pub fn copy(&self, from: usize, out: &mut [u8]) {
        if from
            .checked_add(out.len())
            .is_some_and(|end| end <= self.len)
        {
            // SAFETY: the bytes are in the map, which lives as long as `self`, because
            // `svc.pipe` never takes pages away from a mapped memory.
            unsafe {
                self.start
                    .add(from)
                    .copy_to_nonoverlapping(out.as_mut_ptr(), out.len())
            };
        }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: the mapping belongs to this value.
        unsafe { munmap(self.start.cast_mut().cast(), self.len) };
    }
}

/// New shared memory with these bytes.
pub fn memory_with(name: &CStr, data: &[u8]) -> Option<Owned> {
    // SAFETY: `name` ends with a zero.
    let fd = Owned::some(unsafe { memfd_create(name.as_ptr(), 0) })?;
    write_all(fd.0, data).then_some(fd)
}
