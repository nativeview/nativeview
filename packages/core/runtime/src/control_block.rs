//! Reference-counted control block ([`SurfaceRuntimeCore`]) backing [`crate::SurfaceRuntime`].
//!
//! Storing the mutable runtime state behind `Arc<SurfaceRuntimeCore>` lets [`crate::RuntimeModule`]
//! track attached surfaces through `Weak<SurfaceRuntimeCore>` with zero raw pointers: safe-Rust
//! moves of `SurfaceRuntime`, cross-thread drops, and re-entrant detaches during
//! `RuntimeModule::reload()` can never dangle or UAF.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
#[cfg(target_arch = "wasm32")]
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Weak};

use nativeview_abi::{MemoryPressureLevel, NvPropsRef, NvRuntimeHandle, NvRuntimeMetrics, SurfaceId};
use nativeview_engine::ext::frame::FrameWaker;
use nativeview_resources::{
    MemoryPressureHub, MemoryTrimOutcome, MemoryTrimParticipant, MemoryTrimRegistration,
};

use crate::app::RuntimeApp;
use crate::builder::RuntimeError;
use crate::direct::unbind_and_drop_app_with_direct;
use crate::hooks::{with_app, IntrinsicSizeNotifier};
use crate::host_router::RuntimeHostRouter;
use crate::lock::SceneLock;
use crate::pair::{PairSession, WIRE_PAIRING_SUPPORTED};
use crate::state::RuntimeInner;
use crate::surface::SurfaceRuntime;
use crate::wake::WakeBridge;

/// Lock-free cross-thread bridge forwarding [`MemoryPressureHub`] broadcasts onto a surface's
/// owner thread via an atomic pending severity level and [`WakeBridge`].
pub(crate) struct SurfaceMemoryPressureSink {
    pending: AtomicU8,
    wake: Arc<WakeBridge>,
}

impl SurfaceMemoryPressureSink {
    pub(crate) fn new(wake: Arc<WakeBridge>) -> Self {
        Self {
            pending: AtomicU8::new(0),
            wake,
        }
    }

    #[inline]
    pub(crate) fn take_pending(&self) -> Option<MemoryPressureLevel> {
        let raw = self.pending.swap(0, Ordering::AcqRel);
        if raw == 0 {
            None
        } else {
            MemoryPressureLevel::try_from_u8(raw - 1)
        }
    }
}

impl MemoryTrimParticipant for SurfaceMemoryPressureSink {
    fn name(&self) -> &'static str {
        "surface-ui-bridge"
    }

    fn trim_memory(&self, level: MemoryPressureLevel) -> MemoryTrimOutcome {
        let encoded = (level as u8).saturating_add(1);
        self.pending.fetch_max(encoded, Ordering::AcqRel);
        self.wake.trigger();
        MemoryTrimOutcome::default()
    }
}

pub(crate) struct SurfaceRuntimeCore {
    pub(crate) surface_id: SurfaceId,
    pub(crate) lock: SceneLock,
    pub(crate) wake: Arc<WakeBridge>,
    pub(crate) frame_waker: FrameWaker,
    pub(crate) intrinsic_size: IntrinsicSizeNotifier,
    pub(crate) host_router: RuntimeHostRouter,
    pub(crate) memory_pressure: Arc<MemoryPressureHub>,
    pub(crate) memory_pressure_sink: Arc<SurfaceMemoryPressureSink>,
    pub(crate) _memory_pressure_reg: MemoryTrimRegistration,
    pub(crate) pair_connected: Arc<AtomicBool>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) owner_thread: std::thread::ThreadId,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) started_at: std::time::Instant,
    #[cfg(target_arch = "wasm32")]
    pub(crate) legacy_now_ms: AtomicU64,
    pub(crate) poisoned: AtomicBool,
    pub(crate) destroyed: AtomicBool,
    pub(crate) owner_torn_down: AtomicBool,
    pub(crate) inner: UnsafeCell<RuntimeInner>,
}

/// `!Send` and session-bound resources extracted from `RuntimeInner` under the owner-thread
/// `SceneLock` write guard so they are always dropped on the owner thread even if another thread
/// transiently retains an upgraded `Arc<SurfaceRuntimeCore>` via `SurfaceRuntimeRef`.
pub(crate) struct OwnerTeardownResources {
    old_attachment: Option<crate::module::ModuleAttachmentGuard>,
    old_app: Option<Box<dyn RuntimeApp>>,
    old_binding: Option<crate::host_router::OwnerBindingHandle>,
    old_direct: Option<crate::direct::DirectSurfaceBinding>,
    old_pair: Option<PairSession>,
    old_scene: Option<nativeview_layout::LaidOutScene<nativeview_layout::DynLayoutEngine>>,
    old_keyed_measure_hooks: Vec<crate::state::KeyedLeafHookEntry>,
    old_interceptors: crate::input::RuntimeInterceptorChain,
    old_default_actions: crate::input::RuntimeDefaultActionChain,
}

const OWNER_DROP_WAIT_TIMEOUT: core::time::Duration = core::time::Duration::from_secs(5);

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
        if self.owner_torn_down.load(Ordering::Acquire) {
            return;
        }
        let inner = self.inner.get_mut();
        // Unregister from any `RuntimeModule` before tearing down the app.
        drop(inner.module_attachment.take());
        unbind_and_drop_app_with_direct(
            inner.take_app(),
            inner.host_binding.take(),
            inner.direct_binding.take(),
            &self.host_router,
        );
        if let Some(mut pair) = inner.pair.take() {
            pair.shutdown();
        }
    }
}

impl SurfaceRuntimeCore {
    /// Extracts all `!Send` and session-bound resources out of `inner` while the caller holds
    /// an exclusive `SceneLock` write guard on `self.owner_thread`.
    ///
    /// # Safety
    /// Caller must hold an active exclusive write lock on `self.lock` on `self.owner_thread`.
    pub(crate) unsafe fn take_owner_resources_locked(&self) -> OwnerTeardownResources {
        // SAFETY: Caller holds exclusive write lock on `self.lock` on `self.owner_thread`.
        let inner = unsafe { &mut *self.inner.get() };
        inner.remove_app_tick_hooks();
        let old_attachment = inner.module_attachment.take();
        let old_app = inner.take_app();
        let old_binding = inner.host_binding.take();
        let old_direct = inner.direct_binding.take();
        let old_pair = inner.pair.take();
        if let Some(ref pair) = old_pair {
            pair.disable_wake();
        }
        inner.state.invalidate_published_view();
        inner.state.metrics.pair_connected = 0;
        let old_scene = inner.state.scene.take();
        let old_keyed_measure_hooks = std::mem::take(&mut inner.state.keyed_measure_hooks);
        let old_interceptors = std::mem::replace(
            &mut inner.state.input_interceptors,
            crate::input::RuntimeInterceptorChain::new(),
        );
        let old_default_actions = std::mem::replace(
            &mut inner.state.default_actions,
            crate::input::RuntimeDefaultActionChain::new(),
        );
        self.owner_torn_down.store(true, Ordering::Release);
        OwnerTeardownResources {
            old_attachment,
            old_app,
            old_binding,
            old_direct,
            old_pair,
            old_scene,
            old_keyed_measure_hooks,
            old_interceptors,
            old_default_actions,
        }
    }

    /// Drops resources extracted by [`Self::take_owner_resources_locked`] strictly outside
    /// `self.lock` on the owner thread.
    pub(crate) fn drop_owner_resources(&self, mut res: OwnerTeardownResources) {
        drop(res.old_attachment);
        unbind_and_drop_app_with_direct(
            res.old_app,
            res.old_binding,
            res.old_direct,
            &self.host_router,
        );
        if let Some(mut pair) = res.old_pair.take() {
            pair.shutdown();
            self.pair_connected.store(false, Ordering::Release);
            let _ = self.wake.take_pending();
        }
        drop(res.old_scene);
        drop(res.old_keyed_measure_hooks);
        drop(res.old_interceptors);
        drop(res.old_default_actions);
    }

    /// Tears down all `!Send` fields on the owner thread under `self.lock`'s write guard so a
    /// background thread temporarily holding an upgraded `Arc<SurfaceRuntimeCore>` can never drop
    /// `!Send` `RuntimeApp` or `LaidOutScene` off-thread.
    pub(crate) fn teardown_on_owner_thread(&self) {
        if self.owner_torn_down.load(Ordering::Acquire) {
            return;
        }
        if self.check_owner_thread().is_err() {
            return;
        }
        let Some(write_guard) = self.lock.write_guard_timeout(OWNER_DROP_WAIT_TIMEOUT) else {
            return;
        };
        // SAFETY: `write_guard` grants exclusive write access on `self.owner_thread`.
        let res = unsafe { self.take_owner_resources_locked() };
        drop(write_guard);
        self.drop_owner_resources(res);
    }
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

    pub(crate) fn pair_connect_shared(&self, uri: &str, token: &str) -> Result<(), RuntimeError> {
        if !WIRE_PAIRING_SUPPORTED {
            self.check_not_poisoned()?;
            self.check_owner_thread()?;
            return Err(RuntimeError::Unsupported(
                "nativeview-runtime built without wire pairing support",
            ));
        }
        self.check_not_poisoned()?;
        self.check_owner_thread()?;
        let mut validated = Some(PairSession::validate_and_parse(uri, token)?);
        let (was_non_empty, old_pair, old_app, old_binding, old_direct) = self.with_write(|inner| {
            let was_non_empty = inner.has_non_empty_scene();
            if let Some(existing) = inner.pair.take() {
                existing.disable_wake();
                inner.reset_for_app_change();
                inner.state.needs_render = false;
                inner.state.needs_publish = false;
                inner.state.metrics.pair_connected = 0;
                return Ok((was_non_empty, Some(existing), None, None, None));
            }
            let Some(parsed) = validated.take() else {
                return Err(RuntimeError::InvalidArg("invalid pairing URI"));
            };
            self.pair_connected.store(false, Ordering::Release);
            let _ = self.wake.take_pending();
            let session = PairSession::spawn_parsed(
                parsed,
                self.surface_id,
                Arc::clone(&self.wake),
                Arc::clone(&self.pair_connected),
            )?;
            let old_app = inner.take_app();
            let old_binding = inner.host_binding.take();
            let old_direct = inner.direct_binding.take();
            drop(inner.module_attachment.take());
            inner.state.active_host_owner_tag = 0;
            inner.reset_for_app_change();
            inner.state.needs_render = false;
            inner.state.needs_publish = false;
            inner.state.metrics.pair_connected = 0;
            inner.pair = Some(session);
            Ok((was_non_empty, None, old_app, old_binding, old_direct))
        })?;
        unbind_and_drop_app_with_direct(old_app, old_binding, old_direct, &self.host_router);
        if let Some(mut old) = old_pair {
            old.shutdown();
            self.pair_connected.store(false, Ordering::Release);
            let _ = self.wake.take_pending();
            let Some(parsed) = validated.take() else {
                return Err(RuntimeError::InvalidArg("invalid pairing URI"));
            };
            self.with_write(|inner| {
                let session = PairSession::spawn_parsed(
                    parsed,
                    self.surface_id,
                    Arc::clone(&self.wake),
                    Arc::clone(&self.pair_connected),
                )?;
                inner.pair = Some(session);
                Ok(())
            })?;
        }
        if was_non_empty {
            self.intrinsic_size.notify();
        }
        Ok(())
    }

    pub(crate) fn pair_disconnect_shared(&self) -> Result<(), RuntimeError> {
        if !WIRE_PAIRING_SUPPORTED {
            self.check_not_poisoned()?;
            self.check_owner_thread()?;
            return Err(RuntimeError::Unsupported(
                "nativeview-runtime built without wire pairing support",
            ));
        }
        let (was_non_empty, old_pair) = self.with_write(|inner| {
            let old_pair = inner.pair.take();
            inner.state.metrics.pair_connected = 0;
            let was_non_empty = if let Some(ref pair) = old_pair {
                pair.disable_wake();
                let had_scene = inner.has_non_empty_scene();
                inner.reset_for_app_change();
                inner.state.needs_render = false;
                inner.state.needs_publish = false;
                had_scene
            } else {
                false
            };
            Ok((was_non_empty, old_pair))
        })?;
        if let Some(mut pair) = old_pair {
            pair.shutdown();
            self.pair_connected.store(false, Ordering::Release);
            let _ = self.wake.take_pending();
        }
        if was_non_empty {
            self.intrinsic_size.notify();
        }
        Ok(())
    }

    #[inline]
    pub(crate) fn pair_is_connected(&self) -> bool {
        if self.poisoned.load(Ordering::Acquire) || self.is_destroyed() {
            return false;
        }
        self.pair_connected.load(Ordering::Acquire)
    }

    pub(crate) fn detach_app_shared(&self) -> Result<(), RuntimeError> {
        let (was_non_empty, old_app, old_binding, old_direct, old_attachment) =
            self.with_write(|inner| {
                let was_non_empty = inner.app.is_some() && inner.has_non_empty_scene();
                let old_app = inner.take_app();
                let old_binding = inner.host_binding.take();
                let old_direct = inner.direct_binding.take();
                let old_attachment = inner.module_attachment.take();
                if old_app.is_some() {
                    inner.state.active_host_owner_tag = 0;
                    inner.reset_for_app_change();
                    inner.state.needs_render = false;
                    inner.state.needs_publish = false;
                }
                Ok((was_non_empty, old_app, old_binding, old_direct, old_attachment))
            })?;
        drop(old_attachment);
        unbind_and_drop_app_with_direct(old_app, old_binding, old_direct, &self.host_router);
        if was_non_empty {
            self.intrinsic_size.notify();
        }
        Ok(())
    }

    pub(crate) fn set_props_shared(&self, props: NvPropsRef<'_>) -> Result<bool, RuntimeError> {
        let changed = self.with_write(|inner| {
            let changed = with_app(inner, "app does not support props (NV_IFACE_COMPONENT)", |app| {
                app.set_props(props)
            })?;
            inner.state.needs_render |= changed;
            Ok(changed)
        })?;
        if changed {
            self.wake.trigger();
        }
        Ok(changed)
    }

    pub(crate) fn metrics(&self) -> Result<NvRuntimeMetrics, RuntimeError> {
        self.check_not_poisoned()?;
        let _guard = self.lock.read_guard().ok_or(RuntimeError::SceneBusy)?;
        // SAFETY: `read_guard()` prevents concurrent writes to `inner` while `overlay_live_metrics`
        // reads `&self` atomics.
        let inner = unsafe { &*self.inner.get() };
        let mut m = inner.state.metrics;
        if let Some(pair) = inner.pair.as_ref() {
            pair.overlay_live_metrics(&mut m);
        } else {
            m.pair_connected = u32::from(self.pair_is_connected());
        }
        Ok(m)
    }
}

/// Weak, non-owning handle to a [`SurfaceRuntime`] control block.
///
/// Allows host controllers (such as a Companion shell router) to drive atomic app switching,
/// pairing, props updates, and wakeups on a host-owned [`SurfaceRuntime`] without raw-pointer
/// lifetime hazards: if the underlying runtime is destroyed first, operations fail cleanly with
/// [`RuntimeError::Poisoned`].
#[derive(Clone)]
pub struct SurfaceRuntimeRef {
    core: Weak<SurfaceRuntimeCore>,
    surface_id: SurfaceId,
}

impl SurfaceRuntimeRef {
    #[inline]
    pub(crate) fn from_core(core: &Arc<SurfaceRuntimeCore>) -> Self {
        Self {
            core: Arc::downgrade(core),
            surface_id: core.surface_id,
        }
    }

    /// Creates a weak [`SurfaceRuntimeRef`] from a live C ABI [`NvRuntimeHandle`].
    ///
    /// Returns `None` if `handle` is null or already destroyed.
    ///
    /// # Safety
    /// If non-null, `handle` must point to a live `SurfaceRuntime` allocated by
    /// `NvRuntimeApi::create` that remains alive for the duration of this call.
    pub unsafe fn from_raw_handle(handle: NvRuntimeHandle) -> Option<Self> {
        if handle.is_null() {
            return None;
        }
        // SAFETY: Caller guarantees `handle` is a live `SurfaceRuntime` for this call.
        let rt = unsafe { &*(handle.cast::<SurfaceRuntime>()) };
        if rt.core.is_destroyed() {
            return None;
        }
        Some(Self::from_core(&rt.core))
    }

    #[inline]
    fn upgrade(&self) -> Result<Arc<SurfaceRuntimeCore>, RuntimeError> {
        let core = self.core.upgrade().ok_or(RuntimeError::Poisoned)?;
        core.check_not_poisoned()?;
        Ok(core)
    }

    /// Surface identifier of the referenced runtime.
    #[inline]
    #[must_use]
    pub const fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    /// Returns `true` if the underlying [`SurfaceRuntime`] is still alive and unpoisoned.
    #[inline]
    #[must_use]
    pub fn is_alive(&self) -> bool {
        self.core
            .upgrade()
            .is_some_and(|c| !c.is_destroyed() && !c.poisoned.load(Ordering::Acquire))
    }

    /// Atomically attaches `app` onto the referenced surface (owner thread only).
    pub fn attach_app(&self, app: Box<dyn RuntimeApp>) -> Result<(), RuntimeError> {
        self.upgrade()?.attach_app_with_module_guard(app, None)
    }

    /// Detaches any active app from the referenced surface (owner thread only).
    pub fn detach_app(&self) -> Result<(), RuntimeError> {
        self.upgrade()?.detach_app_shared()
    }

    /// Connects the referenced surface to a live `nv://pair` session (owner thread only).
    pub fn pair_connect(&self, uri: &str, token: &str) -> Result<(), RuntimeError> {
        self.upgrade()?.pair_connect_shared(uri, token)
    }

    /// Disconnects any active pairing session on the referenced surface (owner thread only).
    pub fn pair_disconnect(&self) -> Result<(), RuntimeError> {
        self.upgrade()?.pair_disconnect_shared()
    }

    /// Returns whether an embedded pairing session is currently connected (cross-thread safe).
    #[inline]
    #[must_use]
    pub fn pair_is_connected(&self) -> bool {
        self.core
            .upgrade()
            .is_some_and(|c| c.pair_is_connected())
    }

    /// Forwards host props to the currently attached app (owner thread only).
    pub fn set_props(&self, props: NvPropsRef<'_>) -> Result<bool, RuntimeError> {
        self.upgrade()?.set_props_shared(props)
    }

    /// Triggers a coalesced host redraw wakeup (cross-thread safe).
    #[inline]
    pub fn wake(&self) {
        if let Some(core) = self.core.upgrade()
            && !core.is_destroyed()
        {
            core.wake.trigger();
        }
    }

    /// Returns a snapshot of [`NvRuntimeMetrics`] (cross-thread safe).
    pub fn metrics(&self) -> Result<NvRuntimeMetrics, RuntimeError> {
        self.upgrade()?.metrics()
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::{Arc, Barrier, Mutex};
    use std::thread::{self, ThreadId};

    use nativeview_abi::{FrameId, SurfaceId};
    use nativeview_engine::Viewport;

    use crate::app::{AppFrame, RuntimeApp};
    use crate::surface::SurfaceRuntime;

    /// `!Send` app (contains `Rc<Cell<_>>`) that records which thread dropped it.
    struct OwnerThreadDropApp {
        _not_send: Rc<Cell<u32>>,
        dropped_on: Arc<Mutex<Option<ThreadId>>>,
    }

    impl RuntimeApp for OwnerThreadDropApp {
        fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
            AppFrame::Clean
        }

        fn dispatch_events(&mut self, _events: nativeview_abi::ValidatedEvents<'_>) -> bool {
            false
        }
    }

    impl Drop for OwnerThreadDropApp {
        fn drop(&mut self) {
            *self.dropped_on.lock().expect("lock") = Some(thread::current().id());
        }
    }

    #[test]
    fn non_send_app_drops_on_owner_thread_even_when_bg_holds_upgraded_core() {
        let owner_tid = thread::current().id();
        let dropped_on = Arc::new(Mutex::new(None));
        let mut rt = SurfaceRuntime::new(SurfaceId::new(7, 0), Viewport::default());
        rt.attach_app(Box::new(OwnerThreadDropApp {
            _not_send: Rc::new(Cell::new(42)),
            dropped_on: Arc::clone(&dropped_on),
        }))
        .expect("attach");

        let weak_ref = rt.weak_ref();
        let held_core = Arc::clone(&rt.core);
        let bg_ready = Arc::new(Barrier::new(2));
        let owner_dropped = Arc::new(Barrier::new(2));

        let bg_ready_clone = Arc::clone(&bg_ready);
        let owner_dropped_clone = Arc::clone(&owner_dropped);
        let bg = thread::spawn(move || {
            // Simulate concurrent `SurfaceRuntimeRef::metrics` / `wake` holding an upgraded Arc.
            assert!(weak_ref.metrics().is_ok());
            bg_ready_clone.wait();
            // Wait until the owner thread finishes dropping `SurfaceRuntime`.
            owner_dropped_clone.wait();
            // Final `Arc<SurfaceRuntimeCore>` now drops on this non-owner thread.
            drop(held_core);
            assert!(!weak_ref.is_alive());
        });

        bg_ready.wait();
        drop(rt);
        // App MUST already have been dropped on the owner thread BEFORE `bg` drops `held_core`.
        assert_eq!(
            *dropped_on.lock().expect("lock"),
            Some(owner_tid),
            "!Send RuntimeApp must drop on owner thread during SurfaceRuntime::drop"
        );
        owner_dropped.wait();
        bg.join().expect("bg thread");
    }
}
