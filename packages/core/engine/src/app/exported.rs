//! Exported C ABI app wrapper pairing an [`NvApp`] with its coalesced [`AppWake`] bridge.

use std::ffi::c_void;
use std::sync::Arc;

use nativeview_abi::{NvSurfaceWakeFn, SurfaceId};

use crate::{AppWake, NvApp};

/// Heap-allocated C ABI app handle owned behind `NvAppHandle` by `export_nv_app!`.
///
/// Pairs the user's `NvApp` with an [`AppWake`] so `NvSurfaceApi::poll_work` and
/// `NvSurfaceApi::set_wake_callback` drive async tasks across `cdylib` boundaries with zero
/// allocations on idle ticks and synchronized teardown before `ctx` is freed.
#[doc(hidden)]
pub struct ExportedApp<A: NvApp> {
    // Declared FIRST so dropping silences zombie wakers before `app` drops.
    wake: AppWake,
    app: A,
}

impl<A: NvApp> ExportedApp<A> {
    #[inline]
    pub fn create(surface_id: SurfaceId) -> Self {
        Self {
            wake: AppWake::new(),
            app: A::create(surface_id),
        }
    }

    #[inline]
    pub fn app(&self) -> &A {
        &self.app
    }

    #[inline]
    pub fn app_mut(&mut self) -> &mut A {
        &mut self.app
    }

    /// Polls pending async tasks against this exported app's [`AppWake`]. Clears the internal
    /// coalesced wake latch before polling so subsequent off-dispatch wakes re-fire the host
    /// callback; allocates 0 bytes on idle ticks.
    #[inline]
    pub fn poll_work(&mut self) -> bool {
        let _ = self.wake.bridge().take_pending();
        self.app.poll_work(self.wake.waker())
    }

    /// Installs or clears the host wake callback on this exported app's [`WakeBridge`].
    /// Passing `None` acquires the bridge write lock and blocks until any in-flight callback
    /// invocation returns so the host may safely free `ctx` immediately afterwards.
    pub fn set_wake_callback(&mut self, cb: Option<NvSurfaceWakeFn>, ctx: *mut c_void) {
        match cb {
            Some(f) => {
                let raw_ctx = ctx as usize;
                self.wake.bridge().set_sink(Arc::new(move || {
                    // SAFETY: Host guarantees `ctx` remains valid until `set_wake_callback(None)`
                    // or `destroy` returns; `WakeBridge` holds its read lock across this call.
                    unsafe { f(raw_ctx as *mut c_void) };
                }));
            }
            None => self.wake.bridge().clear_sink(),
        }
    }
}

impl<A: NvApp> Drop for ExportedApp<A> {
    fn drop(&mut self) {
        self.wake.bridge().clear_sink();
    }
}
