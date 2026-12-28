//! Embedding-host hooks on [`SurfaceRuntime`]: native text measurement, surface sizing
//! (`measure_surface`), intrinsic-size invalidation, `RuntimeHostRouter` ingress, and optional
//! app capabilities (props, outbound events, state snapshot/restore, hot patches).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use nativeview_abi::{
    DragPayload, HostRequestId, HostServiceId, NodeId, NvBufferSlice, NvEventBatch,
    NvHostCallbacks, NvHostStatus, NvPropsRef, NvSizeConstraints, NvSurfaceMeasure,
    ValidatedEvents, NV_MEASURE_FLAG_DRY_RUN, NV_MEASURE_FLAG_IDEAL,
};
use nativeview_engine::drag::DragPayloadContributor;
use nativeview_engine::{CapabilityUnsupported, HotPatchMsg};
use nativeview_host_services::HostServiceProvider;
use nativeview_layout::{HeuristicTextMeasurer, LeafHitTestHook, LeafMeasureHook, TextMeasurer};
use nativeview_store::TableSlot;

use crate::app::RuntimeApp;
use crate::builder::RuntimeError;
use crate::host_router::RuntimeHostRouter;
use crate::state::{KeyedLeafHookEntry, LeafMeasureHookFactory, RuntimeInner};
use crate::surface::SurfaceRuntime;

/// Host callback notified outside runtime locks whenever layout-affecting scene mutations
/// invalidate cached intrinsic surface dimensions.
pub type IntrinsicSizeCallback = Arc<dyn Fn() + Send + Sync>;

/// Synchronized intrinsic-size invalidation slot with lock-free idle fast path and synchronous
/// drain on `clear()` / replacement / `destroy`.
pub(crate) struct IntrinsicSizeNotifier {
    installed: AtomicBool,
    sink: RwLock<Option<IntrinsicSizeCallback>>,
}

impl IntrinsicSizeNotifier {
    pub(crate) fn new() -> Self {
        let sink = RwLock::new(None);
        drop(sink.read());
        Self {
            installed: AtomicBool::new(false),
            sink,
        }
    }

    pub(crate) fn set(&self, cb: Option<IntrinsicSizeCallback>) {
        let mut guard = self.sink.write().unwrap_or_else(|e| e.into_inner());
        self.installed.store(cb.is_some(), Ordering::Release);
        *guard = cb;
    }

    pub(crate) fn clear(&self) {
        self.set(None);
    }

    #[inline]
    pub(crate) fn notify(&self) {
        if !self.installed.load(Ordering::Acquire) {
            return;
        }
        // Clone the callback Arc and release the lock BEFORE invoking so a callback that
        // re-entrantly clears or replaces itself on the owner thread never self-deadlocks.
        let cb = {
            let guard = self.sink.read().unwrap_or_else(|e| e.into_inner());
            guard.as_ref().map(Arc::clone)
        };
        if let Some(cb) = cb {
            cb();
        }
    }
}

const VALID_MEASURE_FLAGS: u32 = NV_MEASURE_FLAG_DRY_RUN | NV_MEASURE_FLAG_IDEAL;

/// Runs `f` on the attached app under the write lock, mapping a missing app or capability to
/// [`RuntimeError::Unsupported`].
pub(crate) fn with_app<T>(
    inner: &mut RuntimeInner,
    capability: &'static str,
    f: impl FnOnce(&mut dyn RuntimeApp) -> Result<T, CapabilityUnsupported>,
) -> Result<T, RuntimeError> {
    let app = inner
        .app
        .as_deref_mut()
        .ok_or(RuntimeError::Unsupported("no app attached"))?;
    f(app).map_err(|CapabilityUnsupported| RuntimeError::Unsupported(capability))
}

impl SurfaceRuntime {
    /// Installs a native text measurer (`None` restores [`HeuristicTextMeasurer`]), invalidates
    /// cached measurements, and wakes the host so the next `tick` relayouts and republishes.
    pub fn set_text_measurer(
        &mut self,
        measurer: Option<Arc<dyn TextMeasurer>>,
    ) -> Result<(), RuntimeError> {
        self.set_text_measurer_shared(measurer)
    }

    pub(crate) fn set_text_measurer_shared(
        &self,
        measurer: Option<Arc<dyn TextMeasurer>>,
    ) -> Result<(), RuntimeError> {
        let measurer = measurer.unwrap_or_else(|| Arc::new(HeuristicTextMeasurer));
        let host_measurer = nativeview_engine::HostTextMeasurer::new(Arc::clone(&measurer));
        self.with_write(|inner| {
            if let Some(scene) = inner.state.scene.as_mut() {
                scene.set_text_measurer(measurer);
                inner.state.needs_publish = true;
            }
            if let Some(app) = inner.app.as_deref_mut() {
                app.set_host_text_measurer(Some(host_measurer));
            }
            Ok(())
        })?;
        self.core.intrinsic_size.notify();
        self.core.wake.trigger();
        Ok(())
    }

    /// Registers an intrinsic [`LeafMeasureHook`] for nodes carrying `slot`, invalidates cached
    /// layout measurements, and wakes the host so the next `tick` relayouts and republishes.
    pub fn register_measure_hook(
        &mut self,
        slot: TableSlot,
        hook: Arc<dyn LeafMeasureHook>,
    ) -> Result<bool, RuntimeError> {
        let replaced = self.with_write(|inner| {
            let Some(scene) = inner.state.scene.as_mut() else {
                return Err(RuntimeError::Unsupported(
                    "headless surface has no layout engine",
                ));
            };
            let replaced = scene.register_measure_hook(slot, hook);
            inner.state.needs_publish = true;
            Ok(replaced)
        })?;
        self.core.intrinsic_size.notify();
        self.core.wake.trigger();
        Ok(replaced)
    }

    pub(crate) fn set_keyed_measure_hook_shared(
        &self,
        key: nativeview_abi::Key64,
        make: Option<LeafMeasureHookFactory>,
    ) -> Result<(), RuntimeError> {
        let changed = self.with_write(|inner| {
            let (store, _, state) = inner.split_store_and_state();
            if state.scene.is_none() {
                return Err(RuntimeError::Unsupported(
                    "headless surface has no layout engine",
                ));
            }
            if let Some(pos) = state.keyed_measure_hooks.iter().position(|e| e.key == key) {
                if let Some(make) = make {
                    state.keyed_measure_hooks[pos].make = make;
                } else {
                    state.keyed_measure_hooks.swap_remove(pos);
                }
            } else if let Some(make) = make {
                state.keyed_measure_hooks.push(KeyedLeafHookEntry { key, make });
            } else {
                return Ok(false);
            }
            state.keyed_measure_store_id = 0;
            state.sync_keyed_measure_hooks(store);
            state.needs_publish = true;
            Ok(true)
        })?;
        if changed {
            self.core.intrinsic_size.notify();
            self.core.wake.trigger();
        }
        Ok(())
    }

    /// Registers a [`DragPayloadContributor`] for nodes carrying `slot` on this surface.
    pub fn register_drag_contributor(
        &mut self,
        slot: TableSlot,
        contributor: Arc<dyn DragPayloadContributor>,
    ) -> Result<bool, RuntimeError> {
        self.with_write(|inner| {
            let Some(scene) = inner.state.scene.as_mut() else {
                return Err(RuntimeError::Unsupported(
                    "headless surface has no scene drag registry",
                ));
            };
            Ok(scene.register_drag_contributor(slot, contributor))
        })
    }

    /// Removes any [`DragPayloadContributor`] registered at `slot` on this surface.
    pub fn unregister_drag_contributor(&mut self, slot: TableSlot) -> Result<bool, RuntimeError> {
        self.with_write(|inner| {
            let Some(scene) = inner.state.scene.as_mut() else {
                return Err(RuntimeError::Unsupported(
                    "headless surface has no scene drag registry",
                ));
            };
            Ok(scene.unregister_drag_contributor(slot))
        })
    }

    /// Resolves an internal drag-start [`DragPayload`] for `node` against this surface's
    /// registered [`DragPayloadContributor`]s (explicit non-empty `explicit_data` wins).
    pub fn resolve_internal_drag_payload(
        &self,
        node: NodeId,
        explicit_mime: &str,
        explicit_data: &str,
    ) -> Result<DragPayload, RuntimeError> {
        self.check_not_poisoned()?;
        self.check_owner_thread()?;
        let _guard = self.core.lock.hit_read_guard().ok_or(RuntimeError::SceneBusy)?;
        // SAFETY: Owner-thread affinity and `_guard` serialize reads against mutations.
        let inner = unsafe { &*self.core.inner.get() };
        let Some(scene) = inner.state.scene.as_ref() else {
            return Ok(nativeview_engine::drag::build_internal_drag_payload(
                explicit_mime,
                explicit_data,
            ));
        };
        Ok(scene.resolve_internal_drag_payload(
            inner.active_store(),
            node,
            explicit_mime,
            explicit_data,
        ))
    }

    /// Registers a [`LeafHitTestHook`] for nodes carrying `slot` on this surface.
    pub fn register_hit_test_hook(
        &mut self,
        slot: TableSlot,
        hook: Arc<dyn LeafHitTestHook>,
    ) -> Result<bool, RuntimeError> {
        self.with_write(|inner| {
            let Some(scene) = inner.state.scene.as_mut() else {
                return Err(RuntimeError::Unsupported(
                    "headless surface has no scene hit-test registry",
                ));
            };
            Ok(scene.register_hit_test_hook(slot, hook))
        })
    }

    /// Removes any [`LeafHitTestHook`] registered at `slot` on this surface.
    pub fn unregister_hit_test_hook(&mut self, slot: TableSlot) -> Result<bool, RuntimeError> {
        self.with_write(|inner| {
            let Some(scene) = inner.state.scene.as_mut() else {
                return Err(RuntimeError::Unsupported(
                    "headless surface has no scene hit-test registry",
                ));
            };
            Ok(scene.unregister_hit_test_hook(slot))
        })
    }

    /// Measures the surface under `constraints` and `NV_MEASURE_FLAG_*` bits without mutating
    /// committed viewport, layout rects, or published scene state.
    ///
    /// Delegates to `NV_IFACE_LAYOUT = 2` when the attached app provides one, otherwise runs
    /// [`nativeview_layout::StoreLayoutEngine::measure_root`] against the active `NodeStore`.
    pub fn measure_surface(
        &mut self,
        constraints: NvSizeConstraints,
        flags: u32,
    ) -> Result<NvSurfaceMeasure, RuntimeError> {
        self.measure_surface_shared(constraints, flags)
    }

    pub(crate) fn measure_surface_shared(
        &self,
        constraints: NvSizeConstraints,
        flags: u32,
    ) -> Result<NvSurfaceMeasure, RuntimeError> {
        if flags & !VALID_MEASURE_FLAGS != 0 {
            return Err(RuntimeError::InvalidArg("unknown NV_MEASURE_FLAG bits"));
        }
        if !constraints.min_w.is_finite()
            || constraints.min_w < 0.0
            || !constraints.min_h.is_finite()
            || constraints.min_h < 0.0
            || constraints.max_w.is_nan()
            || constraints.max_w < constraints.min_w
            || constraints.max_h.is_nan()
            || constraints.max_h < constraints.min_h
        {
            return Err(RuntimeError::InvalidArg("invalid NvSizeConstraints"));
        }
        let ideal = (flags & NV_MEASURE_FLAG_IDEAL) != 0;
        self.with_write(|inner| {
            if let Some(app) = inner.app.as_mut()
                && let Some(measured) = app.measure_surface(constraints, flags)
            {
                return Ok(measured);
            }
            let (store, _, state) = inner.split_store_and_state();
            state.sync_keyed_measure_hooks(store);
            Ok(match state.scene.as_mut() {
                Some(scene) => scene.measure_root(store, constraints, ideal),
                None => NvSurfaceMeasure::ZERO,
            })
        })
    }

    /// Registers a callback invoked (outside internal locks) whenever layout-affecting changes
    /// invalidate the surface's intrinsic size, or clears it with `None`.
    pub fn set_intrinsic_size_invalidated_callback(
        &self,
        cb: Option<IntrinsicSizeCallback>,
    ) -> Result<(), RuntimeError> {
        self.set_intrinsic_size_invalidated_callback_shared(cb)
    }

    pub(crate) fn set_intrinsic_size_invalidated_callback_shared(
        &self,
        cb: Option<IntrinsicSizeCallback>,
    ) -> Result<(), RuntimeError> {
        self.check_not_poisoned()?;
        self.check_owner_thread()?;
        self.core.intrinsic_size.set(cb);
        Ok(())
    }

    /// Borrows this surface's runtime-owned [`RuntimeHostRouter`].
    #[inline]
    pub fn host_router(&self) -> &RuntimeHostRouter {
        &self.core.host_router
    }

    /// Installs or clears the host's C-ABI [`NvHostCallbacks`] (`NV_IFACE_HOST = 5`).
    pub fn set_host_callbacks(&mut self, callbacks: Option<NvHostCallbacks>) -> Result<(), RuntimeError> {
        self.set_host_callbacks_shared(callbacks)
    }

    pub(crate) fn set_host_callbacks_shared(
        &self,
        callbacks: Option<NvHostCallbacks>,
    ) -> Result<(), RuntimeError> {
        self.check_not_poisoned()?;
        self.check_owner_thread()?;
        self.core.host_router.set_callbacks(callbacks);
        Ok(())
    }

    /// Installs or clears an in-process Rust [`HostServiceProvider`] backing `NV_IFACE_HOST = 5`.
    pub fn set_host_provider(
        &mut self,
        provider: Option<Arc<dyn HostServiceProvider>>,
    ) -> Result<(), RuntimeError> {
        self.check_not_poisoned()?;
        self.check_owner_thread()?;
        self.core.host_router.set_provider(provider);
        Ok(())
    }

    /// Completes an asynchronous `Pending` host request from ANY thread and triggers `WakeBridge`.
    /// Returns `Ok(true)` when resolved, or `Ok(false)` when stale/unknown (safely dropped).
    pub fn complete_host_request(
        &self,
        request_id: HostRequestId,
        status: NvHostStatus,
        payload: &[u8],
    ) -> Result<bool, RuntimeError> {
        self.check_not_poisoned()?;
        Ok(self.core.host_router.complete_request(request_id, status, payload))
    }

    /// Enqueues an unsolicited host push event from ANY thread and triggers `WakeBridge`.
    pub fn push_host_event(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        payload: &[u8],
    ) -> Result<(), RuntimeError> {
        self.check_not_poisoned()?;
        self.core.host_router.push_event(service_id, event_id, payload);
        Ok(())
    }

    /// Hands the OS reduced-motion preference to the app as a latched `SERVICE_WINDOW` record
    /// (the `ReducedMotion` trait); the latch drops unchanged values and replays it on attach.
    pub(crate) fn push_reduced_motion(&self, reduced: bool) {
        self.core.host_router.push_event(
            HostServiceId(nativeview_abi::NV_SERVICE_WINDOW),
            nativeview_abi::NV_EVENT_WINDOW_REDUCED_MOTION,
            &u32::from(reduced).to_le_bytes(),
        );
    }

    /// Enqueues an inbound host channel message from ANY thread and triggers `WakeBridge`.
    pub fn publish_host_channel(
        &self,
        channel_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> Result<(), RuntimeError> {
        self.check_not_poisoned()?;
        self.core.host_router.publish_channel(channel_id, flags, payload);
        Ok(())
    }

    /// Invokes a host/runtime service from the host side through this surface's
    /// [`RuntimeHostRouter`] (or a registered Direct-FFI wire bridge when no router backend handles
    /// `service_id`).
    ///
    /// # Safety
    /// `request`, `out_buf`, `out_len`, `out_request_id`, and `(on_complete, complete_ctx)` must
    /// satisfy the `NvRuntimeApi::invoke_host_service` C ABI contract.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn invoke_host_service(
        &self,
        owner_tag: u64,
        service_id: HostServiceId,
        method_id: u32,
        request: nativeview_abi::NvBufferSlice,
        out_buf: *mut u8,
        out_cap: usize,
        out_len: *mut usize,
        out_request_id: *mut HostRequestId,
        on_complete: Option<nativeview_abi::NvHostInvokeCompleteFn>,
        complete_ctx: *mut std::ffi::c_void,
    ) -> i32 {
        if self.check_not_poisoned().is_err() {
            return NvHostStatus::Cancelled.as_i32();
        }
        // SAFETY: Forwarded caller contract.
        unsafe {
            self.core.host_router.invoke_from_host(
                owner_tag,
                service_id,
                method_id,
                request,
                out_buf,
                out_cap,
                out_len,
                out_request_id,
                on_complete,
                complete_ctx,
                &self.core.cached_surface_token,
            )
        }
    }

    /// Cancels a single host-side request (`request_id != 0`, matching `owner_tag`) or every
    /// host-side request for `owner_tag` (`request_id == 0`, `owner_tag != 0`).
    pub fn cancel_host_request(&self, owner_tag: u64, request_id: HostRequestId) -> u32 {
        if self.check_not_poisoned().is_err() {
            return 0;
        }
        self.core
            .host_router
            .cancel_host_request(owner_tag, request_id)
    }

    /// Installs or clears the host-side event observer callback on this surface's router.
    pub fn set_host_event_callback(
        &self,
        cb: Option<nativeview_abi::NvHostEventCallbackFn>,
        ctx: *mut std::ffi::c_void,
    ) -> Result<(), RuntimeError> {
        self.check_not_poisoned()?;
        self.core
            .host_router
            .set_event_observer(Some(self.core.surface_id), cb, ctx);
        Ok(())
    }

    /// Completes an in-flight host request transferring an owned [`nativeview_abi::NvOwnedBuf`]
    /// with zero payload copies.
    pub fn complete_host_request_owned(
        &self,
        request_id: HostRequestId,
        status: NvHostStatus,
        payload: nativeview_abi::NvOwnedBuf,
    ) -> Result<bool, RuntimeError> {
        if let Err(err) = self.check_not_poisoned() {
            // SAFETY: Poisoned surface cannot deliver; release owned payload.
            unsafe { payload.release_now() };
            return Err(err);
        }
        Ok(self
            .core
            .host_router
            .complete_request_owned(request_id, status, payload))
    }

    /// Pushes an unsolicited host event backed by [`nativeview_abi::NvSharedBytes`] with zero
    /// copies into the host observer.
    pub fn push_host_event_shared(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        payload: nativeview_abi::NvSharedBytes,
    ) -> Result<(), RuntimeError> {
        self.check_not_poisoned()?;
        self.core
            .host_router
            .push_event_shared(service_id, event_id, payload);
        Ok(())
    }

    /// Forwards one Tier-1 hot patch to the app. `Ok(true)` when the app needs a re-render.
    pub fn apply_hot_patch(&mut self, patch: &HotPatchMsg) -> Result<bool, RuntimeError> {
        self.apply_hot_patch_shared(patch)
    }

    pub(crate) fn apply_hot_patch_shared(&self, patch: &HotPatchMsg) -> Result<bool, RuntimeError> {
        self.render_if_changed(|inner| {
            with_app(inner, "app does not support hot patches (NV_IFACE_DEV)", |app| {
                app.apply_hot_patch(patch)
            })
        })
    }

    /// Forwards embedding-host props to the app. `Ok(true)` when the app needs a re-render.
    pub fn set_props(&mut self, props: NvPropsRef<'_>) -> Result<bool, RuntimeError> {
        self.set_props_shared(props)
    }

    pub(crate) fn set_props_shared(&self, props: NvPropsRef<'_>) -> Result<bool, RuntimeError> {
        self.core.set_props_shared(props)
    }

    /// Drains app-emitted outbound events (borrowed until the next call on `self`).
    pub fn drain_emitted_events(&mut self) -> Result<ValidatedEvents<'_>, RuntimeError> {
        let batch = self.drain_emitted_events_shared()?;
        // SAFETY: The batch views app memory that stays untouched while `&mut self` is held.
        Ok(unsafe { ValidatedEvents::from_raw(batch) })
    }

    /// FFI form: the batch stays valid until the next owner-thread call into the runtime.
    pub(crate) fn drain_emitted_events_shared(&self) -> Result<NvEventBatch, RuntimeError> {
        self.with_write(|inner| {
            with_app(
                inner,
                "app does not emit events (NV_IFACE_COMPONENT)",
                |app| app.drain_emitted_events().map(|events| events.as_raw_batch()),
            )
        })
    }

    /// Serializes app state (borrowed until the next call on `self`).
    pub fn snapshot_state(&mut self) -> Result<&[u8], RuntimeError> {
        let slice = self.snapshot_state_shared()?;
        // SAFETY: The slice borrows app memory that stays untouched while `&mut self` is held.
        Ok(unsafe { slice.try_as_slice() }.unwrap_or(&[]))
    }

    /// FFI form: the slice stays valid until the next owner-thread call into the runtime.
    pub(crate) fn snapshot_state_shared(&self) -> Result<NvBufferSlice, RuntimeError> {
        self.with_write(|inner| {
            with_app(inner, "app does not support state snapshots (NV_IFACE_DEV)", |app| {
                app.snapshot_state().map(NvBufferSlice::from_slice)
            })
        })
    }

    /// Restores a [`Self::snapshot_state`] payload and wakes the host to re-render.
    pub fn restore_state(&mut self, state: &[u8]) -> Result<(), RuntimeError> {
        self.restore_state_shared(state)
    }

    pub(crate) fn restore_state_shared(&self, state: &[u8]) -> Result<(), RuntimeError> {
        self.render_if_changed(|inner| {
            with_app(inner, "app does not support state restore (NV_IFACE_DEV)", |app| {
                app.restore_state(state)
            })?;
            Ok(true)
        })?;
        Ok(())
    }
}
