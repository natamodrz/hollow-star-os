//! Shared memory of System V (`shmget`), over memory with a name in `svc.pipe`. It stays until
//! `IPC_RMID`, also without programs, and belongs to an account.
//!
//! The first page has what `IPC_STAT` tells; programs get the pages behind it.

use core::ffi::{c_int, c_void};
use core::ptr::null_mut;
use core::sync::atomic::{AtomicU32, Ordering};

use libdelta::delta_abi::{
    MEMORY_CREATE, MEMORY_NEW, MSG_MEMORY_SIZE, MSG_MEMORY_UNLINK, errno as code,
};

use crate::memory::{self, MAP_FAILED};
use crate::{Global, fail, getuid, pipe, process, random};

const PAGE: usize = 4096;
pub const EEXIST: isize = -17;
/// Numbers from here on belong to a key; the others are private.
const KEYED: u32 = 0x4000_0000;
/// Keys that have the same number get the next ones.
const TRIES: u32 = 16;
const MAGIC: u32 = 0x5379_7356;
/// Memory that a program has attached at once.
const ATTACHED: usize = 32;

const CREATE: c_int = 0o1000;
const EXCLUSIVE: c_int = 0o2000;

#[repr(C)]
struct Head {
    /// Written last, as other programs may find the memory before.
    magic: AtomicU32,
    key: c_int,
    size: u64,
    mode: u32,
    user: u32,
    creator: c_int,
    last: c_int,
    /// `shmat`, `shmdt` and other changes, in seconds since 1970.
    times: [i64; 3],
}

/// `struct shmid_ds` in `sys/shm.h`, as on 64-bit Linux.
#[repr(C)]
#[derive(Default)]
pub struct About {
    key: c_int,
    user: u32,
    group: u32,
    creator_user: u32,
    creator_group: u32,
    mode: u32,
    number: u16,
    pad: u16,
    unused: [usize; 2],
    size: usize,
    times: [i64; 3],
    creator: c_int,
    last: c_int,
    attached: usize,
    more: [usize; 2],
}

/// `struct shminfo`.
#[repr(C)]
pub struct Limits([usize; 9]);

static LIST: Global<[Option<(usize, usize, u32)>; ATTACHED]> = Global::new([None; ATTACHED]);

fn list() -> &'static mut [Option<(usize, usize, u32)>; ATTACHED] {
    // SAFETY: programs have one thread, and no caller keeps the reference.
    unsafe { LIST.get() }
}

fn now() -> i64 {
    process::realtime_ms() / 1000
}

fn name(number: u32) -> [u8; 13] {
    let mut name = *b"sysv-00000000";
    for (place, digit) in name[5..].iter_mut().rev().enumerate() {
        *digit = b"0123456789abcdef"[(number >> (4 * place) & 15) as usize];
    }
    name
}

/// The open memory of a number. Closed at the end.
struct Memory(u32);

impl Drop for Memory {
    fn drop(&mut self) {
        pipe::close(self.0, false);
    }
}

impl Memory {
    fn open(number: u32, flags: u32) -> Result<Self, isize> {
        memory::open_memory(&name(number), flags).map(Self)
    }

    /// Of a number that a program gave us.
    fn known(number: c_int) -> Result<Self, isize> {
        let number = u32::try_from(number).map_err(|_| code::EINVAL)?;
        Self::open(number, 0).map_err(|error| match error {
            code::ENOENT => code::EINVAL,
            error => error,
        })
    }

    fn head<T>(&self, act: impl FnOnce(&mut Head) -> T) -> Result<T, isize> {
        let start = memory::map_shared(Some(self.0), PAGE, 0)?;
        // SAFETY: a whole page that stays mapped until the end of this function. Zeros and any
        // other bytes are a valid `Head`. Another program that writes at the same time can only
        // make numbers wrong.
        let result = act(unsafe { &mut *start.cast::<Head>() });
        // SAFETY: mapped above, and nothing uses it any more.
        unsafe { memory::munmap(start.cast(), PAGE) };
        Ok(result)
    }

    /// As above, after its maker has written it.
    fn ready<T>(&self, act: impl FnOnce(&mut Head) -> T) -> Result<T, isize> {
        for _ in 0..100 {
            // Without a page yet, it cannot be mapped.
            if memory::size(self.0, None)? >= PAGE as u64
                && self.head(|head| head.magic.load(Ordering::Acquire) == MAGIC)?
            {
                return self.head(act);
            }
            libdelta::sleep_ms(1);
        }
        Err(code::EINVAL)
    }

    fn fill(&self, key: c_int, size: usize, flags: c_int) -> Result<(), isize> {
        let whole = PAGE.checked_add(size).ok_or(code::EINVAL)?;
        memory::size(self.0, Some(whole as u64)).map_err(|_| code::ENOMEM)?;
        self.head(|head| {
            head.key = key;
            head.size = size as u64;
            head.mode = flags as u32 & 0o777;
            head.user = getuid();
            head.creator = libdelta::getpid() as c_int;
            head.times = [0, 0, now()];
            head.magic.store(MAGIC, Ordering::Release);
        })
    }
}

fn new(number: u32, key: c_int, size: usize, flags: c_int) -> Result<(), isize> {
    if size == 0 {
        return Err(code::EINVAL);
    }
    let memory = Memory::open(number, MEMORY_CREATE | MEMORY_NEW)?;
    memory.fill(key, size, flags).inspect_err(|_| {
        let _ = pipe::call(MSG_MEMORY_UNLINK, 0, &name(number));
    })
}

fn get(key: c_int, size: usize, flags: c_int) -> Result<u32, isize> {
    if key == 0 {
        loop {
            let mut bytes = [0; 4];
            random::fill_entropy(&mut bytes);
            let number = u32::from_le_bytes(bytes) % KEYED;
            match new(number, key, size, flags) {
                Err(EEXIST) => {}
                result => return result.map(|()| number),
            }
        }
    }
    let first = (key as u32).wrapping_mul(0x9E37_79B1) >> 2;
    let mut tries = 0;
    while tries < TRIES {
        let number = KEYED | ((first + tries) & (KEYED - 1));
        let memory = match Memory::open(number, 0) {
            Ok(memory) => memory,
            Err(code::ENOENT) if flags & CREATE == 0 => return Err(code::ENOENT),
            Err(code::ENOENT) => match new(number, key, size, flags) {
                // Another program was faster.
                Err(EEXIST) => continue,
                result => return result.map(|()| number),
            },
            Err(error) => return Err(error),
        };
        let (other, room) = memory.ready(|head| (head.key, head.size))?;
        if other != key {
            tries += 1;
            continue;
        }
        return match () {
            () if flags & CREATE != 0 && flags & EXCLUSIVE != 0 => Err(EEXIST),
            () if size as u64 > room => Err(code::EINVAL),
            () => Ok(number),
        };
    }
    Err(-28)
}

#[unsafe(no_mangle)]
pub extern "C" fn shmget(key: c_int, size: usize, flags: c_int) -> c_int {
    get(key, size, flags).map_or_else(fail, |number| number as c_int)
}

fn attach(number: c_int) -> Result<*mut u8, isize> {
    let place = list().iter().position(Option::is_none);
    let place = place.ok_or(-24isize)?;
    let memory = Memory::known(number)?;
    let size = memory.ready(|head| {
        head.last = libdelta::getpid() as c_int;
        head.times[0] = now();
        head.size as usize
    })?;
    let start = memory::map_shared(Some(memory.0), size, PAGE as i64)?;
    list()[place] = Some((start as usize, size, number as u32));
    Ok(start)
}

/// The memory comes where there is room: only a null `address` works. It can always be written.
#[unsafe(no_mangle)]
pub extern "C" fn shmat(number: c_int, address: *const c_void, _flags: c_int) -> *mut c_void {
    let result = match address.is_null() {
        true => attach(number),
        false => Err(code::EINVAL),
    };
    match result {
        Ok(start) => start.cast(),
        Err(error) => {
            fail(error);
            MAP_FAILED
        }
    }
}

/// # Safety
/// Nothing uses the memory at `address` any more.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shmdt(address: *const c_void) -> c_int {
    let mut places = list().iter_mut();
    let place = places.find(|place| place.is_some_and(|(at, ..)| at == address as usize));
    let Some((at, size, number)) = place.and_then(Option::take) else {
        return fail(code::EINVAL);
    };
    // Without its name after `IPC_RMID`.
    if let Ok(memory) = Memory::known(number as c_int) {
        let _ = memory.ready(|head| {
            head.last = libdelta::getpid() as c_int;
            head.times[1] = now();
        });
    }
    // SAFETY: mapped by `attach`, and the caller promises the rest.
    unsafe { memory::munmap(null_mut::<c_void>().with_addr(at), size) }
}

fn control(number: c_int, command: c_int, about: *mut c_void) -> Result<(), isize> {
    const REMOVE: c_int = 0;
    const SET: c_int = 1;
    const STAT: c_int = 2;
    const INFO: c_int = 3;
    const LOCK: c_int = 11;
    const UNLOCK: c_int = 12;
    if matches!(command, SET | STAT | INFO) && about.is_null() {
        return Err(code::EFAULT);
    }
    if command == INFO {
        let most = 128 * 1024 * 1024 - PAGE;
        let limits = Limits([most, 1, 64, ATTACHED, most / PAGE * 64, 0, 0, 0, 0]);
        // SAFETY: the caller passes a `struct shminfo`.
        unsafe { about.cast::<Limits>().write(limits) };
        return Ok(());
    }
    let memory = Memory::known(number)?;
    let about = about.cast::<About>();
    match command {
        REMOVE => pipe::call(MSG_MEMORY_UNLINK, 0, &name(number as u32)).map(drop),
        LOCK | UNLOCK => Ok(()),
        SET => {
            // SAFETY: the caller passes a `struct shmid_ds`.
            let mode = unsafe { (*about).mode };
            memory.ready(|head| {
                head.mode = mode & 0o777;
                head.times[2] = now();
            })
        }
        STAT => {
            let reply = pipe::call(MSG_MEMORY_SIZE, memory.0, &[])?;
            let found = memory.ready(|head| About {
                key: head.key,
                user: head.user,
                creator_user: head.user,
                mode: head.mode,
                size: head.size as usize,
                times: head.times,
                creator: head.creator,
                last: head.last,
                attached: pipe::word(&reply, 8) as usize,
                ..About::default()
            })?;
            // SAFETY: as above.
            unsafe { about.write(found) };
            Ok(())
        }
        _ => Err(code::EINVAL),
    }
}

/// # Safety
/// `about` is what the command needs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn shmctl(number: c_int, command: c_int, about: *mut c_void) -> c_int {
    control(number, command, about).map_or_else(fail, |()| 0)
}
