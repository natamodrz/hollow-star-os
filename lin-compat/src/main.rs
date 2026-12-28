//! The Linux layer is C, because it talks to `libdelta-posix` and to C structures of Linux.
#![no_std]
#![no_main]

use core::cell::UnsafeCell;

use libdelta::delta_abi::{
    AUDIO_QUEUE, AUDIO_STEREO, AudioPacket, IpcMessage, MSG_AUDIO_PLAY_PCM_SHM, MSG_AUDIO_STATUS,
    SVC_AUDIO, errno, pack_msg, unpack_msg,
};
use libdelta::fs::Waiting;
use libdelta::{Result, Shm, getpid, port_call, service_lookup};

extern crate libdelta_posix;

/// The name server of the network as `a.b.c.d` from the lowest byte on, or 0.
#[unsafe(no_mangle)]
extern "C" fn linux_name_server() -> u32 {
    libdelta::net::status().map_or(0, |status| u32::from_le_bytes(status.dns))
}

/// Writes the name of the account that runs the program to `out` and returns its length, 0 if it is
/// not known.
///
/// # Safety
/// `out` has room for `size` bytes.
#[unsafe(no_mangle)]
unsafe extern "C" fn linux_user_name(out: *mut u8, size: usize) -> usize {
    let Some(session) = libdelta::fs::session() else {
        return 0;
    };
    let name = session.name().as_bytes();
    let len = name.len().min(size);
    // SAFETY: the caller has room for `size` bytes, and `len` is not more.
    unsafe { core::ptr::copy_nonoverlapping(name.as_ptr(), out, len) };
    len
}

// `threads.c`: a thread that waits for a file server lets the others make system calls.
unsafe extern "C" {
    safe fn before_waiting() -> u32;
    safe fn after_waiting(token: u32);
}

/// From now on `threads.c` hears of every request to a file server.
#[unsafe(no_mangle)]
extern "C" fn linux_watch_waiting() {
    static WAITING: Waiting = Waiting {
        before: || before_waiting(),
        after: |token| after_waiting(token),
    };
    libdelta::fs::set_waiting(&WAITING);
}

/// The parts of a sound that `svc.audio` reads while it plays them. It keeps at most 8 of a program, and
/// one more is for the next.
struct Sound {
    /// The process that made the memory; the child of a `fork` needs its own.
    process: usize,
    port: usize,
    parts: [Option<Shm>; 9],
    next: usize,
}

/// Only used by the thread that `sound.c` starts.
struct Player(UnsafeCell<Sound>);

// SAFETY: see above; there is one such thread.
unsafe impl Sync for Player {}

static PLAYER: Player = Player(UnsafeCell::new(Sound {
    process: 0,
    port: 0,
    parts: [const { None }; 9],
    next: 0,
}));

fn ask_sound(port: usize, message: &IpcMessage) -> isize {
    match port_call(port, message) {
        Ok(reply) => match unpack_msg::<AudioPacket>(&reply) {
            Some(answer) if answer.status < 0 => answer.status as isize,
            Some(answer) => answer.frames_mixed as isize,
            None => errno::EIO,
        },
        Err(code) => code,
    }
}

/// How many pairs of samples the sound server has played, or an error without one.
#[unsafe(no_mangle)]
extern "C" fn linux_sound_clock() -> isize {
    match service_lookup(SVC_AUDIO) {
        Ok(port) => ask_sound(port, &IpcMessage::new(MSG_AUDIO_STATUS)),
        Err(code) => code,
    }
}

/// Plays pairs of samples (left and right, 48000 in a second) after those before. Returns the same as
/// [`linux_sound_clock`]. It does not touch `errno`, which the threads of the program share.
///
/// # Safety
/// `samples` has `pairs` pairs, at most 1024, and only one thread calls this.
#[unsafe(no_mangle)]
unsafe extern "C" fn linux_sound_send(samples: *const u8, pairs: usize) -> isize {
    const PAGE: usize = 4096;
    // SAFETY: only the thread of `sound.c` is here.
    let sound = unsafe { &mut *PLAYER.0.get() };
    let send = |sound: &mut Sound| -> Result<isize> {
        let bytes = pairs * 4;
        if bytes > PAGE {
            return Err(errno::EINVAL);
        }
        let port = service_lookup(SVC_AUDIO)?;
        if sound.process != getpid() {
            for part in &mut sound.parts {
                core::mem::forget(part.take());
            }
            sound.process = getpid();
        }
        if port != sound.port {
            // A new server knows nothing of the old memory.
            sound.parts = [const { None }; 9];
            sound.port = port;
        }
        let part = &mut sound.parts[sound.next];
        if part.is_none() {
            let new = Shm::new(PAGE)?;
            new.allow(port)?;
            *part = Some(new);
        }
        let memory = part.as_mut().ok_or(errno::ENOMEM)?;
        // SAFETY: the caller has as many samples.
        memory[..bytes].copy_from_slice(unsafe { core::slice::from_raw_parts(samples, bytes) });
        let mut packet = AudioPacket::EMPTY;
        packet.shm_id = memory.id() as u64;
        packet.sample_count = (pairs * 2) as u32;
        let mut message = pack_msg(MSG_AUDIO_PLAY_PCM_SHM, &packet);
        message.flags = AUDIO_STEREO | AUDIO_QUEUE;
        match ask_sound(port, &message) {
            code if code < 0 => Err(code),
            played => {
                sound.next = (sound.next + 1) % sound.parts.len();
                Ok(played)
            }
        }
    };
    send(sound).unwrap_or_else(|code| code)
}
