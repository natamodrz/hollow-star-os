//! x86 / x86_64 I/O port helpers isolated inside `board-pc`.

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
use core::arch::asm;

/// Reads one byte from I/O port `port`.
///
/// # Safety
///
/// Caller must ensure `port` is a valid hardware I/O port whose read has no unexpected side effects.
#[inline]
pub unsafe fn inb(port: u16) -> u8 {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        let val: u8;
        // SAFETY: Caller guarantees `port` is a valid x86 I/O port.
        unsafe {
            asm!("in al, dx", out("al") val, in("dx") port, options(nomem, nostack, preserves_flags));
        }
        val
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        let _ = port;
        0xFF
    }
}

/// Writes one byte `val` to I/O port `port`.
///
/// # Safety
///
/// Caller must ensure `port` is a valid writable hardware I/O port.
#[inline]
pub unsafe fn outb(port: u16, val: u8) {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    // SAFETY: Caller guarantees `port` is a valid writable x86 I/O port.
    unsafe {
        asm!("out dx, al", in("dx") port, in("al") val, options(nomem, nostack, preserves_flags));
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        let _ = (port, val);
    }
}

/// Short I/O bus delay (~1 us) via legacy POST port `0x80`.
#[inline]
pub fn io_wait() {
    // SAFETY: Writing to POST diagnostic port 0x80 is safe on PC/AT and netbook chipsets.
    unsafe { outb(0x80, 0) };
}

/// Reads 16 bits from I/O port `port`.
///
/// # Safety
///
/// As for [`inb`].
pub unsafe fn inw(port: u16) -> u16 {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        let value: u16;
        // SAFETY: guaranteed by the caller.
        unsafe {
            asm!("in ax, dx", out("ax") value, in("dx") port, options(nomem, nostack, preserves_flags));
        }
        value
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        let _ = port;
        u16::MAX
    }
}

/// Writes 16 bits to I/O port `port`.
///
/// # Safety
///
/// As for [`outb`].
pub unsafe fn outw(port: u16, val: u16) {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    // SAFETY: guaranteed by the caller.
    unsafe {
        asm!("out dx, ax", in("dx") port, in("ax") val, options(nomem, nostack, preserves_flags));
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        let _ = (port, val);
    }
}

/// Reads 32 bits from I/O port `port`.
///
/// # Safety
///
/// As for [`inb`].
pub unsafe fn inl(port: u16) -> u32 {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        let value: u32;
        // SAFETY: guaranteed by the caller.
        unsafe {
            asm!("in eax, dx", out("eax") value, in("dx") port, options(nomem, nostack, preserves_flags));
        }
        value
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        let _ = port;
        u32::MAX
    }
}

/// Writes 32 bits to I/O port `port`.
///
/// # Safety
///
/// As for [`outb`].
pub unsafe fn outl(port: u16, value: u32) {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    // SAFETY: guaranteed by the caller.
    unsafe {
        asm!("out dx, eax", in("dx") port, in("eax") value, options(nomem, nostack, preserves_flags));
    }
    #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
    {
        let _ = (port, value);
    }
}
