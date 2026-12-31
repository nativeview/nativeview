//! Direct zero-serialization [`nativeview_engine::RuntimeApp`] adapter ([`ReactiveRuntimeApp`])
//! over [`ReactiveSurface`], wiring [`HostProps`], [`HostEventEmitter`], [`HostCommands`],
//! [`DirectHostHandle`], [`DirectEventBus`], [`ReactiveTraitStore`], `StateSlab` snapshots /
//! 3-way hot-reload staging, and coalesced [`WakeBridge`] wakeups.

mod trait_impl;

use core::task::Waker;
use std::sync::Arc;

use nativeview_abi::{
    ColorScheme, DecodeError, EventBatchBuf, FrameId, NodeId, NvDirectHostEnv, SurfaceId,
    TimestampUs, ValidatedEvents,
};
use nativeview_engine::{
    AppFrame, AppWake, BackendApplyStats, BackendError, PersistenceError, RuntimeApp, StateFile,
    StateSaveOutcome, StoreBackend, WakeBridge, WakeCallback,
};
use nativeview_interop::traits::reactive::{
    dispatch_window_events, provide_root_trait_store_in_scope, ReactiveTraitStore,
};
use nativeview_interop::traits::{
    ContainerSize, HighContrast, HostToolkit, KeyboardInsets, RealizedTables, ReducedMotion,
    SafeAreaInsets, ScaleFactor, TextScale, TraitStore,
};
use nativeview_reactive::{
    in_scope, provide_context_in_scope, HydrationReport, ScopeId, SlabConflictPolicy, SnapshotError,
    WaitForWork,
};
use nativeview_store::ChangeSet;
use nativeview_view::{ReactiveSurface, View};

use crate::direct_host::{provide_root_direct_host, DirectEventBus, DirectHostHandle};
use crate::host_bridge::{HostCommands, HostEventEmitter, HostProps};

/// Hosts a [`ReactiveSurface`] directly inside any `SurfaceRuntime` (or standalone loop) with
/// zero `NV02` wire serialization, coalesced [`WakeBridge`] wakeups, reactive [`HostProps`],
/// [`HostEventEmitter`], [`HostCommands`], `NV_IFACE_DIRECT_HOST = 6`, `SERVICE_WINDOW` inset
/// trait updates, and `StateSlab` snapshots / Tier-2 hot-reload staging.
pub struct ReactiveRuntimeApp {
    // Declared FIRST so dropping `ReactiveRuntimeApp` silences zombie async task wakers
    // BEFORE `surface` drops.
    pub(super) wake: AppWake,
    pub(super) surface: ReactiveSurface,
    pub(super) has_external_wake_bridge: bool,
    pub(super) host_props: HostProps,
    pub(super) event_emitter: HostEventEmitter,
    pub(super) host_commands: HostCommands,
    pub(super) traits: ReactiveTraitStore,
    pub(super) direct_host: DirectHostHandle,
    pub(super) direct_events: DirectEventBus,
    pub(super) emitted_drain: EventBatchBuf,
    pub(super) state_scratch: Vec<u8>,
    pub(super) last_state_error: Option<SnapshotError>,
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
                let traits = ReactiveTraitStore::new_root(TraitStore::for_current_host());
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

    /// Answers a question of DevTools running in the host, which loaded this app as a library.
    ///
    /// An app with its own [`nativeview_engine::NvApp`] forwards [`nativeview_engine::NvApp::inspect`]
    /// here, like `apply_hot_patch`. Without the `devtools` feature the answer is empty.
    #[cfg_attr(not(feature = "devtools"), allow(unused_variables))]
    pub fn inspect(&self, query: &[u8]) -> Vec<u8> {
        #[cfg(feature = "devtools")]
        let reply = nativeview_engine::devtools::answer_app_query(
            query,
            |nodes, fields| self.surface.origins_of(nodes, fields),
            || self.surface.reactivity_graph_wire(),
            |req| self.surface.component_page(req),
        );
        #[cfg(not(feature = "devtools"))]
        let reply = Vec::new();
        reply
    }

    /// Returns the [`SurfaceId`] owned by this application adapter.
    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.surface.surface_id()
    }

    /// Borrows the underlying [`ReactiveSurface`].
    #[inline]
    pub fn surface(&self) -> &ReactiveSurface {
        &self.surface
    }

    /// Mutably borrows the underlying [`ReactiveSurface`].
    #[inline]
    pub fn surface_mut(&mut self) -> &mut ReactiveSurface {
        &mut self.surface
    }

    /// Runs `f` inside this surface's `ReactiveRuntime` with [`ScopeId::ROOT`] active.
    #[inline]
    pub fn in_root_scope<R>(&self, f: impl FnOnce() -> R) -> R {
        self.surface.in_root_scope(f)
    }

    /// Borrows the coalesced [`WakeBridge`] driving async wakeup notifications.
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

    /// Borrows the reactive [`HostProps`] store bound to this surface.
    #[inline]
    pub fn host_props(&self) -> &HostProps {
        &self.host_props
    }

    /// Borrows the outbound [`HostEventEmitter`] queue bound to this surface.
    #[inline]
    pub fn event_emitter(&self) -> &HostEventEmitter {
        &self.event_emitter
    }

    /// Borrows the inbound [`HostCommands`] FIFO queue bound to this surface.
    #[inline]
    pub fn host_commands(&self) -> &HostCommands {
        &self.host_commands
    }

    /// Borrows the reactive [`ReactiveTraitStore`] holding window insets and text scale.
    #[inline]
    pub fn traits(&self) -> &ReactiveTraitStore {
        &self.traits
    }

    /// Updates the ambient [`ColorScheme`] trait (`Light` / `Dark`) inside this surface's reactive
    /// runtime, returning `true` when the value changed.
    pub fn set_color_scheme(&self, scheme: ColorScheme) -> bool {
        let traits = &self.traits;
        self.surface
            .run_in_runtime(|| traits.set::<ColorScheme>(scheme))
    }

    /// Updates the ambient [`nativeview_interop::DeviceTier`] trait (`Constrained` / `Standard` /
    /// `High`) inside this surface's reactive runtime, returning `true` when the value changed.
    pub fn set_device_tier(&self, tier: nativeview_interop::DeviceTier) -> bool {
        let traits = &self.traits;
        self.surface
            .run_in_runtime(|| traits.set::<nativeview_interop::DeviceTier>(tier))
    }

    /// Updates the ambient [`nativeview_interop::Printing`] trait inside this surface's reactive
    /// runtime, returning `true` when the value changed.
    pub fn set_printing(&self, printing: bool) -> bool {
        let traits = &self.traits;
        self.surface.run_in_runtime(|| traits.set::<nativeview_interop::Printing>(printing))
    }

    /// Updates the ambient [`HighContrast`] trait inside this surface's reactive runtime,
    /// returning `true` when the value changed.
    pub fn set_high_contrast(&self, high_contrast: bool) -> bool {
        let traits = &self.traits;
        self.surface
            .run_in_runtime(|| traits.set::<HighContrast>(high_contrast))
    }

    /// Updates the ambient display scale factor ([`ScaleFactor`]) inside this surface's reactive
    /// runtime, ignoring non-finite or non-positive values and returning `true` when changed.
    pub fn set_scale_factor(&self, dpr: f32) -> bool {
        if !dpr.is_finite() || dpr <= 0.0 {
            return false;
        }
        let clamped = dpr.clamp(0.25, 16.0);
        let traits = &self.traits;
        self.surface
            .run_in_runtime(|| traits.set::<ScaleFactor>(clamped))
    }

    /// Updates the ambient dynamic text scale ([`TextScale`], clamped to `[0.5, 3.5]`) inside this
    /// surface's reactive runtime, ignoring non-finite or non-positive values and returning `true`
    /// when changed.
    pub fn set_text_scale(&self, scale: f32) -> bool {
        if !scale.is_finite() || scale <= 0.0 {
            return false;
        }
        let clamped = TextScale::sanitize(scale);
        let traits = &self.traits;
        self.surface
            .run_in_runtime(|| traits.set::<TextScale>(clamped))
    }

    /// Borrows the [`DirectHostHandle`] for synchronous direct host-service calls.
    #[inline]
    pub fn direct_host(&self) -> &DirectHostHandle {
        &self.direct_host
    }

    /// Borrows the [`DirectEventBus`] delivering host service events to subscribers.
    #[inline]
    pub fn direct_events(&self) -> &DirectEventBus {
        &self.direct_events
    }

    /// Returns the most recent [`SnapshotError`] recorded during state snapshot restore, if any.
    #[inline]
    pub fn last_state_error(&self) -> Option<SnapshotError> {
        self.last_state_error
    }

    /// Returns the `StateSlab` [`HydrationReport`] summarizing adopted, mismatched, and missing slots.
    #[inline]
    pub fn hydration_report(&self) -> HydrationReport {
        self.surface.with_state_slab(nativeview_reactive::StateSlab::hydration_report)
    }

    /// Transfers all live host traits (`BuiltinTraits`, `RealizedTables`, `Printing`, plus unset
    /// viewport `ContainerSize`/`SizeClass`), bound `NvDirectHostEnv`, and retained `DirectEventBus`
    /// snapshots from `prev` into this freshly built app before mount so state-restore rebuilds
    /// preserve host bindings cleanly without aliasing `NvDirectHostEnv`.
    pub fn inherit_host_state_from(&mut self, prev: &mut Self) {
        use nativeview_interop::traits::{
            BrowserViewportAlignment, BuiltinTraits, CanHover, DeviceFormFactor,
            DisplayCornerRadii, DisplayCutout, HasHardwareKeyboard, Locale, PlatformOs,
            PointerKind, TraitOverrides, UiDensity,
        };
        let prev_env = prev.traits.peek_environment();
        let BuiltinTraits {
            platform_os, device_form_factor, host_toolkit, size_class: _, vertical_size_class: _,
            container_size, orientation: _, safe_area, keyboard_insets, scale_factor, pointer_kind,
            can_hover, has_hardware_keyboard, color_scheme, reduced_motion, high_contrast,
            text_scale, ui_density, locale, device_tier, display_cutout, display_corners,
            browser_viewport_alignment,
        } = *prev_env.builtins();
        let cur = self.traits.peek::<ContainerSize>();
        let valid_vp = |c: ContainerSize| c.width.is_finite() && c.height.is_finite() && c.width > 0.0 && c.height > 0.0;
        let mut overrides = TraitOverrides::new();
        overrides.set::<PlatformOs>(platform_os);
        overrides.set::<DeviceFormFactor>(device_form_factor);
        overrides.set::<HostToolkit>(host_toolkit);
        overrides.set::<SafeAreaInsets>(safe_area);
        overrides.set::<KeyboardInsets>(keyboard_insets);
        overrides.set::<ScaleFactor>(scale_factor);
        overrides.set::<PointerKind>(pointer_kind);
        overrides.set::<CanHover>(can_hover);
        overrides.set::<HasHardwareKeyboard>(has_hardware_keyboard);
        overrides.set::<ColorScheme>(color_scheme);
        overrides.set::<ReducedMotion>(reduced_motion);
        overrides.set::<HighContrast>(high_contrast);
        overrides.set::<TextScale>(text_scale);
        overrides.set::<UiDensity>(ui_density);
        overrides.set::<Locale>(locale);
        overrides.set::<nativeview_interop::DeviceTier>(device_tier);
        overrides.set::<DisplayCutout>(display_cutout);
        overrides.set::<DisplayCornerRadii>(display_corners);
        overrides.set::<BrowserViewportAlignment>(browser_viewport_alignment);
        overrides.set::<RealizedTables>(prev.traits.peek::<RealizedTables>());
        overrides.set::<nativeview_interop::Printing>(prev.traits.peek::<nativeview_interop::Printing>());
        let traits = &self.traits;
        self.surface.run_in_runtime(|| {
            traits.apply_overrides(&overrides);
            if !valid_vp(cur) && valid_vp(container_size) {
                let _ = traits.update_viewport(container_size.width, container_size.height);
            }
        });
        self.direct_host.take_env_from(&prev.direct_host);
        self.direct_events.copy_retained_from(&prev.direct_events);
    }

    /// Scans `batch` for canonical `SERVICE_WINDOW` push records (insets, host environment),
    /// updating `self.traits()` and returning `(traits_changed, has_other)`.
    pub fn dispatch_window_events(&self, batch: &[u8]) -> (bool, bool) {
        if batch.is_empty() {
            return (false, false);
        }
        let traits = &self.traits;
        self.surface.run_in_runtime(|| {
            match dispatch_window_events(batch, traits) {
                Some(d) => (d.any_trait_changed, d.has_other_records),
                None => (false, true),
            }
        })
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

    /// Reconciles `frame_id` and returns a borrowed `NV02` slice valid until the next frame.
    #[inline]
    pub fn render_nv02_slice(&mut self, frame_id: FrameId) -> &[u8] {
        self.clear_internal_wake_pending();
        self.surface.render_nv02_slice(frame_id)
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

    /// Returns the sorted set of split chunk IDs mounted on this app's surface.
    #[inline]
    #[must_use]
    pub fn mounted_split_chunks(&self) -> &std::collections::BTreeSet<&'static str> {
        self.surface.mounted_split_chunks()
    }

    /// Drains any pending lazy backend extensions queued during reconciliation into `backend`.
    #[inline]
    pub fn flush_pending_extensions<B: StoreBackend>(&mut self, backend: &mut B) -> usize {
        self.surface.flush_pending_extensions(backend)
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
        self.surface.flush_pending_extensions(backend);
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

    /// Updates the root [`ReducedMotion`] trait surgically from OS/browser appearance events.
    pub fn set_reduced_motion(&mut self, reduced: bool) -> bool {
        let traits = &self.traits;
        self.surface
            .run_in_runtime(|| traits.set::<ReducedMotion>(reduced))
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

    /// [`RuntimeApp::dispatch_events`] offering each surface-level `nv.custom` command to
    /// `on_command` first (inside the reactive runtime; `true`: handled, not queued in
    /// [`HostCommands`]). A root `LayoutEvent::Layout` updates the root trait store's viewport.
    pub fn dispatch_events_with_commands(
        &mut self,
        events: ValidatedEvents<'_>,
        mut on_command: impl FnMut(&mut ReactiveSurface, &str, &[u8]) -> bool,
    ) -> bool {
        if events.is_empty() {
            return false;
        }
        let mut command_dirty = false;
        let mut traits_dirty = false;
        for ev in events.iter() {
            if ev.is_custom() && ev.node().raw() == 0 {
                let (name, data) = (ev.custom_name(), ev.custom_data());
                let handled = {
                    let _enter = self.surface.runtime().enter();
                    on_command(&mut self.surface, name, data)
                };
                if !handled {
                    self.push_host_command(name, data);
                }
                command_dirty = true;
            } else if ev.is_viewport() {
                let (w, h) = (ev.width(), ev.height());
                if w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0 {
                    let traits = &self.traits;
                    let rt = self.surface.runtime();
                    traits_dirty |= self.surface.run_in_runtime(|| {
                        let mask = traits.update_viewport(w, h);
                        mask.any_changed() && rt.has_dirty_work()
                    });
                }
            }
        }
        let surface_dirty = self.surface.dispatch_events(events);
        command_dirty || traits_dirty || surface_dirty
    }
}
