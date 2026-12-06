//! [`DirectHandle`]: the box behind every stateful `impl = "rust"` Direct-FFI handle
//! (`nv_mod_<snake>_create` / `_destroy`). A call borrows the implementation exclusively through a
//! [`HandleGuard`]:
//! - another thread's call waits until the handle is free (like a mutex);
//! - a re-entrant call on the same thread (the implementation calls a sink or an import that calls
//!   back in) is refused instead of creating a second `&mut`;
//! - `destroy` during a call is deferred to the end of that call;
//! - a `cancel` that arrives while the handle is busy is queued and runs when the call ends.

use core::cell::UnsafeCell;
use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};
use core::ptr::NonNull;
use core::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::Mutex;

use crate::ffi::NvAppHandle;

const IDLE: u8 = 0;
const BUSY: u8 = 1;
const BUSY_DESTROY_PENDING: u8 = 2;

/// A process-unique id of the current thread (`0` is never used).
fn thread_tag() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    thread_local! {
        static TAG: u64 = NEXT.fetch_add(1, Ordering::Relaxed);
    }
    TAG.with(|t| *t)
}

/// Why [`DirectHandle::enter`] refused a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandleRefusal {
    /// The same thread is already inside a call on this handle.
    Reentrant,
    /// The handle is being destroyed.
    Destroyed,
}

/// A cancel queued while the handle was busy: `(cancel fn, request id)`.
type DeferredCancel<T> = (fn(&mut T, u64), u64);

/// A heap-allocated implementation plus its call state.
pub struct DirectHandle<T> {
    state: AtomicU8,
    /// [`thread_tag`] of the thread inside a call (`0` when idle).
    owner: AtomicU64,
    deferred: Mutex<Vec<DeferredCancel<T>>>,
    value: UnsafeCell<T>,
}

impl<T> DirectHandle<T> {
    /// Boxes `value` into a new handle.
    #[must_use]
    pub fn into_raw(value: T) -> NvAppHandle {
        let boxed = Box::new(Self {
            state: AtomicU8::new(IDLE),
            owner: AtomicU64::new(0),
            deferred: Mutex::new(Vec::new()),
            value: UnsafeCell::new(value),
        });
        Box::into_raw(boxed).cast()
    }

    /// Borrows the implementation for one call: waits while another thread's call runs; refuses a
    /// re-entrant call from this thread and a call on a handle being destroyed.
    ///
    /// # Safety
    /// `handle` must come from [`Self::into_raw`] with the same `T` and not be destroyed.
    pub unsafe fn enter<'a>(handle: NvAppHandle) -> Result<HandleGuard<'a, T>, HandleRefusal> {
        let ptr = NonNull::new(handle.cast::<Self>()).ok_or(HandleRefusal::Destroyed)?;
        // SAFETY: caller contract: a live `DirectHandle<T>`.
        let this = unsafe { ptr.as_ref() };
        let me = thread_tag();
        loop {
            match this.state.compare_exchange(IDLE, BUSY, Ordering::Acquire, Ordering::Relaxed) {
                Ok(_) => {
                    this.owner.store(me, Ordering::Relaxed);
                    return Ok(HandleGuard { ptr, _not_send: PhantomData });
                }
                Err(BUSY_DESTROY_PENDING) => return Err(HandleRefusal::Destroyed),
                Err(_) if this.owner.load(Ordering::Relaxed) == me => return Err(HandleRefusal::Reentrant),
                Err(_) => std::thread::yield_now(),
            }
        }
    }

    /// Runs `cancel(impl, request_id)` now, or, when this thread is inside a call on the handle,
    /// when that call ends (another thread's call is waited for).
    ///
    /// # Safety
    /// As [`Self::enter`].
    pub unsafe fn cancel_or_defer(handle: NvAppHandle, request_id: u64, cancel: fn(&mut T, u64)) {
        // SAFETY: forwarded caller contract.
        match unsafe { Self::enter(handle) } {
            Ok(mut guard) => cancel(&mut guard, request_id),
            Err(HandleRefusal::Reentrant) => {
                // SAFETY: caller contract: a live `DirectHandle<T>`.
                let this = unsafe { &*handle.cast::<Self>() };
                this.deferred.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((cancel, request_id));
            }
            Err(HandleRefusal::Destroyed) => {}
        }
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

/// Exclusive access to a handle's implementation for one call. Like `MutexGuard`, it is `!Send`
/// and `Sync` only when `T: Sync`.
pub struct HandleGuard<'a, T> {
    ptr: NonNull<DirectHandle<T>>,
    _not_send: PhantomData<(&'a mut T, *const ())>,
}

// SAFETY: sharing the guard shares `&T` only.
unsafe impl<T: Sync> Sync for HandleGuard<'_, T> {}

impl<T> Deref for HandleGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        // SAFETY: the guard holds the handle's only borrow (state `BUSY*`).
        unsafe { &*self.ptr.as_ref().value.get() }
    }
}

impl<T> DerefMut for HandleGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        // SAFETY: the guard holds the handle's only borrow (state `BUSY*`).
        unsafe { &mut *self.ptr.as_ref().value.get() }
    }
}

impl<T> Drop for HandleGuard<'_, T> {
    fn drop(&mut self) {
        // SAFETY: the handle lives at least until this guard releases it.
        let this = unsafe { self.ptr.as_ref() };
        loop {
            let queued = core::mem::take(&mut *this.deferred.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
            if queued.is_empty() {
                break;
            }
            for (cancel, id) in queued {
                // SAFETY: still the only borrow (state `BUSY*`).
                cancel(unsafe { &mut *this.value.get() }, id);
            }
        }
        this.owner.store(0, Ordering::Relaxed);
        if this.state.compare_exchange(BUSY, IDLE, Ordering::AcqRel, Ordering::Acquire).is_err() {
            // `BUSY_DESTROY_PENDING`: `destroy` ran during this call and left the free to this
            // guard; nothing else references the handle (no IDLE is ever published).
            // SAFETY: allocated by `into_raw`, freed exactly once here.
            drop(unsafe { Box::from_raw(self.ptr.as_ptr()) });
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

    use super::{DirectHandle, HandleRefusal};

    struct Probe(Rc<Cell<u32>>, Vec<u64>);
    impl Drop for Probe {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    #[test]
    fn reentry_is_refused_destroy_is_deferred_and_cancels_queue() {
        let drops = Rc::new(Cell::new(0));
        let h = DirectHandle::into_raw(Probe(Rc::clone(&drops), Vec::new()));
        // SAFETY: `h` is live until the destroy below completes.
        unsafe {
            let outer = DirectHandle::<Probe>::enter(h).expect("idle handle");
            assert_eq!(DirectHandle::<Probe>::enter(h).err(), Some(HandleRefusal::Reentrant));
            DirectHandle::<Probe>::cancel_or_defer(h, 7, |p, id| p.1.push(id));
            assert!(outer.1.is_empty(), "a cancel during a call is queued");
            drop(outer);
            let g = DirectHandle::<Probe>::enter(h).expect("idle again");
            assert_eq!(g.1, [7], "the queued cancel ran when the call ended");
            DirectHandle::<Probe>::destroy(h);
            DirectHandle::<Probe>::destroy(h);
            assert_eq!(drops.get(), 0, "destroy during a call is deferred");
            drop(g);
        }
        assert_eq!(drops.get(), 1, "the call that saw the destroy frees the handle exactly once");
        let h2 = DirectHandle::into_raw(Probe(Rc::clone(&drops), Vec::new()));
        // SAFETY: fresh handle, destroyed once.
        unsafe {
            drop(DirectHandle::<Probe>::enter(h2).expect("idle"));
            DirectHandle::<Probe>::destroy(h2);
        }
        assert_eq!(drops.get(), 2, "an idle handle frees at once");
    }

    #[test]
    fn another_threads_call_waits_instead_of_failing() {
        struct SendHandle(crate::ffi::NvAppHandle);
        // SAFETY: the handle is only used through `DirectHandle`, which serializes access.
        unsafe impl Send for SendHandle {}
        let h = DirectHandle::into_raw(0u64);
        let other = SendHandle(h);
        // SAFETY: `h` is live for the whole test and destroyed once at the end.
        unsafe {
            let guard = DirectHandle::<u64>::enter(h).expect("idle");
            let t = std::thread::spawn(move || {
                let other = other;
                let mut g = DirectHandle::<u64>::enter(other.0).expect("waits, then enters");
                *g += 1;
            });
            std::thread::sleep(std::time::Duration::from_millis(20));
            drop(guard);
            t.join().expect("joined");
            assert_eq!(*DirectHandle::<u64>::enter(h).expect("idle"), 1);
            DirectHandle::<u64>::destroy(h);
        }
    }
}
