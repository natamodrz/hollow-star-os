//! Drawing in 3D with the graphics processor of the computer that runs this virtual machine. The
//! commands are in [`host_3d`].

use core::hint::spin_loop;
use core::sync::atomic::{AtomicU32, Ordering};

use delta_abi::gpu::{GPU_CAP_3D, GPU_CTX_HOST3D};
use delta_abi::host_3d::{
    COMMANDS, COMPUTE, COMPUTE_READ, DONE, ENDED, FEATURES, HALF, LENGTH, MAGIC, NAME, PICTURE,
    PLACE, PROGRAM, Painter, READ, READ_PART, READY, SHARED_MAGIC, STATUS, SUBMITTED, VIRGL_SAY,
    VULKAN_SAY,
};
use delta_abi::{HostMemory, MSG_HOST_3D, SVC_HOST, host_gpu, pack_msg};

use crate::{Shm, entropy, gpu, port_send, service_lookup, sleep_ms, uptime_ms, yield_now};

/// For the first answer. It takes about 30 ms.
const START_MS: u64 = 400;
/// After this time without an answer, the program draws by itself.
const PATIENCE_MS: u64 = 3000;
/// The same for a program with shaders, which the other side must compile first.
const COMPILER_MS: u64 = 20_000;
/// The same for a program with kernels, which can compute for a long time.
const COMPUTE_MS: u64 = 300_000;

/// Where one program draws (either on an external `svc.gpu` driver or on the VM host GPU).
pub struct Host3d {
    memory: Shm,
    half: usize,
    /// Words in this half.
    used: usize,
    works: bool,
    patience: u64,
    /// `(gpu_port, ctx_id)` when backed by an external `svc.gpu` driver instead of `svc.host`.
    gpu_ctx: Option<(usize, u32)>,
}

impl Host3d {
    /// Opens a hardware 3D/compute command ring for up to `pixels` pixels.
    ///
    /// Prefers an external `svc.gpu` driver advertising [`GPU_CAP_3D`], and falls back
    /// automatically to `svc.host` (Hollow Star VM Metal GPU) if none is present.
    pub fn open(pixels: usize) -> Option<Self> {
        Self::open_gpu(pixels).or_else(|| Self::open_host(pixels))
    }

    fn open_gpu(pixels: usize) -> Option<Self> {
        let port = gpu::port().ok()?;
        let adapter = gpu::adapter_on(port).ok()?;
        if adapter.caps & GPU_CAP_3D == 0 {
            return None;
        }
        let memory = Shm::new(PICTURE + pixels.checked_mul(4)?).ok()?;
        let host = Self {
            memory,
            half: 0,
            used: 0,
            works: true,
            patience: PATIENCE_MS,
            gpu_ctx: None,
        };
        for (i, word) in MAGIC.into_iter().enumerate() {
            host.word(i).store(word, Ordering::Relaxed);
        }
        let ctx = gpu::ctx_create_on(port, host.memory.id() as u32, GPU_CTX_HOST3D).ok()?;
        let mut host = host;
        host.gpu_ctx = Some((port, ctx.ctx_id));
        let start = uptime_ms();
        while host.word(READY).load(Ordering::Acquire) != 1 {
            if uptime_ms() - start > START_MS {
                return None;
            }
            sleep_ms(5);
        }
        Some(host)
    }

    fn open_host(pixels: usize) -> Option<Self> {
        let port = service_lookup(SVC_HOST).ok()?;
        let memory = Shm::new(PICTURE + pixels.checked_mul(4)?).ok()?;
        memory.allow(port).ok()?;
        let host = Self {
            memory,
            half: 0,
            used: 0,
            works: true,
            patience: PATIENCE_MS,
            gpu_ctx: None,
        };
        for (i, word) in MAGIC.into_iter().enumerate() {
            host.word(i).store(word, Ordering::Relaxed);
        }
        let mut news = HostMemory {
            ids: [0; host_gpu::MEMORIES],
        };
        news.ids[0] = host.memory.id() as u32;
        port_send(port, &pack_msg(MSG_HOST_3D, &news)).ok()?;
        let start = uptime_ms();
        while host.word(READY).load(Ordering::Acquire) != 1 {
            if uptime_ms() - start > START_MS {
                return None;
            }
            sleep_ms(5);
        }
        Some(host)
    }

    /// Whether this 3D context is backed by an external `svc.gpu` driver (rather than `svc.host`).
    pub fn is_external_gpu(&self) -> bool {
        self.gpu_ctx.is_some()
    }

    /// What the other side can do besides the first commands, as [`FEATURES`].
    pub fn features(&self) -> u32 {
        self.word(FEATURES).load(Ordering::Relaxed)
    }

    /// Pixels that a picture can have.
    pub fn room(&self) -> usize {
        (self.memory.len() - PICTURE) / 4
    }

    fn word(&self, i: usize) -> &AtomicU32 {
        assert!(i < COMMANDS / 4);
        // SAFETY: the first page is mapped as long as `self` lives, and both sides use its words only
        // as atomic ones.
        unsafe { AtomicU32::from_ptr(self.memory.as_ptr().cast::<u32>().cast_mut().add(i)) }
    }

    /// Adds a command with `words` words, which the caller fills at once.
    pub fn command(&mut self, kind: u32, words: usize) -> Option<&mut [u32]> {
        const ROOM: usize = HALF / 4;
        if !self.works || words >= ROOM {
            return None;
        }
        if self.used + words + 1 > ROOM && !self.submit() {
            return None;
        }
        match kind {
            PROGRAM | VIRGL_SAY => self.patience = COMPILER_MS,
            COMPUTE | VULKAN_SAY => self.patience = COMPUTE_MS,
            _ => {}
        }
        let start = self.used;
        self.used += words + 1;
        let first = COMMANDS + self.half * HALF;
        // SAFETY: every bit pattern is a valid `u32`.
        let all = unsafe { self.memory[first..first + HALF].align_to_mut::<u32>().1 };
        all[start] = (words as u32) << 8 | kind;
        Some(&mut all[start + 1..start + 1 + words])
    }

    /// Gives the commands to the other side, and waits until it has read those before.
    pub fn submit(&mut self) -> bool {
        if self.used == 0 || !self.works {
            return self.works;
        }
        if !self.wait() {
            return false;
        }
        self.word(PLACE).store(self.half as u32, Ordering::Relaxed);
        self.word(LENGTH).store(self.used as u32, Ordering::Relaxed);
        let number = self.word(SUBMITTED).load(Ordering::Relaxed);
        self.word(SUBMITTED)
            .store(number.wrapping_add(1), Ordering::SeqCst);
        self.half = 1 - self.half;
        self.used = 0;
        true
    }

    fn wait(&mut self) -> bool {
        let number = self.word(SUBMITTED).load(Ordering::Relaxed);
        let (start, mut turns) = (uptime_ms(), 0u32);
        while self.word(DONE).load(Ordering::Acquire) != number {
            turns += 1;
            if turns.is_multiple_of(64) {
                if uptime_ms() - start > self.patience {
                    crate::println!("[3d]     The graphics of this computer do not answer");
                    self.works = false;
                    return false;
                }
                yield_now();
            }
            spin_loop();
        }
        if self.word(STATUS).load(Ordering::Relaxed) != 0 {
            crate::println!("[3d]     The graphics of this computer refuse a command");
            self.works = false;
        }
        self.works
    }

    /// Finishes everything and gives the picture, which has `pixels` pixels.
    pub fn picture(&mut self, pixels: usize) -> Option<&[u32]> {
        if pixels > self.room() {
            return None;
        }
        self.command(READ, 1)?[0] = PICTURE as u32;
        self.result(pixels)
    }

    /// Finishes everything and gives a part of what is drawn into now, `x, y, w, h`.
    pub fn part(&mut self, area: [u32; 4]) -> Option<&[u32]> {
        let pixels = (area[2] as usize).checked_mul(area[3] as usize)?;
        if pixels > self.room() {
            return None;
        }
        let words = self.command(READ_PART, 5)?;
        words[..4].copy_from_slice(&area);
        words[4] = PICTURE as u32;
        self.result(pixels)
    }

    /// Finishes everything and gives a part of the memory for OpenCL.
    pub fn computed(&mut self, first: u32, bytes: usize) -> Option<&[u8]> {
        if bytes > self.memory.len() - PICTURE {
            return None;
        }
        let words = self.command(COMPUTE_READ, 3)?;
        words.copy_from_slice(&[first, bytes as u32, PICTURE as u32]);
        self.answer(bytes)
    }

    /// Finishes everything and gives the bytes that the other side has put where pictures begin.
    pub fn answer(&mut self, bytes: usize) -> Option<&[u8]> {
        if !self.submit() || !self.wait() {
            return None;
        }
        self.memory.get(PICTURE..PICTURE.checked_add(bytes)?)
    }

    /// One of the words that the other side writes for the program, before it answers.
    pub fn told(&self, place: usize) -> u32 {
        self.word(place).load(Ordering::Relaxed)
    }

    fn result(&mut self, pixels: usize) -> Option<&[u32]> {
        if !self.submit() || !self.wait() {
            return None;
        }
        // SAFETY: every bit pattern is a valid `u32`, and the other side writes there only for
        // `READ` and `READ_PART`, which need `&mut self`.
        let all = unsafe { self.memory[PICTURE..].align_to::<u32>().1 };
        all.get(..pixels)
    }
}

impl Drop for Host3d {
    fn drop(&mut self) {
        self.word(ENDED).store(1, Ordering::SeqCst);
        if let Some((port, ctx_id)) = self.gpu_ctx {
            let _ = gpu::ctx_destroy_on(port, ctx_id);
        }
    }
}

/// Memory of this program that the computer around this virtual machine sees too, for
/// [`delta_abi::host_3d::VULKAN_COPY`]. The last page is not for the program.
pub struct HostShared {
    memory: Shm,
    pub name: [u32; 4],
}

impl HostShared {
    /// The most bytes that one can have.
    pub const MOST: usize = (48 << 20) - 4096;

    /// `None` if nobody takes it. `len` is a multiple of 4096.
    pub fn new(len: usize) -> Option<Self> {
        if len > Self::MOST {
            return None;
        }
        let port = service_lookup(SVC_HOST).ok()?;
        let mut memory = Shm::new(len + 4096).ok()?;
        memory.allow(port).ok()?;
        let mut numbers = [0u64; 8];
        entropy(&mut numbers);
        let mut name = [0u32; 4];
        for (i, word) in name.iter_mut().enumerate() {
            let mut mixed = i as u64 + 1;
            for number in numbers {
                mixed = (mixed ^ number).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                mixed ^= mixed >> 29;
            }
            *word = (mixed >> 32) as u32;
        }
        let mut put = |place: usize, word: u32| {
            memory[len + place * 4..][..4].copy_from_slice(&word.to_le_bytes());
        };
        for (i, word) in name.iter().enumerate() {
            put(NAME + i, *word);
        }
        put(0, SHARED_MAGIC[0]);
        put(1, SHARED_MAGIC[1]);
        let mut news = HostMemory {
            ids: [0; host_gpu::MEMORIES],
        };
        news.ids[0] = memory.id() as u32;
        port_send(port, &pack_msg(MSG_HOST_3D, &news)).ok()?;
        // SAFETY: the last page stays mapped, and both sides use this word only as an atomic one.
        let ready = unsafe {
            AtomicU32::from_ptr(memory.as_ptr().add(len).cast::<u32>().cast_mut().add(READY))
        };
        let start = uptime_ms();
        while ready.load(Ordering::Acquire) != 1 {
            if uptime_ms() - start > 2 * START_MS {
                return None;
            }
            sleep_ms(2);
        }
        Some(Self { memory, name })
    }

    pub fn id(&self) -> usize {
        self.memory.id()
    }

    pub fn start(&mut self) -> *mut u8 {
        self.memory.as_mut_ptr()
    }
}

/// [`Host3d`] that begins with the first picture and becomes larger when it must.
#[derive(Default)]
pub enum Host3dPainter {
    #[default]
    New,
    Works(Host3d),
    /// The processor draws.
    Fails,
}

impl Painter for Host3dPainter {
    fn room(&mut self, pixels: usize) -> Option<bool> {
        if let Self::Works(host) = self
            && host.works
            && host.room() >= pixels
        {
            return Some(false);
        }
        let again = match self {
            Self::New => true,
            Self::Works(host) => host.works,
            Self::Fails => false,
        };
        *self = Self::Fails;
        if again && let Some(host) = Host3d::open(pixels) {
            *self = Self::Works(host);
            return Some(true);
        }
        None
    }

    fn command(&mut self, kind: u32, words: usize) -> Option<&mut [u32]> {
        match self {
            Self::Works(host) => host.command(kind, words),
            _ => None,
        }
    }

    fn picture(&mut self, pixels: usize) -> Option<&[u32]> {
        match self {
            Self::Works(host) => host.picture(pixels),
            _ => None,
        }
    }
}
