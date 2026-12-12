//! IRQ-safe spinlock preserving CPU interrupt enable state across critical sections.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicBool, Ordering};

use crate::arch;

pub struct IrqSpinLock<T> {
    locked: AtomicBool,
    value: UnsafeCell<T>,
}

// SAFETY: Access to `value` is serialized by `locked` with local interrupts masked.
unsafe impl<T: Send> Sync for IrqSpinLock<T> {}
// SAFETY: `T` is `Send`, so transferring ownership across cores under lock is safe.
unsafe impl<T: Send> Send for IrqSpinLock<T> {}

impl<T> IrqSpinLock<T> {
    pub const fn new(value: T) -> Self {
        Self {
            locked: AtomicBool::new(false),
            value: UnsafeCell::new(value),
        }
    }

    /// For the panic handler, whose own CPU may hold the lock.
    pub fn try_lock(&self) -> Option<IrqSpinGuard<'_, T>> {
        let saved_flags = arch::save_flags_disable_irqs();
        let free = self
            .locked
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed);
        if free.is_err() {
            arch::restore_flags(saved_flags);
            return None;
        }
        Some(IrqSpinGuard {
            lock: self,
            saved_flags,
        })
    }

    pub fn lock(&self) -> IrqSpinGuard<'_, T> {
        let saved_flags = arch::save_flags_disable_irqs();
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            while self.locked.load(Ordering::Relaxed) {
                core::hint::spin_loop();
            }
        }
        IrqSpinGuard {
            lock: self,
            saved_flags,
        }
    }
}

pub struct IrqSpinGuard<'a, T> {
    lock: &'a IrqSpinLock<T>,
    saved_flags: usize,
}

impl<T> Deref for IrqSpinGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &Self::Target {
        // SAFETY: Lock is exclusively held by this guard.
        unsafe { &*self.lock.value.get() }
    }
}

impl<T> DerefMut for IrqSpinGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        // SAFETY: Lock is exclusively held by this guard.
        unsafe { &mut *self.lock.value.get() }
    }
}

impl<T> Drop for IrqSpinGuard<'_, T> {
    fn drop(&mut self) {
        self.lock.locked.store(false, Ordering::Release);
        arch::restore_flags(self.saved_flags);
    }
}
