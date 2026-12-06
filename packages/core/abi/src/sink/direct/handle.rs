//! [`DirectHandle`]: the box behind every stateful `impl = "rust"` Direct-FFI handle
//! (`nv_mod_<snake>_create` / `_destroy`). A call borrows the implementation exclusively through a
//! [`HandleGuard`]; a re-entrant call on the same handle (the implementation calls a sink or an
//! import that calls back in) gets `None` instead of a second `&mut`, and `destroy` during a call
//! is deferred to the end of the outermost call instead of freeing a borrowed value.

use core::cell::UnsafeCell;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::{AtomicU8, Ordering};

use crate::ffi::NvAppHandle;

const IDLE: u8 = 0;
const BUSY: u8 = 1;
const BUSY_DESTROY_PENDING: u8 = 2;

/// A heap-allocated implementation plus its call state.
pub struct DirectHandle<T> {
    state: AtomicU8,
    value: UnsafeCell<T>,
}

impl<T> DirectHandle<T> {
    /// Boxes `value` into a new handle.
    #[must_use]
    pub fn into_raw(value: T) -> NvAppHandle {
        Box::into_raw(Box::new(Self { state: AtomicU8::new(IDLE), value: UnsafeCell::new(value) })).cast()
    }

    /// Borrows the implementation for one call, `None` while another call on this handle runs.
    ///
    /// # Safety
    /// `handle` must come from [`Self::into_raw`] with the same `T` and not be destroyed.
    #[must_use]
    pub unsafe fn enter<'a>(handle: NvAppHandle) -> Option<HandleGuard<'a, T>> {
        // SAFETY: caller contract: a live `DirectHandle<T>`.
        let this = unsafe { &*handle.cast::<Self>() };
        this.state.compare_exchange(IDLE, BUSY, Ordering::Acquire, Ordering::Relaxed).ok()?;
        Some(HandleGuard { this })
    }

    /// Frees the handle now, or at the end of the call that is running on it.
    ///
    /// # Safety
    /// `handle` must come from [`Self::into_raw`] with the same `T`; it is invalid afterwards.
    pub unsafe fn destroy(handle: NvAppHandle) {
        let ptr = handle.cast::<Self>();
        // SAFETY: caller contract: a live `DirectHandle<T>`.
        let state = unsafe { &(*ptr).state };
        loop {
            match state.compare_exchange(IDLE, BUSY_DESTROY_PENDING, Ordering::AcqRel, Ordering::Acquire) {
                // SAFETY: idle and now owned by this call: no borrow is live.
                Ok(_) => return drop(unsafe { Box::from_raw(ptr) }),
                Err(BUSY) => {
                    if state
                        .compare_exchange(BUSY, BUSY_DESTROY_PENDING, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                    {
                        return;
                    }
                }
                Err(_) => return,
            }
        }
    }
}

/// Exclusive access to a handle's implementation for one call.
pub struct HandleGuard<'a, T> {
    this: &'a DirectHandle<T>,
}

impl<T> Deref for HandleGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the guard holds the handle's only borrow (state `BUSY*`).
        unsafe { &*self.this.value.get() }
    }
}

impl<T> DerefMut for HandleGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: the guard holds the handle's only borrow (state `BUSY*`).
        unsafe { &mut *self.this.value.get() }
    }
}

impl<T> Drop for HandleGuard<'_, T> {
    fn drop(&mut self) {
        if self.this.state.swap(IDLE, Ordering::AcqRel) == BUSY_DESTROY_PENDING {
            let ptr = core::ptr::from_ref(self.this).cast_mut();
            // SAFETY: `destroy` ran during this call and left the free to this guard; nothing
            // else references the handle any more.
            drop(unsafe { Box::from_raw(ptr) });
        }
    }
}

// SAFETY: access to `value` is serialized by `state` (one guard at a time).
unsafe impl<T: Send> Send for DirectHandle<T> {}
// SAFETY: as above; `&DirectHandle` only hands out exclusive guards.
unsafe impl<T: Send> Sync for DirectHandle<T> {}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use super::DirectHandle;

    struct Probe(Rc<Cell<u32>>);
    impl Drop for Probe {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    #[test]
    fn reentrant_enter_is_refused_and_destroy_during_a_call_is_deferred() {
        let drops = Rc::new(Cell::new(0));
        let h = DirectHandle::into_raw(Probe(Rc::clone(&drops)));
        // SAFETY: `h` is live until the destroy below completes.
        unsafe {
            let outer = DirectHandle::<Probe>::enter(h).expect("idle handle");
            assert!(DirectHandle::<Probe>::enter(h).is_none(), "no second &mut while a call runs");
            DirectHandle::<Probe>::destroy(h);
            DirectHandle::<Probe>::destroy(h);
            assert_eq!(drops.get(), 0, "destroy during a call is deferred");
            assert_eq!(outer.0.get(), 0);
            drop(outer);
        }
        assert_eq!(drops.get(), 1, "the outermost call frees the handle exactly once");
        let h2 = DirectHandle::into_raw(Probe(Rc::clone(&drops)));
        // SAFETY: fresh handle, destroyed once.
        unsafe {
            drop(DirectHandle::<Probe>::enter(h2).expect("idle"));
            DirectHandle::<Probe>::destroy(h2);
        }
        assert_eq!(drops.get(), 2, "an idle handle frees at once");
    }
}
