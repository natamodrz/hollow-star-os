//! Drawing with the graphics processor of the computer that runs this virtual machine. Only the
//! desktop uses it, with memory that it shares through `svc.host` (see [`host_gpu`]).

use core::arch::asm;
use core::hint::spin_loop;
use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use libdelta::delta_abi::host_gpu::{
    COMMAND, DONE, FROST, GIVEN_UP, MAGIC, MEMORIES, POSE, READY, SHOW, STATUS, SUBMITTED, WORDS,
};
use libdelta::delta_abi::{HostMemory, MSG_HOST_MEMORY, pack_msg};
use libdelta::{Result, Shm, port_send, uptime_ms, yield_now};

use crate::flight::Pose;
use crate::{Canvas, Rect};

/// After this time without an answer, the desktop draws by itself.
const PATIENCE_MS: u64 = 700;
/// Smaller areas are faster here.
const SMALLEST: i32 = 4096;

/// Address of the commands, or 0.
static WORDS_AT: AtomicUsize = AtomicUsize::new(0);
/// Address and bytes of each picture.
static PICTURES: [[AtomicUsize; 2]; MEMORIES] =
    [const { [const { AtomicUsize::new(0) }; 2] }; MEMORIES];
/// The other side was ready when this was asked last.
static WAS_READY: AtomicBool = AtomicBool::new(false);

/// Keeps the commands, and stops using the memory when it goes out of scope.
pub struct Host(Shm);

impl Host {
    /// Offers pictures to the process behind `port`. They must stay where they are until the result
    /// is dropped.
    pub fn new(port: usize, pictures: &[&Shm]) -> Result<Self> {
        let mut commands = Shm::new(WORDS * 4)?;
        crate::client::pixels(&mut commands)[..2].copy_from_slice(&MAGIC);
        let mut news = HostMemory { ids: [0; MEMORIES] };
        for (i, memory) in [&commands]
            .iter()
            .chain(pictures)
            .take(MEMORIES)
            .enumerate()
        {
            memory.allow(port)?;
            news.ids[i] = memory.id() as u32;
            PICTURES[i][0].store(memory.as_ptr() as usize, Ordering::Relaxed);
            PICTURES[i][1].store(memory.len(), Ordering::Relaxed);
        }
        port_send(port, &pack_msg(MSG_HOST_MEMORY, &news))?;
        WAS_READY.store(false, Ordering::Relaxed);
        WORDS_AT.store(commands.as_ptr() as usize, Ordering::Relaxed);
        Ok(Self(commands))
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        wait();
        WORDS_AT.store(0, Ordering::Relaxed);
        for word in PICTURES.iter().flatten() {
            word.store(0, Ordering::Relaxed);
        }
        let _ = &self.0;
    }
}

fn words() -> Option<&'static [AtomicU32; WORDS]> {
    let address = WORDS_AT.load(Ordering::Relaxed);
    // SAFETY: `Host` sets the address back to 0 before its memory, which has this many words, goes
    // away. Nobody keeps the result longer than one call, and the desktop has only one thread.
    (address != 0).then(|| unsafe { &*(address as *const [AtomicU32; WORDS]) })
}

/// Whether the other side takes commands.
pub fn active() -> bool {
    words().is_some_and(|words| {
        words[READY].load(Ordering::Acquire) == 1 && words[GIVEN_UP].load(Ordering::Relaxed) == 0
    })
}

/// Whether [`active`] has changed since the last time, so that the whole picture must be shown.
pub fn changed() -> bool {
    let now = active();
    WAS_READY.swap(now, Ordering::Relaxed) != now
}

/// Waits until the last command is done. Returns whether it worked.
pub fn wait() -> bool {
    let Some(words) = words().filter(|_| active()) else {
        return false;
    };
    let number = words[SUBMITTED].load(Ordering::Relaxed);
    let (start, mut turns) = (uptime_ms(), 0u32);
    while words[DONE].load(Ordering::Acquire) != number {
        turns += 1;
        if turns.is_multiple_of(256) {
            if uptime_ms() - start > PATIENCE_MS {
                libdelta::println!("[screen] The graphics of this computer do not answer");
                words[GIVEN_UP].store(1, Ordering::Release);
                return false;
            }
            yield_now();
        }
        spin_loop();
    }
    words[STATUS].load(Ordering::Relaxed) == 0
}

/// Starts a command after the one before has ended.
fn submit(command: &[u32]) -> bool {
    let Some(words) = words().filter(|_| active()) else {
        return false;
    };
    wait();
    if !active() {
        return false;
    }
    for (word, value) in words[COMMAND..].iter().zip(command) {
        word.store(*value, Ordering::Relaxed);
    }
    let number = words[SUBMITTED].load(Ordering::Relaxed).wrapping_add(1);
    words[SUBMITTED].store(number, Ordering::SeqCst);
    true
}

/// Number of the shared picture that has all of `pixels`, and where in it they begin.
fn find(pixels: *const u32, count: usize) -> Option<[u32; 2]> {
    let first = pixels as usize;
    (1..MEMORIES).find_map(|i| {
        let [start, bytes] = [0, 1].map(|part| PICTURES[i][part].load(Ordering::Relaxed));
        let inside = start != 0 && first >= start && first + count * 4 <= start + bytes;
        inside.then(|| [i as u32, ((first - start) / 4) as u32])
    })
}

/// The other side has changed these pixels, which the compiler cannot know.
fn changed_outside(pixels: *mut u32) {
    // SAFETY: there is no instruction. Without the option `nomem`, the compiler must expect that all
    // memory is different, also what `pixels` points to.
    unsafe { asm!("/* {0} */", in(reg) pixels, options(nostack, preserves_flags)) };
}

fn parts(area: Rect) -> [u32; 4] {
    [area.x, area.y, area.w, area.h].map(|value| value as u32)
}

/// Shows areas of a picture of the whole screen, `w` x `h`, and does not wait for that.
pub fn show(frame: &Shm, (w, h): (i32, i32), areas: &[Rect]) -> bool {
    let Some([memory, 0]) = find(frame.as_ptr().cast(), (w * h) as usize) else {
        return false;
    };
    let mut command = [0; 5 + 4 * 4];
    let areas = &areas[..areas.len().min(4)];
    command[..5].copy_from_slice(&[SHOW, memory, w as u32, h as u32, areas.len() as u32]);
    for (words, area) in command[5..].as_chunks_mut::<4>().0.iter_mut().zip(areas) {
        *words = parts(*area);
    }
    submit(&command)
}

/// [`Canvas::frost`] for an area that is inside the picture. `color` is the one of the theme.
pub fn frost(
    canvas: &Canvas,
    area: Rect,
    color: u32,
    (alpha, radius): (u8, usize),
    glass: &mut [u32],
) -> bool {
    if area.w * area.h < SMALLEST || !active() {
        return false;
    }
    let (start, count) = canvas.place();
    let Some((from, to)) = find(start, count).zip(find(glass.as_ptr(), glass.len())) else {
        return false;
    };
    let first = from[1] + (area.y * canvas.width() + area.x) as u32;
    let done = submit(&[
        FROST,
        from[0],
        first,
        canvas.width() as u32,
        to[0],
        to[1],
        area.w as u32,
        area.h as u32,
        color,
        alpha.into(),
        radius as u32,
    ]) && wait();
    changed_outside(glass.as_mut_ptr());
    done
}

/// [`Pose::draw`].
pub fn pose(
    pose: &Pose,
    canvas: &mut Canvas,
    pixels: &[u32],
    whole: Rect,
    known: Rect,
    radius: i32,
) -> bool {
    let clip = canvas.clip();
    let seen = pose.bounds().intersect(clip);
    if seen.w * seen.h < SMALLEST || !active() {
        return false;
    }
    let (start, count) = canvas.place();
    let Some((to, from)) = find(start, count).zip(find(pixels.as_ptr(), pixels.len())) else {
        return false;
    };
    let mut command = [0; 25];
    command[..6].copy_from_slice(&[POSE, to[0], to[1], canvas.width() as u32, from[0], from[1]]);
    let areas = [clip, whole, known, pose.area];
    for (words, area) in command[6..22].as_chunks_mut::<4>().0.iter_mut().zip(areas) {
        *words = parts(area);
    }
    command[22..].copy_from_slice(&[radius as u32, pose.tilt.to_bits(), pose.alpha.into()]);
    let done = submit(&command) && wait();
    changed_outside(canvas.pixels_mut().as_mut_ptr());
    done
}
