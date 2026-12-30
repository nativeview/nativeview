//! Zero-boilerplate [`nativeview_engine::NvApp`] adapter ([`ReactiveSurfaceApp`]) for exporting
//! any [`ReactiveSurface`] app over `nativeview_engine::export_nv_app!` with full host props,
//! outbound event emission, imperative commands, `StateSlab` snapshots/hydration, `SERVICE_WINDOW`
//! inset traits, `NV_IFACE_DIRECT_HOST = 6`, and optional Tier-1 hot patching.

use core::marker::PhantomData;
use core::task::Waker;

use nativeview_abi::{
    DecodeError, FrameId, HostServiceId, NvDirectHostEnv, NvGestureDisposition, NvHostCallbacks,
    NvIntrinsicSize, NvPropsRef, NvSizeConstraints, SurfaceId, ValidatedEvents,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::{
    BackendApplyStats, BackendError, HotPatchMsg, NvApp, RuntimeApp, StoreBackend,
};
use nativeview_reactive::{SlabConflictPolicy, SnapshotError};
use nativeview_view::ReactiveSurface;

use crate::host_bridge::{HostCommands, HostEventEmitter, HostProps};
use crate::runtime_app::ReactiveRuntimeApp;

/// Blueprint implemented by reactive NativeView apps exported through [`ReactiveSurfaceApp`] +
/// `nativeview_engine::export_nv_app!`.
///
/// Only [`Self::create_surface`] is required; layout, hit-test, imperative command, and prop-change
/// hooks carry clean defaults.
pub trait ReactiveAppSpec: Sized + 'static {
    /// Constructs the root [`ReactiveSurface`] for `surface_id`.
    fn create_surface(surface_id: SurfaceId) -> ReactiveSurface;

    /// Optional intrinsic size override (defaults to clamping `constraints.max_*` / `min_*`).
    fn measure(
        _surface: &mut ReactiveSurface,
        constraints: NvSizeConstraints,
    ) -> NvIntrinsicSize {
        nativeview_engine::default_measure_constraints(constraints)
    }

    /// Optional hit-test disposition override (defaults to [`NvGestureDisposition::Claim`]).
    fn hit_test(
        _surface: &mut ReactiveSurface,
        _x: f32,
        _y: f32,
        _pointer_phase: u8,
    ) -> NvGestureDisposition {
        NvGestureDisposition::Claim
    }

    /// Optional imperative host command hook invoked for surface-level `nv.custom` events
    /// (`node == NodeId::NULL`). Return `true` when handled directly (skips queuing in
    /// [`HostCommands`]); return `false` to enqueue in [`HostCommands`].
    fn on_command(_surface: &mut ReactiveSurface, _name: &str, _payload: &[u8]) -> bool {
        false
    }

    /// Optional hook invoked outside render whenever [`HostProps`] changes.
    fn on_props_changed(_surface: &mut ReactiveSurface, _props: &HostProps) {}

    /// Registers the app's own frame tick hooks on `surface`'s runtime (e.g.
    /// `nativeview_motion::install_tick_hooks` with the surface's `MotionValues`), inside the
    /// surface's reactive runtime; see `NvApp::install_tick_hooks`.
    fn install_tick_hooks(_surface: &mut ReactiveSurface, _hooks: &mut nativeview_engine::TickHookRegistrar<'_>) {}
}

/// Reusable [`NvApp`] wrapper around [`ReactiveRuntimeApp`] forwarding every C ABI lifecycle hook
/// (`render`, `dispatch_events`, `poll_work`, `set_props`, `drain_emitted_events`,
/// `apply_hot_patch`, `snapshot_state` / `restore_state`, `bind_host`, `dispatch_host_events`, and
/// `NV_IFACE_DIRECT_HOST = 6`) uniformly.
pub struct ReactiveSurfaceApp<S: ReactiveAppSpec> {
    inner: ReactiveRuntimeApp,
    _spec: PhantomData<fn() -> S>,
}

impl<S: ReactiveAppSpec> ReactiveSurfaceApp<S> {
    /// Borrows the underlying [`ReactiveRuntimeApp`].
    #[inline]
    pub fn runtime_app(&self) -> &ReactiveRuntimeApp {
        &self.inner
    }

    /// Mutably borrows the underlying [`ReactiveRuntimeApp`].
    #[inline]
    pub fn runtime_app_mut(&mut self) -> &mut ReactiveRuntimeApp {
        &mut self.inner
    }

    /// Borrows the underlying [`ReactiveSurface`].
    #[inline]
    pub fn surface(&self) -> &ReactiveSurface {
        self.inner.surface()
    }

    /// Mutably borrows the underlying [`ReactiveSurface`].
    #[inline]
    pub fn surface_mut(&mut self) -> &mut ReactiveSurface {
        self.inner.surface_mut()
    }

    /// Borrows the reactive [`HostProps`] store bound to this surface.
    #[inline]
    pub fn host_props(&self) -> &HostProps {
        self.inner.host_props()
    }

    /// Borrows the outbound [`HostEventEmitter`] queue bound to this surface.
    #[inline]
    pub fn event_emitter(&self) -> &HostEventEmitter {
        self.inner.event_emitter()
    }

    /// Borrows the inbound [`HostCommands`] FIFO queue bound to this surface.
    #[inline]
    pub fn host_commands(&self) -> &HostCommands {
        self.inner.host_commands()
    }

    /// Applies validated binary `NvBinValue` map bytes directly to [`HostProps`] with zero
    /// intermediate `NvValueTree` allocation, invoking [`ReactiveAppSpec::on_props_changed`] on
    /// change.
    pub fn set_props_binary(&mut self, props_bin: &[u8]) -> Result<bool, DecodeError> {
        let changed = self.inner.set_props_binary(props_bin)?;
        if changed {
            let props = self.inner.host_props().clone();
            let _enter = self.inner.surface().runtime().enter();
            S::on_props_changed(self.inner.surface_mut(), &props);
        }
        Ok(changed)
    }

    /// Dispatches a named host imperative command with optional `NvBinValue` payload bytes.
    pub fn dispatch_command_binary(&mut self, command_name: &str, payload_bin: &[u8]) -> bool {
        let mut batch = nativeview_abi::EventBatchBuf::with_capacity(
            1,
            command_name.len().saturating_add(payload_bin.len()),
        );
        batch.push_custom(
            self.inner.surface_id(),
            nativeview_abi::NodeId::NULL,
            nativeview_abi::TimestampUs(0),
            command_name,
            payload_bin,
        );
        self.dispatch_events(batch.as_validated())
    }

    /// Drains outbound custom events emitted via [`HostEventEmitter`] and invokes `f(name, data)`.
    pub fn drain_emitted_custom_events(&mut self, mut f: impl FnMut(&str, &[u8])) {
        self.drain_emitted_events()
            .iter()
            .filter(|ev| ev.is_custom())
            .for_each(|ev| f(ev.custom_name(), ev.custom_data()));
    }

    /// Stages a pre-mount 3-way Tier-2 hot-reload merge before Frame-0 render.
    #[inline]
    pub fn stage_hot_reload(
        &mut self,
        base: Option<&[u8]>,
        archived: &[u8],
        policy: SlabConflictPolicy,
    ) -> Result<(), SnapshotError> {
        self.inner.stage_hot_reload(base, archived, policy)
    }

    /// Reconciles and commits directly into `backend` with zero wire serialization.
    #[inline]
    pub fn commit_to<B: StoreBackend>(
        &mut self,
        frame_id: FrameId,
        backend: &mut B,
    ) -> Result<BackendApplyStats, BackendError> {
        self.inner.commit_to(frame_id, backend)
    }
}

impl<S: ReactiveAppSpec> NvApp for ReactiveSurfaceApp<S> {
    fn create(surface_id: SurfaceId) -> Self {
        Self {
            inner: ReactiveRuntimeApp::new(S::create_surface(surface_id)),
            _spec: PhantomData,
        }
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        self.inner.clear_internal_wake_pending();
        self.inner.surface_mut().render_nv02_slice(frame_id)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        self.inner.dispatch_events_with_commands(events, S::on_command)
    }

    fn tick(&mut self, now_ms: u64) -> bool {
        self.inner.tick(now_ms)
    }

    fn tick_demand(&self, now_ms: u64) -> TickDemand {
        self.inner.tick_demand(now_ms)
    }

    fn install_tick_hooks(&mut self, hooks: &mut nativeview_engine::TickHookRegistrar<'_>) {
        let _enter = self.inner.surface().runtime().enter();
        S::install_tick_hooks(self.inner.surface_mut(), hooks);
    }

    fn take_close_request(&mut self) -> bool {
        self.inner.take_close_request()
    }

    fn take_key_outcome(&mut self) -> nativeview_abi::KeyOutcome {
        self.inner.take_key_outcome()
    }

    fn take_default_prevented(&mut self) -> bool {
        self.inner.take_default_prevented()
    }

    fn set_gesture_settings(&mut self, settings: nativeview_abi::NvGestureSettings) {
        self.inner.set_gesture_settings(settings);
    }

    fn drain_pointer_capture_requests(
        &mut self,
        sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest),
    ) {
        self.inner.drain_pointer_capture_requests(sink);
    }

    fn poll_work(&mut self, waker: &Waker) -> bool {
        self.inner.poll_work(waker)
    }

    fn notify_memory_pressure(&mut self, level: nativeview_abi::MemoryPressureLevel) {
        self.inner.surface_mut().notify_memory_pressure(level);
    }

    fn set_host_text_measurer(&mut self, measurer: Option<nativeview_engine::HostTextMeasurer>) {
        self.inner.set_host_text_measurer(measurer);
    }

    fn measure(&mut self, constraints: NvSizeConstraints) -> NvIntrinsicSize {
        let _enter = self.inner.surface().runtime().enter();
        S::measure(self.inner.surface_mut(), constraints)
    }

    fn hit_test(&mut self, x: f32, y: f32, pointer_phase: u8) -> NvGestureDisposition {
        let _enter = self.inner.surface().runtime().enter();
        S::hit_test(self.inner.surface_mut(), x, y, pointer_phase)
    }

    fn set_props(&mut self, props: NvPropsRef<'_>) -> bool {
        let changed = self.inner.set_props(props).unwrap_or(false);
        if changed {
            let host_props = self.inner.host_props().clone();
            let _enter = self.inner.surface().runtime().enter();
            S::on_props_changed(self.inner.surface_mut(), &host_props);
        }
        changed
    }

    fn drain_emitted_events(&mut self) -> ValidatedEvents<'_> {
        self.inner
            .drain_emitted_events()
            .unwrap_or(ValidatedEvents::EMPTY)
    }

    fn apply_hot_patch(&mut self, patch: &HotPatchMsg) -> bool {
        self.inner.apply_hot_patch(patch).unwrap_or(false)
    }

    fn snapshot_state(&mut self) -> &[u8] {
        self.inner.snapshot_state().unwrap_or(&[])
    }

    fn restore_state(&mut self, state: &[u8]) {
        let _ = self.inner.restore_state(state);
    }

    fn inspect(&self, query: &[u8]) -> Vec<u8> {
        self.inner.inspect(query)
    }

    fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        self.inner.bind_host(callbacks);
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        self.inner.dispatch_host_events(batch)
    }

    fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) {
        self.inner.bind_direct_host(env);
    }

    fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        self.inner
            .dispatch_direct_completion(local_req_id, status, payload)
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        self.inner
            .dispatch_direct_event(service_id, event_id, flags, payload)
    }

    fn set_color_scheme(&mut self, scheme: nativeview_abi::ColorScheme) -> bool {
        self.inner.set_color_scheme(scheme)
    }

    fn set_scale_factor(&mut self, dpr: f32) -> bool {
        self.inner.set_scale_factor(dpr)
    }
}
