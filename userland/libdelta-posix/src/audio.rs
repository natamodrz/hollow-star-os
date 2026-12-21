//! PCM audio streaming C API over `svc.audio` (`<delta/audio.h>`, LGPL-2.1-or-later).

use core::ffi::c_int;
use core::slice;

use libdelta::delta_abi::{
    AudioPacket, IpcMessage, MSG_AUDIO_PLAY_PCM_SHM, MSG_AUDIO_SET_VOL, MSG_AUDIO_STATUS,
    MSG_AUDIO_STOP, SVC_AUDIO, errno as code, pack_msg, unpack_msg,
};
use libdelta::{Shm, port_call, service_lookup};

use crate::{Global, fail};

/// The audio server reads the samples straight from shared memory while it plays them, so each
/// call gets the next buffer of a ring: a queued sound is never overwritten before it is heard.
/// The server keeps at most 8 sounds of one program, and the ninth buffer is for the one after them.
const BUFFERS: usize = 9;

struct Ring {
    buffers: [Option<Shm>; BUFFERS],
    next: usize,
}

static PCM_SHM: Global<Ring> = Global::new(Ring {
    buffers: [const { None }; BUFFERS],
    next: 0,
});

fn ensure_shm(port: usize, bytes: usize) -> Result<&'static mut Shm, isize> {
    // SAFETY: single-process POSIX audio buffers.
    let ring = unsafe { &mut *PCM_SHM.get() };
    let slot = &mut ring.buffers[ring.next];
    let need_new = slot.as_ref().is_none_or(|s| s.len() < bytes);
    if need_new {
        let alloc = bytes.max(32 * 1024).next_multiple_of(4096);
        *slot = None;
        let shm = Shm::new(alloc)?;
        shm.allow(port)?;
        *slot = Some(shm);
    }
    Ok(slot.as_mut().unwrap())
}

/// # Safety
/// `samples` must point to `sample_count` readable `i16` values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn delta_audio_play_pcm(
    samples: *const i16,
    sample_count: usize,
    freq_hz: u16,
    flags: u32,
) -> c_int {
    if samples.is_null() || sample_count == 0 {
        return fail(code::EINVAL);
    }
    let Some(bytes) = sample_count.checked_mul(2) else {
        return fail(code::EINVAL);
    };
    let Ok(port) = service_lookup(SVC_AUDIO) else {
        return fail(code::ENOENT);
    };
    let Ok(shm) = ensure_shm(port, bytes) else {
        return fail(code::ENOMEM);
    };
    // SAFETY: caller provides `sample_count` readable `i16` values (`bytes` bytes).
    let src = unsafe { slice::from_raw_parts(samples.cast::<u8>(), bytes) };
    shm[..bytes].copy_from_slice(src);

    let mut pkt = AudioPacket::EMPTY;
    pkt.shm_id = shm.id() as u64;
    pkt.sample_count = sample_count as u32;
    pkt.freq_hz = freq_hz;
    let mut msg = pack_msg(MSG_AUDIO_PLAY_PCM_SHM, &pkt);
    msg.flags = flags;
    match port_call(port, &msg) {
        Ok(reply) => match unpack_msg::<AudioPacket>(&reply) {
            Some(ans) if ans.status < 0 => fail(ans.status as isize),
            Some(_) => {
                // A buffer that the server did not take is used again.
                // SAFETY: as in `ensure_shm`, and `shm` is not used any more.
                let ring = unsafe { &mut *PCM_SHM.get() };
                ring.next = (ring.next + 1) % BUFFERS;
                0
            }
            None => fail(code::EIO),
        },
        Err(e) => fail(e),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn delta_audio_stop() -> c_int {
    let Ok(port) = service_lookup(SVC_AUDIO) else {
        return fail(code::ENOENT);
    };
    match port_call(port, &IpcMessage::new(MSG_AUDIO_STOP)) {
        Ok(_) => 0,
        Err(e) => fail(e),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn delta_audio_set_volume(percent: u8) -> c_int {
    let Ok(port) = service_lookup(SVC_AUDIO) else {
        return fail(code::ENOENT);
    };
    let mut pkt = AudioPacket::EMPTY;
    pkt.volume = percent.min(100);
    match port_call(port, &pack_msg(MSG_AUDIO_SET_VOL, &pkt)) {
        Ok(_) => 0,
        Err(e) => fail(e),
    }
}

/// # Safety
/// `frames_mixed` may be null or must point to a writable `u64`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn delta_audio_status(frames_mixed: *mut u64) -> c_int {
    let Ok(port) = service_lookup(SVC_AUDIO) else {
        return fail(code::ENOENT);
    };
    let Ok(reply) = port_call(port, &IpcMessage::new(MSG_AUDIO_STATUS)) else {
        return fail(code::EIO);
    };
    let Some(pkt) = unpack_msg::<AudioPacket>(&reply) else {
        return fail(code::EIO);
    };
    if !frames_mixed.is_null() {
        // SAFETY: caller provides a writable `u64`.
        unsafe { frames_mixed.write(pkt.frames_mixed) };
    }
    c_int::from(pkt.playing != 0)
}
