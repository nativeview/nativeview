//! Direct zero-serialization [`nativeview_engine::RuntimeApp`] adapter ([`ReactiveRuntimeApp`])
//! over [`ReactiveSurface`], wiring [`HostProps`], [`HostEventEmitter`], [`HostCommands`],
//! [`DirectHostHandle`], [`DirectEventBus`], [`ReactiveTraitStore`], `StateSlab` snapshots /
//! 3-way hot-reload staging, and coalesced [`WakeBridge`] wakeups.

use core::task::Waker;
use std::sync::Arc;

use nativeview_abi::{
    DecodeError, EventBatchBuf, FrameId, HostServiceId, NodeId, NvBufferSlice, NvDirectHostEnv,
    NvHostCallbacks, NvPropsRef, SurfaceId, TimestampUs, ValidatedEvents,
    METHOD_WINDOW_REQUEST_FRAME, SERVICE_WINDOW,
};
use nativeview_engine::{
    AppFrame, AppWake, BackendApplyStats, BackendError, CapabilityUnsupported, HotPatchMsg,
    PersistenceError, RuntimeApp, StateFile, StateSaveOutcome, StoreBackend, WakeBridge,
    WakeCallback,
};
use nativeview_interop::traits::reactive::{
    dispatch_window_inset_events, provide_root_trait_store_in_scope, ReactiveTraitStore,
};
use nativeview_interop::traits::{TextScale, TraitStore};
use nativeview_reactive::{
    in_scope, provide_context_in_scope, HydrationReport, ScopeId, SlabConflictPolicy, SnapshotError,
    WaitForWork,
};
use nativeview_store::{ChangeSet, NodeStore};
use nativeview_view::{ReactiveSurface, View};

use crate::direct_host::{provide_root_direct_host, DirectEventBus, DirectHostHandle};
use crate::host_bridge::{HostCommands, HostEventEmitter, HostProps};

/// Provenance-preserving wrapper for an opaque C host context pointer passed to
/// `NvHostCallbacks::invoke(SERVICE_WINDOW, METHOD_WINDOW_REQUEST_FRAME)`.
#[derive(Clone, Copy)]
struct SendOpaquePtr(*mut core::ffi::c_void);

// SAFETY: The embedding host guarantees `host_ctx` is valid for thread-safe
// `METHOD_WINDOW_REQUEST_FRAME` calls until `bind_host(None)` or `Drop`, both of which
// synchronize with any in-flight callback via `WakeBridge::clear_sink()`.
unsafe impl Send for SendOpaquePtr {}
// SAFETY: Same host lifecycle and `WakeBridge::clear_sink()` synchronization guarantee as `Send`.
unsafe impl Sync for SendOpaquePtr {}

/// Hosts a [`ReactiveSurface`] directly inside any `SurfaceRuntime` (or standalone loop) with
/// zero `NV02` wire serialization, coalesced [`WakeBridge`] wakeups, reactive [`HostProps`],
/// [`HostEventEmitter`], [`HostCommands`], `NV_IFACE_DIRECT_HOST = 6`, `SERVICE_WINDOW` inset
/// trait updates, and `StateSlab` snapshots / Tier-2 hot-reload staging.
pub struct ReactiveRuntimeApp {
    // Declared FIRST so dropping `ReactiveRuntimeApp` silences zombie async task wakers
    // BEFORE `surface` drops.
    wake: AppWake,
    surface: ReactiveSurface,
    has_external_wake_bridge: bool,
    host_props: HostProps,
    event_emitter: HostEventEmitter,
    host_commands: HostCommands,
    traits: ReactiveTraitStore,
    direct_host: DirectHostHandle,
    direct_events: DirectEventBus,
    emitted_drain: EventBatchBuf,
    state_scratch: Vec<u8>,
    last_state_error: Option<SnapshotError>,
}

impl ReactiveRuntimeApp {
    /// Wraps an existing [`ReactiveSurface`], installing all host-bridge contexts into
    /// [`ScopeId::ROOT`] and wiring `SharedAtomBridge` wakes into the app's [`WakeBridge`].
    #[must_use]
    pub fn new(surface: ReactiveSurface) -> Self {
        let surface_id = surface.surface_id();
        let wake = AppWake::new();
        let bridge_for_shared = Arc::clone(wake.bridge());
        surface.set_wake_sink(Arc::new(move || {
            bridge_for_shared.trigger();
        }));

        let event_emitter = HostEventEmitter::new(surface_id);
        let direct_events = DirectEventBus::new();
        let (host_props, host_commands, traits, direct_host) = surface.run_in_runtime(|| {
            in_scope(ScopeId::ROOT, || {
                let props = HostProps::new_reactive(ScopeId::ROOT);
                let cmds = HostCommands::new_reactive(ScopeId::ROOT);
                let traits = ReactiveTraitStore::new_root(TraitStore::new());
                let direct_host = DirectHostHandle::new_in_scope(ScopeId::ROOT);
                provide_context_in_scope(ScopeId::ROOT, props.clone());
                provide_context_in_scope(ScopeId::ROOT, event_emitter.clone());
                provide_context_in_scope(ScopeId::ROOT, cmds.clone());
                provide_root_trait_store_in_scope(ScopeId::ROOT, traits.clone());
                provide_root_direct_host(ScopeId::ROOT, direct_host.clone(), direct_events.clone());
                (props, cmds, traits, direct_host)
            })
        });

        Self {
            wake,
            surface,
            has_external_wake_bridge: false,
            host_props,
            event_emitter,
            host_commands,
            traits,
            direct_host,
            direct_events,
            emitted_drain: EventBatchBuf::new(),
            state_scratch: Vec::new(),
            last_state_error: None,
        }
    }

    /// Convenience constructor building a [`ReactiveSurface`] directly from a root [`View`] factory.
    #[must_use]
    pub fn from_view<V: View + 'static>(
        surface_id: SurfaceId,
        root: impl FnOnce() -> V + 'static,
    ) -> Self {
        Self::new(ReactiveSurface::new(surface_id, root))
    }

    /// Injects an additional typed context value into [`ScopeId::ROOT`] before initial mount.
    #[must_use]
    pub fn with_context<C: Clone + 'static>(self, value: C) -> Self {
        self.surface.run_in_runtime(|| {
            provide_context_in_scope(ScopeId::ROOT, value);
        });
        self
    }

    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.surface.surface_id()
    }

    #[inline]
    pub fn surface(&self) -> &ReactiveSurface {
        &self.surface
    }

    #[inline]
    pub fn surface_mut(&mut self) -> &mut ReactiveSurface {
        &mut self.surface
    }

    #[inline]
    pub fn wake_bridge(&self) -> &Arc<WakeBridge> {
        self.wake.bridge()
    }

    /// Installs a coalesced host wake callback on this app's internal [`WakeBridge`] (blocking
    /// until any in-flight invocation of a prior sink returns — zero UAF).
    ///
    /// No-ops once an external [`WakeBridge`] has been installed via
    /// [`RuntimeApp::install_wake_bridge`] so host runtime sinks are never clobbered.
    #[inline]
    pub fn set_wake_sink(&self, cb: WakeCallback) {
        if self.has_external_wake_bridge {
            return;
        }
        self.wake.bridge().set_sink(cb);
    }

    /// Clears the installed internal host wake sink, synchronizing with any in-flight callback.
    ///
    /// No-ops once an external [`WakeBridge`] has been installed via
    /// [`RuntimeApp::install_wake_bridge`].
    #[inline]
    pub fn clear_wake_sink(&self) {
        if self.has_external_wake_bridge {
            return;
        }
        self.wake.bridge().clear_sink();
    }

    /// Clears the internal [`WakeBridge`]'s coalesced `pending` latch when no external
    /// `SurfaceRuntime` owns wake draining (`cdylib`, `MultiSurface`, or standalone loops).
    #[inline]
    pub(crate) fn clear_internal_wake_pending(&self) {
        if !self.has_external_wake_bridge {
            let _ = self.wake.bridge().take_pending();
        }
    }

    #[inline]
    pub fn host_props(&self) -> &HostProps {
        &self.host_props
    }

    #[inline]
    pub fn event_emitter(&self) -> &HostEventEmitter {
        &self.event_emitter
    }

    #[inline]
    pub fn host_commands(&self) -> &HostCommands {
        &self.host_commands
    }

    #[inline]
    pub fn traits(&self) -> &ReactiveTraitStore {
        &self.traits
    }

    #[inline]
    pub fn direct_host(&self) -> &DirectHostHandle {
        &self.direct_host
    }

    #[inline]
    pub fn direct_events(&self) -> &DirectEventBus {
        &self.direct_events
    }

    #[inline]
    pub fn last_state_error(&self) -> Option<SnapshotError> {
        self.last_state_error
    }

    #[inline]
    pub fn hydration_report(&self) -> HydrationReport {
        self.surface.with_state_slab(nativeview_reactive::StateSlab::hydration_report)
    }

    /// Convenience alias for [`RuntimeApp::render_frame`].
    #[inline]
    pub fn frame(&mut self, frame_id: FrameId) -> AppFrame<'_> {
        self.render_frame(frame_id)
    }

    /// Reconciles pending reactive effects and returns the resulting [`ChangeSet`].
    #[inline]
    pub fn reconcile(&mut self, frame_id: FrameId) -> &ChangeSet {
        self.clear_internal_wake_pending();
        self.surface.reconcile_frame(frame_id)
    }

    /// Polls ready async tasks and `SharedAtomBridge` drain hooks against `waker` without opening
    /// a `NodeStore` transaction.
    #[inline]
    pub fn poll_work(&mut self, waker: &Waker) -> bool {
        self.clear_internal_wake_pending();
        self.surface.poll_work(waker)
    }

    /// Strictly arm-only, cancellation-safe future resolving when work becomes available.
    #[inline]
    pub fn wait_for_work(&self) -> WaitForWork {
        self.surface.wait_for_work()
    }

    /// Reconciles and commits directly into `backend` with zero wire serialization.
    #[inline]
    pub fn commit_to<B: StoreBackend>(
        &mut self,
        frame_id: FrameId,
        backend: &mut B,
    ) -> Result<BackendApplyStats, BackendError> {
        let (_, stats) = self.commit_to_timed(frame_id, backend)?;
        Ok(stats)
    }

    /// Timed variant of [`Self::commit_to`] returning `(reconcile_us, stats)`.
    #[inline]
    pub fn commit_to_timed<B: StoreBackend>(
        &mut self,
        frame_id: FrameId,
        backend: &mut B,
    ) -> Result<(u64, BackendApplyStats), BackendError> {
        self.clear_internal_wake_pending();
        #[cfg(not(target_arch = "wasm32"))]
        let t_rec = std::time::Instant::now();
        let _ = self.surface.reconcile_frame(frame_id);
        #[cfg(not(target_arch = "wasm32"))]
        let reconcile_us = t_rec.elapsed().as_micros() as u64;
        #[cfg(target_arch = "wasm32")]
        let reconcile_us = 0u64;
        let stats = backend.commit(self.surface.store(), self.surface.last_changes())?;
        Ok((reconcile_us, stats))
    }

    /// Binds or unbinds `NV_IFACE_DIRECT_HOST = 6`, returning `true` when the bound env changed.
    pub fn bind_direct_host_sync(&mut self, env: Option<NvDirectHostEnv>) -> bool {
        let direct_host = self.direct_host.clone();
        let direct_events = self.direct_events.clone();
        let unbinding = env.is_none();
        self.surface.run_in_runtime(|| {
            in_scope(ScopeId::ROOT, || {
                let had_prev = direct_host.peek_env().is_some();
                let changed = direct_host.bind_in_root_scope(env);
                if unbinding || (had_prev && changed) {
                    direct_events.clear_retained();
                }
                changed
            })
        })
    }

    /// Applies validated binary `NvBinValue` map bytes directly to [`HostProps`] with zero
    /// intermediate `NvValueTree` allocation. Empty slices clear props.
    pub fn set_props_binary(&mut self, props_bin: &[u8]) -> Result<bool, DecodeError> {
        let host_props = &self.host_props;
        self.surface
            .run_in_runtime(|| host_props.replace_from_binary(props_bin))
    }

    /// Dispatches a named surface-level imperative host command (`NodeId::NULL`).
    pub fn dispatch_command_binary(&mut self, command_name: &str, payload_bin: &[u8]) -> bool {
        let mut batch = EventBatchBuf::with_capacity(1, command_name.len() + payload_bin.len());
        batch.push_custom(
            self.surface.surface_id(),
            NodeId::NULL,
            TimestampUs(0),
            command_name,
            payload_bin,
        );
        self.dispatch_events(batch.as_validated())
    }

    /// Updates the root [`TextScale`] trait surgically (sanitized to `[0.5, 3.5]`).
    pub fn set_text_scale(&mut self, scale: f32) -> bool {
        let traits = &self.traits;
        let sanitized = TextScale::sanitize(scale);
        self.surface
            .run_in_runtime(|| traits.set::<TextScale>(sanitized))
    }

    /// Dumps every live `StateSlab` slot verbatim into the internal scratch buffer (reusing capacity).
    pub fn snapshot_all_state(&mut self) -> &[u8] {
        self.state_scratch.clear();
        if self.surface.with_state_slab(|s| s.live_slot_count() == 0) {
            self.last_state_error = None;
            return &[];
        }
        self.surface
            .runtime()
            .dump_all_state_into(&mut self.state_scratch);
        self.last_state_error = None;
        &self.state_scratch
    }

    /// Dumps all non-volatile (`dump_persisted`) `StateSlab` slots into the internal scratch buffer
    /// (reusing capacity and short-circuiting to `&[]` when no persisted slots exist).
    pub fn snapshot_persisted_state(&mut self) -> &[u8] {
        self.state_scratch.clear();
        if self.surface.with_state_slab(|s| s.persisted_slot_count() == 0) {
            self.last_state_error = None;
            return &[];
        }
        self.surface
            .runtime()
            .dump_persisted_state_into(&mut self.state_scratch);
        self.last_state_error = None;
        &self.state_scratch
    }

    /// Validates and restores a `StateSlab` snapshot, staging for Frame-0 adoption pre-mount or
    /// hydrating live slots in place (and notifying reactive subscribers) post-mount.
    pub fn restore_state_checked(&mut self, state: &[u8]) -> Result<(), SnapshotError> {
        if state.is_empty() {
            self.last_state_error = None;
            return Ok(());
        }
        let res = if self.surface.is_mounted() {
            self.surface
                .runtime()
                .hydrate_live_state_snapshot(state)
                .map(|_| ())
        } else {
            self.surface.load_state_snapshot(state)
        };
        match res {
            Ok(()) => {
                self.last_state_error = None;
                Ok(())
            }
            Err(err) => {
                self.last_state_error = Some(err);
                Err(err)
            }
        }
    }

    /// Stages a pre-mount 3-way Tier-2 hot-reload merge against `base` (optional) and `archived`.
    pub fn stage_hot_reload(
        &mut self,
        base: Option<&[u8]>,
        archived: &[u8],
        policy: SlabConflictPolicy,
    ) -> Result<(), SnapshotError> {
        match self.surface.stage_hot_reload(base, archived, policy) {
            Ok(()) => {
                self.last_state_error = None;
                Ok(())
            }
            Err(err) => {
                self.last_state_error = Some(err);
                Err(err)
            }
        }
    }

    /// Atomically saves non-volatile (`dump_persisted`) slots into `file`.
    pub fn save_to_state_file(
        &self,
        file: &mut StateFile,
    ) -> Result<StateSaveOutcome, PersistenceError> {
        self.surface
            .with_state_slab_mut(|slab| slab.save_to_state_file(file))
    }

    /// Loads persisted slots from `file` into this surface's `StateSlab`, staging for Frame-0
    /// pre-mount or hydrating live slots post-mount, quarantining corrupt inner `NVSS` slabs and
    /// recording [`Self::last_state_error`].
    pub fn load_from_state_file(
        &mut self,
        file: &mut StateFile,
    ) -> Result<bool, PersistenceError> {
        let Some(raw) = file.load()? else {
            self.last_state_error = None;
            return Ok(false);
        };
        match self.restore_state_checked(&raw) {
            Ok(()) => Ok(true),
            Err(err) => {
                let _ = file.quarantine_corrupt();
                Err(PersistenceError::Corrupt(err.as_str()))
            }
        }
    }

    pub(crate) fn push_host_command(&mut self, name: &str, data: &[u8]) {
        let cmds = &self.host_commands;
        self.surface.run_in_runtime(|| cmds.push(name, data));
    }
}

impl Drop for ReactiveRuntimeApp {
    fn drop(&mut self) {
        self.surface.clear_wake_sink();
        if !self.has_external_wake_bridge {
            self.wake.bridge().clear_sink();
        }
        let direct_host = self.direct_host.clone();
        let direct_events = self.direct_events.clone();
        self.surface.run_in_runtime(|| {
            in_scope(ScopeId::ROOT, || {
                direct_host.unbind_for_drop();
                direct_events.clear_all();
            });
        });
    }
}

impl RuntimeApp for ReactiveRuntimeApp {
    fn render_frame(&mut self, frame_id: FrameId) -> AppFrame<'_> {
        self.clear_internal_wake_pending();
        let first_mount = !self.surface.is_mounted();
        let _ = self.surface.reconcile_frame(frame_id);
        if !first_mount && self.surface.last_changes().is_empty() {
            return AppFrame::Clean;
        }
        AppFrame::Direct {
            changes: self.surface.last_changes(),
        }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        if events.is_empty() {
            return false;
        }
        let mut command_dirty = false;
        for ev in events.iter() {
            if ev.is_custom() && ev.node().raw() == 0 {
                let cmds = &self.host_commands;
                let name = ev.custom_name();
                let data = ev.custom_data();
                self.surface.run_in_runtime(|| cmds.push(name, data));
                command_dirty = true;
            }
        }
        let surface_dirty = self.surface.dispatch_events(events);
        command_dirty || surface_dirty
    }

    fn take_close_request(&mut self) -> bool {
        self.surface.take_close_request()
    }

    fn take_unconsumed_key(&mut self) -> bool {
        self.surface.take_unconsumed_key()
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        Some(self.surface.store())
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(self.surface.store_mut())
    }

    fn poll_async_work(&mut self) -> bool {
        self.clear_internal_wake_pending();
        self.surface.poll_work(self.wake.waker())
    }

    fn install_wake_bridge(&mut self, wake: Arc<WakeBridge>) -> bool {
        if !self.has_external_wake_bridge {
            self.wake.bridge().clear_sink();
        }
        self.has_external_wake_bridge = true;
        let bridge_for_shared = Arc::clone(&wake);
        self.surface.set_wake_sink(Arc::new(move || {
            bridge_for_shared.trigger();
        }));
        let had_pending = self.wake.install(wake);
        // Re-arm the surface's host waker onto the newly installed WakeBridge so already-parked
        // tasks wake the new bridge instead of the silenced old waker.
        let surface_woken = self
            .surface
            .runtime()
            .surface_waker()
            .arm_waker(self.wake.waker());
        had_pending
            || surface_woken
            || self.surface.shared_bridge().has_dirty()
            || self.surface.runtime().has_dirty_work()
    }

    fn apply_hot_patch(&mut self, patch: &HotPatchMsg) -> Result<bool, CapabilityUnsupported> {
        #[cfg(feature = "hot-reload")]
        {
            Ok(self.surface.enqueue_hot_patch(patch))
        }
        #[cfg(not(feature = "hot-reload"))]
        {
            let _ = patch;
            Err(CapabilityUnsupported)
        }
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> Result<bool, CapabilityUnsupported> {
        let host_props = &self.host_props;
        let changed = self
            .surface
            .run_in_runtime(|| host_props.replace_from_props(props));
        Ok(changed)
    }

    fn drain_emitted_events(&mut self) -> Result<ValidatedEvents<'_>, CapabilityUnsupported> {
        self.event_emitter.drain_into(&mut self.emitted_drain);
        Ok(self.emitted_drain.as_validated())
    }

    fn supports_state(&self) -> bool {
        true
    }

    fn snapshot_state(&mut self) -> Result<&[u8], CapabilityUnsupported> {
        Ok(self.snapshot_all_state())
    }

    fn restore_state(&mut self, state: &[u8]) -> Result<(), CapabilityUnsupported> {
        let _ = self.restore_state_checked(state);
        Ok(())
    }

    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        if self.has_external_wake_bridge {
            return;
        }
        match callbacks.and_then(|cb| cb.invoke.map(|invoke| (cb.host_ctx, invoke))) {
            Some((host_ctx, invoke)) => {
                let host_ctx = SendOpaquePtr(host_ctx);
                self.wake.bridge().set_sink(Arc::new(move || {
                    let host_ctx = host_ctx;
                    let mut out_len = 0usize;
                    // SAFETY: `bind_host(None)` and `Drop` call `clear_sink()`, which acquires
                    // the `WakeBridge` write lock and blocks until any in-flight call returns.
                    unsafe {
                        let _ = invoke(
                            host_ctx.0,
                            SERVICE_WINDOW,
                            METHOD_WINDOW_REQUEST_FRAME,
                            0,
                            NvBufferSlice::EMPTY,
                            core::ptr::null_mut(),
                            0,
                            &mut out_len,
                        );
                    }
                }));
            }
            None => {
                self.wake.bridge().clear_sink();
            }
        }
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        if batch.is_empty() {
            return false;
        }
        let traits = &self.traits;
        self.surface
            .run_in_runtime(|| {
                dispatch_window_inset_events(batch, traits).is_some_and(|d| d.any_trait_changed)
            })
    }

    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
        let _ = self.bind_direct_host_sync(env);
    }

    fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        let direct_host = self.direct_host.clone();
        self.surface.run_in_runtime(|| {
            in_scope(ScopeId::ROOT, || {
                direct_host.complete_in_root_scope(local_req_id, status, payload)
            })
        })
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        let direct_events = self.direct_events.clone();
        self.surface.run_in_runtime(|| {
            in_scope(ScopeId::ROOT, || {
                direct_events.dispatch(service_id, event_id, flags, payload)
            })
        })
    }
}
