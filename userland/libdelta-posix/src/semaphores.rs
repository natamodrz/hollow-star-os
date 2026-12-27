//! Semaphores and message queues of System V (`semget`, `msgget`), over those of `svc.pipe`.
//!
//! The `delta_` functions return negative errors and keep nothing in this library, so several
//! threads may wait in them at once.

use core::ffi::{c_int, c_long, c_void};
use core::sync::atomic::{AtomicU32, Ordering};

use libdelta::delta_abi::{
    IPC_MAX_DATA, IpcMessage, MSG_SYSV_CANCEL, MSG_SYSV_CONTROL, MSG_SYSV_GET, MSG_SYSV_OPERATE,
    MSG_SYSV_RECEIVE, MSG_SYSV_SEND, PipeBlock, SYSV_DATA, SYSV_ENTRY, SYSV_OPERATIONS, SYSV_QUEUE,
    SYSV_SEMAPHORES, SYSV_VALUES, errno as code,
};
use libdelta::{Shm, uptime_ms};

use crate::{fail, pipe, process};

const E2BIG: isize = -7;
const REMOVE: c_int = 0;
const SET: c_int = 1;
const STAT: c_int = 2;
const INFO: c_int = 3;
const GET_ALL: c_int = 13;
const SET_ALL: c_int = 17;
/// `MSG_COPY`, which is not there.
const COPY: c_int = 0o40000;
/// A message that fits in the reply after its type.
const SHORT: usize = IPC_MAX_DATA - 8;
/// As in `svc.pipe`.
const LONGEST: usize = 8 * 1024;

/// `struct ipc_perm` in `sys/ipc.h`, as on 64-bit Linux.
#[repr(C)]
#[derive(Default)]
struct Owner {
    key: u32,
    user: u32,
    group: u32,
    creator_user: u32,
    creator_group: u32,
    mode: u32,
    number: u16,
    pad: u16,
    unused: [usize; 2],
}

/// `struct semid_ds`.
#[repr(C)]
#[derive(Default)]
struct Set {
    owner: Owner,
    operated: i64,
    unused: usize,
    changed: i64,
    unused2: usize,
    count: usize,
    more: [usize; 2],
}

/// `struct msqid_ds`.
#[repr(C)]
#[derive(Default)]
struct Queue {
    owner: Owner,
    times: [i64; 3],
    bytes: usize,
    messages: usize,
    most: usize,
    pids: [u32; 2],
    more: [usize; 2],
}

/// `struct sembuf`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Step {
    semaphore: u16,
    add: i16,
    flags: i16,
}

type Result<T> = core::result::Result<T, isize>;

/// Seconds since 1970, without a sign until 2106.
fn now() -> u32 {
    (process::realtime_ms() / 1000) as u32
}

fn number(result: Result<isize>) -> c_long {
    result.unwrap_or_else(|error| error) as c_long
}

fn owner(reply: &IpcMessage) -> Owner {
    let user = pipe::word(reply, 4);
    Owner {
        key: pipe::word(reply, 0),
        user,
        creator_user: user,
        mode: pipe::word(reply, 8),
        ..Owner::default()
    }
}

/// Asks for something that may take long. If a signal ends the wait, `svc.pipe` hears of it.
fn wait(tag: u64, id: c_int, data: &mut [u8], token_at: usize) -> Result<IpcMessage> {
    static TOKEN: AtomicU32 = AtomicU32::new(1);
    let token = TOKEN.fetch_add(1, Ordering::Relaxed).to_le_bytes();
    data[token_at..token_at + 4].copy_from_slice(&token);
    let reply = pipe::call(tag, id as u32, data);
    if reply.as_ref().is_err_and(|error| *error == code::EINTR) {
        let _ = pipe::call(MSG_SYSV_CANCEL, 0, &token);
    }
    reply
}

fn get(kind: u32, key: c_int, count: c_int, flags: c_int) -> c_int {
    let mut data = [0; 20];
    let words = [kind, key as u32, count as u32, flags as u32, now()];
    for (place, word) in data.chunks_mut(4).zip(words) {
        place.copy_from_slice(&word.to_le_bytes());
    }
    let reply = pipe::call(MSG_SYSV_GET, 0, &data);
    reply.map_or_else(fail, |reply| reply.flags as c_int)
}

#[unsafe(no_mangle)]
pub extern "C" fn semget(key: c_int, count: c_int, flags: c_int) -> c_int {
    get(SYSV_SEMAPHORES, key, count, flags)
}

#[unsafe(no_mangle)]
pub extern "C" fn msgget(key: c_int, flags: c_int) -> c_int {
    get(SYSV_QUEUE, key, 0, flags)
}

/// `semtimedop` with milliseconds, or without an end if `ms` is negative.
///
/// # Safety
/// `steps` points to `count` steps.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn delta_semop(
    id: c_int,
    steps: *const Step,
    count: usize,
    ms: i64,
) -> c_long {
    if count == 0 || steps.is_null() {
        return code::EINVAL as c_long;
    }
    if count > SYSV_OPERATIONS {
        return E2BIG as c_long;
    }
    // SAFETY: the caller's promise.
    let steps = unsafe { core::slice::from_raw_parts(steps, count) };
    let until = u64::try_from(ms).map_or(u64::MAX, |ms| uptime_ms().saturating_add(ms));
    let mut data = [0; IPC_MAX_DATA];
    data[..8].copy_from_slice(&until.to_le_bytes());
    data[8..12].copy_from_slice(&now().to_le_bytes());
    data[16] = count as u8;
    for (place, step) in data[17..]
        .as_chunks_mut::<SYSV_ENTRY>()
        .0
        .iter_mut()
        .zip(steps)
    {
        place[..2].copy_from_slice(&step.semaphore.to_le_bytes());
        place[2..4].copy_from_slice(&step.add.to_le_bytes());
        place[4..].copy_from_slice(&step.flags.to_le_bytes());
    }
    let end = 17 + count * SYSV_ENTRY;
    number(wait(MSG_SYSV_OPERATE, id, &mut data[..end], 12).map(|_| 0))
}

fn control(
    kind: u32,
    id: c_int,
    command: c_int,
    semaphore: usize,
    value: u32,
    values: &[u16],
) -> Result<IpcMessage> {
    let command = u8::try_from(command).map_err(|_| code::EINVAL)?;
    let semaphore = u16::try_from(semaphore).map_err(|_| code::EINVAL)?;
    let mut data = [0; IPC_MAX_DATA];
    (data[0], data[1]) = (kind as u8, command);
    data[2..4].copy_from_slice(&semaphore.to_le_bytes());
    data[4..8].copy_from_slice(&value.to_le_bytes());
    data[8..12].copy_from_slice(&now().to_le_bytes());
    for (place, value) in data[12..].as_chunks_mut::<2>().0.iter_mut().zip(values) {
        place.copy_from_slice(&value.to_le_bytes());
    }
    pipe::call(MSG_SYSV_CONTROL, id as u32, &data)
}

/// # Safety
/// `argument` is what the command needs: a number, `struct semid_ds` or one value for each semaphore.
unsafe fn control_set(
    id: c_int,
    semaphore: c_int,
    command: c_int,
    argument: *mut c_void,
) -> Result<isize> {
    let ask = |command, semaphore, value, values: &[u16]| {
        control(SYSV_SEMAPHORES, id, command, semaphore, value, values)
    };
    if matches!(command, SET | STAT | INFO | GET_ALL | SET_ALL) && argument.is_null() {
        return Err(code::EFAULT);
    }
    let about = argument.cast::<Set>();
    let list = argument.cast::<u16>();
    match command {
        INFO => {
            // `struct seminfo`. As in `svc.pipe`.
            let most = [
                0,
                32,
                32 * 64,
                0,
                64,
                SYSV_OPERATIONS as c_int,
                0,
                0,
                32767,
                0,
            ];
            // SAFETY: the caller passes one.
            unsafe { argument.cast::<[c_int; 10]>().write(most) };
            Ok(0)
        }
        SET => {
            // SAFETY: the caller passes a `struct semid_ds`.
            let mode = unsafe { (*about).owner.mode } & 0o777;
            ask(SET, mode as usize, 0, &[]).map(|_| 0)
        }
        STAT => {
            let reply = ask(STAT, 0, 0, &[])?;
            let found = Set {
                owner: owner(&reply),
                operated: pipe::word(&reply, 20).into(),
                changed: pipe::word(&reply, 12).into(),
                count: pipe::word(&reply, 16) as usize,
                ..Set::default()
            };
            // SAFETY: as above.
            unsafe { about.write(found) };
            Ok(0)
        }
        GET_ALL | SET_ALL => {
            let count = pipe::word(&ask(STAT, 0, 0, &[])?, 16) as usize;
            // SAFETY: the caller passes one value for each semaphore of the set.
            let list = unsafe { core::slice::from_raw_parts_mut(list, count) };
            let part = match command {
                GET_ALL => IPC_MAX_DATA / 2,
                _ => SYSV_VALUES,
            };
            for (place, part) in list
                .chunks_mut(part)
                .enumerate()
                .map(|(i, p)| (i * part, p))
            {
                if command == SET_ALL {
                    ask(command, place, 0, part)?;
                    continue;
                }
                let reply = ask(command, place, 0, &[])?;
                for (value, bytes) in part.iter_mut().zip(reply.data.as_chunks::<2>().0) {
                    *value = u16::from_le_bytes(*bytes);
                }
            }
            Ok(0)
        }
        _ => {
            let semaphore = match command {
                REMOVE => 0,
                _ => usize::try_from(semaphore).map_err(|_| code::EINVAL)?,
            };
            let reply = ask(command, semaphore, argument.addr() as u32, &[])?;
            Ok(reply.flags as isize)
        }
    }
}

/// `semctl`, whose last argument is not always there (`src/c/misc.c`).
///
/// # Safety
/// `argument` is what the command needs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn delta_semctl(
    id: c_int,
    semaphore: c_int,
    command: c_int,
    argument: *mut c_void,
) -> c_long {
    // SAFETY: the caller's promise.
    number(unsafe { control_set(id, semaphore, command, argument) })
}

/// # Safety
/// `about` is a `struct msqid_ds` if the command needs one, or `struct msginfo` for `IPC_INFO`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn msgctl(id: c_int, command: c_int, about: *mut c_void) -> c_int {
    if matches!(command, SET | STAT | INFO) && about.is_null() {
        return fail(code::EFAULT);
    }
    if command == INFO {
        let most = [0, 0, LONGEST as c_int, 16 * 1024, 16, 0, 0, 0];
        // SAFETY: the caller passes a `struct msginfo`, which has this size.
        unsafe { about.cast::<[c_int; 8]>().write(most) };
        return 0;
    }
    let queue = about.cast::<Queue>();
    let (mode, most) = match command {
        // SAFETY: the caller passes a `struct msqid_ds`.
        SET => unsafe { ((*queue).owner.mode as usize & 0o777, (*queue).most as u32) },
        _ => (0, 0),
    };
    let reply = match control(SYSV_QUEUE, id, command, mode, most, &[]) {
        Ok(reply) => reply,
        Err(error) => return fail(error),
    };
    if command == STAT {
        let word = |place: usize| pipe::word(&reply, 4 * place);
        let found = Queue {
            owner: owner(&reply),
            times: [word(7), word(8), word(3)].map(i64::from),
            bytes: word(5) as usize,
            messages: word(6) as usize,
            most: word(4) as usize,
            pids: [word(9), word(10)],
            more: [0; 2],
        };
        // SAFETY: as above.
        unsafe { queue.write(found) };
    }
    0
}

/// The beginning of a request with a message. The type is a `long`, which has 32 or 64 bits.
fn header(shm: usize, len: usize, kind: impl Into<i64>, flags: c_int) -> [u8; IPC_MAX_DATA] {
    let mut data = [0; IPC_MAX_DATA];
    let block = PipeBlock {
        shm: shm as u64,
        len: len as u32,
        extra: 0,
        mode: flags as u32,
    };
    block.write(&mut data);
    data[20..28].copy_from_slice(&kind.into().to_le_bytes());
    data[32..SYSV_DATA].copy_from_slice(&now().to_le_bytes());
    data
}

/// # Safety
/// `message` points to a `long` and `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn delta_msgsnd(
    id: c_int,
    message: *const c_void,
    len: usize,
    flags: c_int,
) -> c_long {
    if len > LONGEST {
        return code::EINVAL as c_long;
    }
    if message.is_null() {
        return code::EFAULT as c_long;
    }
    // SAFETY: the caller's promise; the type has no particular place in memory here.
    let (kind, bytes) = unsafe {
        let kind = message.cast::<c_long>();
        let bytes = core::slice::from_raw_parts(kind.add(1).cast::<u8>(), len);
        (kind.read_unaligned(), bytes)
    };
    let send = |data: &mut [u8]| wait(MSG_SYSV_SEND, id, data, 28).map(|_| 0);
    let result = if len <= IPC_MAX_DATA - SYSV_DATA {
        let mut data = header(0, len, kind, flags);
        data[SYSV_DATA..SYSV_DATA + len].copy_from_slice(bytes);
        send(&mut data[..SYSV_DATA + len])
    } else {
        pipe::shared(len).and_then(|mut shm: Shm| {
            shm[..len].copy_from_slice(bytes);
            send(&mut header(shm.id(), len, kind, flags)[..SYSV_DATA])
        })
    };
    number(result)
}

/// # Safety
/// `message` points to room for a `long` and `most` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn delta_msgrcv(
    id: c_int,
    message: *mut c_void,
    most: usize,
    kind: c_long,
    flags: c_int,
) -> c_long {
    if most > isize::MAX as usize || flags & COPY != 0 {
        return code::EINVAL as c_long;
    }
    if message.is_null() {
        return code::EFAULT as c_long;
    }
    // None is longer.
    let most = most.min(LONGEST);
    let receive = |shm: usize| {
        let mut data = header(shm, most, kind, flags);
        wait(MSG_SYSV_RECEIVE, id, &mut data[..SYSV_DATA], 28)
    };
    let store = |reply: &IpcMessage, bytes: &[u8]| {
        let len = (reply.flags as usize).min(most).min(bytes.len());
        // SAFETY: the caller's promise, and `len` is at most `most`.
        unsafe {
            let to = message.cast::<c_long>();
            to.write_unaligned(pipe::long(reply, 0) as c_long);
            to.add(1).cast::<u8>().copy_from(bytes.as_ptr(), len);
        }
        len as isize
    };
    // Most messages are short.
    let result = match receive(0) {
        Ok(reply) => Ok(store(&reply, &reply.data[8..])),
        Err(code::EMSGSIZE) if most > SHORT => pipe::shared(most)
            .and_then(|shm: Shm| receive(shm.id()).map(|reply| store(&reply, &shm[..most]))),
        Err(error) => Err(error),
    };
    number(result)
}
