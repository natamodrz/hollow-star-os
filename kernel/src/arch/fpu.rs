//! Hardware x87 FPU and SSE state initialization and per-thread save/restore.
//!
//! The kernel itself is compiled with `-mgeneral-regs-only` (soft-float / no SSE), so it never
//! modifies user x87/XMM registers during syscalls or interrupts. State is saved and restored
//! directly on thread switches in [`crate::sched`].

use core::arch::asm;
use core::sync::atomic::{AtomicBool, Ordering};

/// Default x87 FPU control word: 64-bit precision, round-to-nearest, all exceptions masked.
const DEFAULT_FCW: u16 = 0x037F;
/// Default SSE MXCSR: round-to-nearest, all SIMD floating-point exceptions masked.
const DEFAULT_MXCSR: u32 = 0x1F80;

/// Whether the CPU supports `FXSAVE`/`FXRSTOR` and SSE (`CPUID(1).EDX` bits 24 and 25).
static HAS_FXSR: AtomicBool = AtomicBool::new(false);

/// 512-byte 16-byte-aligned FPU/SSE save area (`FXSAVE` layout, also large enough for 108-byte
/// legacy `FNSAVE` on pre-SSE CPUs).
#[derive(Clone, Copy)]
#[repr(C, align(16))]
pub struct FpuState(pub [u8; 512]);

impl FpuState {
    /// Clean initial FPU/SSE state for a new user thread or `exec` image.
    pub const fn new() -> Self {
        let mut buf = [0u8; 512];
        // FXSAVE layout: FCW at offset 0 (u16), MXCSR at offset 24 (u32).
        buf[0] = (DEFAULT_FCW & 0xFF) as u8;
        buf[1] = (DEFAULT_FCW >> 8) as u8;
        buf[24] = (DEFAULT_MXCSR & 0xFF) as u8;
        buf[25] = ((DEFAULT_MXCSR >> 8) & 0xFF) as u8;
        buf[26] = ((DEFAULT_MXCSR >> 16) & 0xFF) as u8;
        buf[27] = ((DEFAULT_MXCSR >> 24) & 0xFF) as u8;
        Self(buf)
    }
}

/// Detects FPU/SSE capabilities on the BSP and enables hardware FPU/SSE in `CR0`/`CR4`.
/// Must be called before secondary CPUs are started so APs inherit the updated `CR0`/`CR4`.
pub fn init_bsp() -> bool {
    let fxsr_sse = detect_fxsr_sse();
    HAS_FXSR.store(fxsr_sse, Ordering::Release);
    init_cpu();
    fxsr_sse
}

/// Enables FPU/SSE in `CR0`/`CR4` and initializes clean x87/MXCSR registers on the calling CPU.
pub fn init_cpu() {
    let fxsr = HAS_FXSR.load(Ordering::Acquire);
    // SAFETY: Ring 0 control register configuration on x86/x86_64.
    // Clears CR0.EM (bit 2) and CR0.TS (bit 3); sets CR0.MP (bit 1) and CR0.NE (bit 5).
    // When FXSR+SSE are supported, sets CR4.OSFXSR (bit 9) and CR4.OSXMMEXCPT (bit 10).
    unsafe {
        let mut cr0: usize;
        asm!("mov {}, cr0", out(reg) cr0, options(nomem, nostack, preserves_flags));
        cr0 &= !((1usize << 2) | (1usize << 3));
        cr0 |= (1usize << 1) | (1usize << 5);
        asm!("mov cr0, {}", in(reg) cr0, options(nomem, nostack, preserves_flags));

        if fxsr {
            let mut cr4: usize;
            asm!("mov {}, cr4", out(reg) cr4, options(nomem, nostack, preserves_flags));
            cr4 |= (1usize << 9) | (1usize << 10);
            asm!("mov cr4, {}", in(reg) cr4, options(nomem, nostack, preserves_flags));
        }

        asm!("fninit", options(nomem, nostack, preserves_flags));
        if fxsr {
            let mxcsr = DEFAULT_MXCSR;
            asm!("ldmxcsr [{}]", in(reg) &mxcsr, options(nostack, preserves_flags));
        }
    }
}

/// Saves the calling CPU's live FPU/SSE registers into `dst`.
///
/// # Safety
///
/// `dst` must point to a valid, 16-byte aligned, writable [`FpuState`] not accessed concurrently.
#[inline]
pub unsafe fn save(dst: *mut FpuState) {
    let ptr = dst.cast::<u8>();
    if HAS_FXSR.load(Ordering::Relaxed) {
        #[cfg(target_arch = "x86_64")]
        // SAFETY: `ptr` is 16-byte aligned and 512 bytes long; FXSR is enabled in CR4.
        unsafe {
            asm!("fxsave64 [{}]", in(reg) ptr, options(nostack, preserves_flags));
        }
        #[cfg(target_arch = "x86")]
        // SAFETY: `ptr` is 16-byte aligned and 512 bytes long; FXSR is enabled in CR4.
        unsafe {
            asm!("fxsave [{}]", in(reg) ptr, options(nostack, preserves_flags));
        }
    } else {
        // SAFETY: `ptr` is writable and 512 >= 108 bytes for legacy x87 `fnsave`.
        unsafe {
            asm!("fnsave [{}]", in(reg) ptr, options(nostack, preserves_flags));
        }
    }
}

/// Restores FPU/SSE registers on the calling CPU from `src`.
///
/// # Safety
///
/// `src` must point to a valid, 16-byte aligned [`FpuState`] initialized by [`FpuState::new`]
/// or a prior [`save`].
#[inline]
pub unsafe fn restore(src: *const FpuState) {
    let ptr = src.cast::<u8>();
    if HAS_FXSR.load(Ordering::Relaxed) {
        #[cfg(target_arch = "x86_64")]
        // SAFETY: `ptr` is 16-byte aligned and 512 bytes long; FXSR is enabled in CR4.
        unsafe {
            asm!("fxrstor64 [{}]", in(reg) ptr, options(nostack, preserves_flags));
        }
        #[cfg(target_arch = "x86")]
        // SAFETY: `ptr` is 16-byte aligned and 512 bytes long; FXSR is enabled in CR4.
        unsafe {
            asm!("fxrstor [{}]", in(reg) ptr, options(nostack, preserves_flags));
        }
    } else {
        // SAFETY: `ptr` holds a valid 108-byte legacy x87 state or clean `FpuState::new()`.
        unsafe {
            asm!("frstor [{}]", in(reg) ptr, options(nostack, preserves_flags));
        }
    }
}

/// Captures the current thread's live FPU/SSE state (used by `fork`).
pub fn capture_current() -> FpuState {
    let mut state = FpuState::new();
    let flags = super::save_flags_disable_irqs();
    // SAFETY: `state` is 16-byte aligned on the stack and interrupts are off.
    unsafe { save(&mut state) };
    super::restore_flags(flags);
    state
}

/// Restores a captured FPU/SSE state onto the current CPU (used by `fork` child entry).
pub fn load_current(state: &FpuState) {
    let flags = super::save_flags_disable_irqs();
    // SAFETY: `state` is a valid 16-byte aligned `FpuState` and interrupts are off.
    unsafe { restore(state) };
    super::restore_flags(flags);
}

/// Resets the current CPU's FPU/SSE registers to a clean initial state (used by `exec`).
pub fn reset_current() {
    let clean = FpuState::new();
    let flags = super::save_flags_disable_irqs();
    if HAS_FXSR.load(Ordering::Relaxed) {
        // SAFETY: `clean` is a valid 16-byte aligned `FpuState` and interrupts are off.
        unsafe { restore(&clean) };
    } else {
        // SAFETY: `fninit` resets x87 registers to clean state.
        unsafe { asm!("fninit", options(nomem, nostack, preserves_flags)) };
    }
    super::restore_flags(flags);
}

/// Returns `true` if `CPUID(1).EDX` advertises both `FXSR` (bit 24) and `SSE` (bit 25).
fn detect_fxsr_sse() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        let edx: u32;
        // SAFETY: CPUID leaf 1 is always available on x86_64; preserve rbx manually.
        unsafe {
            asm!(
                "push rbx",
                "mov eax, 1",
                "cpuid",
                "pop rbx",
                out("edx") edx,
                out("eax") _,
                out("ecx") _,
                options(nomem, preserves_flags),
            );
        }
        (edx & ((1 << 24) | (1 << 25))) == ((1 << 24) | (1 << 25))
    }
    #[cfg(target_arch = "x86")]
    {
        let edx: u32;
        // SAFETY: CPUID leaf 1 is available on i686+; preserve ebx manually.
        unsafe {
            asm!(
                "push ebx",
                "mov eax, 1",
                "cpuid",
                "pop ebx",
                out("edx") edx,
                out("eax") _,
                out("ecx") _,
                options(nomem, preserves_flags),
            );
        }
        (edx & ((1 << 24) | (1 << 25))) == ((1 << 24) | (1 << 25))
    }
}
