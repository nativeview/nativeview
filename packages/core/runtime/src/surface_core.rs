//! Reference-counted control block ([`SurfaceRuntimeCore`]) backing [`crate::SurfaceRuntime`].
//!
//! Storing the mutable runtime state behind `Arc<SurfaceRuntimeCore>` lets [`crate::RuntimeModule`]
//! track attached surfaces through `Weak<SurfaceRuntimeCore>` with zero raw pointers: safe-Rust
//! moves of `SurfaceRuntime`, cross-thread drops, and re-entrant detaches during
//! `RuntimeModule::reload()` can never dangle or UAF.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_arch = "wasm32")]
use std::sync::atomic::AtomicU64;
use std::sync::Arc;

use nativeview_abi::SurfaceId;
use nativeview_engine::ext::frame::FrameWaker;
use nativeview_resources::MemoryPressureHub;

use crate::builder::RuntimeError;
use crate::direct::unbind_and_drop_app_with_direct;
use crate::hooks::IntrinsicSizeNotifier;
use crate::host_router::RuntimeHostRouter;
use crate::lock::SceneLock;
use crate::state::RuntimeInner;
use crate::wake::WakeBridge;

pub(crate) struct SurfaceRuntimeCore {
    pub(crate) surface_id: SurfaceId,
    pub(crate) lock: SceneLock,
    pub(crate) wake: Arc<WakeBridge>,
    pub(crate) frame_waker: FrameWaker,
    pub(crate) intrinsic_size: IntrinsicSizeNotifier,
    pub(crate) host_router: RuntimeHostRouter,
    pub(crate) memory_pressure: Arc<MemoryPressureHub>,
    pub(crate) pair_connected: Arc<AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) owner_thread: std::thread::ThreadId,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) started_at: std::time::Instant,
    #[cfg(target_arch = "wasm32")]
    pub(crate) legacy_now_ms: AtomicU64,
    pub(crate) poisoned: AtomicBool,
    pub(crate) destroyed: AtomicBool,
    pub(crate) inner: UnsafeCell<RuntimeInner>,
}

// SAFETY: `SurfaceRuntimeCore` enforces owner-thread affinity + `SceneLock` around every
// mutable access to `inner`, while cross-thread methods only touch thread-safe fields or
// acquire `SceneLock` read guards.
unsafe impl Send for SurfaceRuntimeCore {}
// SAFETY: Cross-thread readers synchronize through `SceneLock` and atomic fields only; mutable
// `inner` access is strictly owner-thread exclusive under `SceneLock`.
unsafe impl Sync for SurfaceRuntimeCore {}

impl Drop for SurfaceRuntimeCore {
    fn drop(&mut self) {
        self.destroyed.store(true, Ordering::Release);
        self.wake.clear_sink();
        self.intrinsic_size.clear();
        self.host_router.shutdown();
        self.pair_connected.store(false, Ordering::Release);
        let inner = self.inner.get_mut();
        // Unregister from any `RuntimeModule` before tearing down the app.
        drop(inner.module_attachment.take());
        unbind_and_drop_app_with_direct(
            inner.app.take(),
            inner.host_binding.take(),
            inner.direct_binding.take(),
            &self.host_router,
        );
    }
}

impl SurfaceRuntimeCore {
    #[inline]
    pub(crate) fn check_owner_thread(&self) -> Result<(), RuntimeError> {
        #[cfg(not(target_arch = "wasm32"))]
        if std::thread::current().id() != self.owner_thread {
            return Err(RuntimeError::InvalidArg(
                "mutating runtime operation called from non-owner thread",
            ));
        }
        Ok(())
    }

    #[inline]
    pub(crate) fn check_not_poisoned(&self) -> Result<(), RuntimeError> {
        if self.poisoned.load(Ordering::Acquire) || self.destroyed.load(Ordering::Acquire) {
            return Err(RuntimeError::Poisoned);
        }
        Ok(())
    }

    #[inline]
    pub(crate) fn is_destroyed(&self) -> bool {
        self.destroyed.load(Ordering::Acquire)
    }

    #[inline]
    pub(crate) fn legacy_now_ms(&self, dt_s: f32) -> u64 {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let _ = dt_s;
            self.started_at.elapsed().as_millis() as u64
        }
        #[cfg(target_arch = "wasm32")]
        {
            let step = (dt_s * 1000.0).round().max(0.0) as u64;
            self.legacy_now_ms
                .fetch_add(step, Ordering::Relaxed)
                .saturating_add(step)
        }
    }

    /// Runs `f` on `inner` while the caller ALREADY holds `self.lock.write_guard()` on the owner
    /// thread and verified `!poisoned`. Enforces unwind poisoning and `published_view` validation.
    ///
    /// # Safety
    /// Caller must hold an active exclusive write lock on `self.lock` on `self.owner_thread`.
    pub(crate) unsafe fn with_write_locked<T>(
        &self,
        f: impl FnOnce(&mut RuntimeInner) -> Result<T, RuntimeError>,
    ) -> Result<T, RuntimeError> {
        // SAFETY: Exclusive write lock held on owner thread for the duration of this call.
        let inner = unsafe { &mut *self.inner.get() };

        struct WriteTxnGuard<'a> {
            inner: &'a mut RuntimeInner,
            poisoned: &'a AtomicBool,
            completed: bool,
        }
        impl Drop for WriteTxnGuard<'_> {
            fn drop(&mut self) {
                if !self.completed {
                    self.inner.state.invalidate_published_view();
                    self.poisoned.store(true, Ordering::Release);
                }
            }
        }

        let mut txn = WriteTxnGuard {
            inner,
            poisoned: &self.poisoned,
            completed: false,
        };
        let res = f(txn.inner);
        if !txn.inner.published_view_is_current() {
            txn.inner.state.invalidate_published_view();
            txn.inner.state.needs_publish = true;
        }
        txn.completed = true;
        res
    }

    /// Acquires the exclusive write lock, verifies owner-thread affinity and poison state, defers
    /// synchronous host wake callbacks until strictly after unlock, and structurally invalidates
    /// `published_view` on any panic, error, or store pointer drift.
    pub(crate) fn with_write<T>(
        &self,
        f: impl FnOnce(&mut RuntimeInner) -> Result<T, RuntimeError>,
    ) -> Result<T, RuntimeError> {
        self.check_not_poisoned()?;
        self.check_owner_thread()?;
        let wake_defer;
        let res = {
            let _guard = self.lock.write_guard().ok_or(RuntimeError::SceneBusy)?;
            wake_defer = self.wake.defer_guard();
            // SAFETY: `_guard` grants exclusive access across all threads/FFI callers and releases on unwind.
            unsafe { self.with_write_locked(f) }
        };
        drop(wake_defer);
        res
    }
}
