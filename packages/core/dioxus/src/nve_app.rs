//! Zero-boilerplate [`nve_engine::NveApp`] adapter ([`DioxusSurfaceApp`]) for exporting any
//! [`DioxusSurface`] app over `nve_engine::export_nve_app!` with full `NVE_IFACE_HOST = 5`
//! window insets, `NVE_IFACE_DIRECT_HOST = 6` (`DirectHostHandle` + `LocalAsyncTable` +
//! `DirectEventBus`), `NVE_SIG1` signal snapshots/hydration, and Tier-1 hot-patching wired out of
//! the box.

use std::collections::VecDeque;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use dioxus_core::ScopeId;
use dioxus_signals::{Signal, WritableExt};
use nve_abi::{
    BinValueView, DecodeError, EventBatchBuf, FrameId, HostServiceId, NodeId, NveDirectHostEnv,
    NveGestureDisposition, NveHostCallbacks, NveIntrinsicSize, NvePropsRef, NveSizeConstraints,
    NveValueTree, SurfaceId, TimestampUs, ValidatedEvents,
};
use nve_engine::{BackendApplyStats, BackendError, HotPatchMsg, NveApp, StoreBackend};

use crate::runtime_app::{HostEventEmitter, HostProps, track_rev_signal};
use crate::surface::DioxusSurface;

type CommandQueue = Arc<Mutex<VecDeque<(String, Vec<u8>)>>>;

/// Reactive queue of host-dispatched imperative component commands (surface-level `nve.custom`
/// events targeting `NodeId(0)`), provided in `ScopeId::ROOT` by [`DioxusSurfaceApp`].
#[derive(Clone, Default)]
pub struct HostCommands {
    queue: CommandQueue,
    revision: Arc<AtomicU64>,
    rev_signal: Option<Signal<u64>>,
}

impl HostCommands {
    pub(crate) fn new_reactive(owner_scope: ScopeId) -> Self {
        Self {
            queue: Arc::new(Mutex::new(VecDeque::new())),
            revision: Arc::new(AtomicU64::new(0)),
            rev_signal: Some(Signal::new_in_scope(0, owner_scope)),
        }
    }

    pub fn revision(&self) -> u64 {
        track_rev_signal(self.rev_signal);
        self.revision.load(Ordering::Acquire)
    }

    pub(crate) fn push(&self, name: &str, payload: &[u8]) {
        {
            let mut guard = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            guard.push_back((name.to_owned(), payload.to_vec()));
        }
        let rev = self.revision.fetch_add(1, Ordering::Release) + 1;
        if let Some(mut sig) = self.rev_signal {
            sig.set(rev);
        }
    }

    /// Drains all pending host-dispatched commands in FIFO order and subscribes the active scope
    /// to future command arrivals.
    pub fn drain(&self) -> Vec<(String, Vec<u8>)> {
        track_rev_signal(self.rev_signal);
        let mut guard = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        guard.drain(..).collect()
    }
}

/// Default intrinsic size calculation shared by [`DioxusAppSpec`] and [`crate::DioxusMultiSurfaceApp`].
#[inline]
pub(crate) fn default_measure_surface(
    _surface: &mut DioxusSurface,
    constraints: NveSizeConstraints,
) -> NveIntrinsicSize {
    nve_engine::default_measure_constraints(constraints)
}

/// Shared `NVE_SIG1` signal snapshot helper used by [`DioxusSurfaceApp`] and [`crate::DioxusMultiSurfaceNveApp`].
pub(crate) fn snapshot_surface_state<'a>(
    surface: &DioxusSurface,
    scratch: &'a mut Vec<u8>,
) -> &'a [u8] {
    scratch.clear();
    if !surface.has_snapshot_signals() {
        return &[];
    }
    if let Ok(bytes) = surface.snapshot_signals() {
        *scratch = bytes;
    }
    scratch.as_slice()
}

/// Blueprint implemented by pure-Dioxus apps exported through [`DioxusSurfaceApp`] +
/// `nve_engine::export_nve_app!`.
///
/// Only [`Self::create_surface`] is required; optional layout hooks (`measure`, `hit_test`) carry
/// sensible defaults.
pub trait DioxusAppSpec: Sized + 'static {
    /// Constructs the root [`DioxusSurface`] for `surface_id`.
    fn create_surface(surface_id: SurfaceId) -> DioxusSurface;

    /// Optional intrinsic size override (defaults to clamping `constraints.max_*` / `min_*`).
    fn measure(surface: &mut DioxusSurface, constraints: NveSizeConstraints) -> NveIntrinsicSize {
        default_measure_surface(surface, constraints)
    }

    /// Optional hit-test disposition override (defaults to [`NveGestureDisposition::Claim`]).
    fn hit_test(
        surface: &mut DioxusSurface,
        _x: f32,
        _y: f32,
        _pointer_phase: u8,
    ) -> NveGestureDisposition {
        let _ = surface;
        NveGestureDisposition::Claim
    }

    /// Optional imperative host command hook invoked for surface-level `nve.custom` events
    /// (`node == NodeId(0)`). Return `true` to mark the surface dirty for re-render.
    fn on_command(_surface: &mut DioxusSurface, _name: &str, _payload: &[u8]) -> bool {
        false
    }
}

/// Reusable [`NveApp`] wrapper around [`DioxusSurface`] forwarding every lifecycle hook
/// (`render`, `dispatch_events`, `set_props`, `drain_emitted_events`, `apply_hot_patch`,
/// `snapshot_state`/`restore_state`, `dispatch_host_events` window insets, and
/// `NVE_IFACE_DIRECT_HOST = 6` `bind_direct_host`/`dispatch_direct_completion`/
/// `dispatch_direct_event`) uniformly.
pub struct DioxusSurfaceApp<S: DioxusAppSpec> {
    surface: DioxusSurface,
    mounted: bool,
    host_props: HostProps,
    event_emitter: HostEventEmitter,
    host_commands: HostCommands,
    emitted_drain: EventBatchBuf,
    state_scratch: Vec<u8>,
    _spec: PhantomData<fn() -> S>,
}

impl<S: DioxusAppSpec> DioxusSurfaceApp<S> {
    #[inline]
    pub fn surface(&self) -> &DioxusSurface {
        &self.surface
    }

    #[inline]
    pub fn surface_mut(&mut self) -> &mut DioxusSurface {
        &mut self.surface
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

    /// Decodes a compact binary `NveBinValue` map (`props_bin`) and applies it through
    /// [`NveApp::set_props`]. Empty slices are treated as an empty props map.
    pub fn set_props_binary(&mut self, props_bin: &[u8]) -> Result<bool, DecodeError> {
        if props_bin.is_empty() {
            return Ok(self.set_props(NvePropsRef::EMPTY));
        }
        let view = BinValueView::parse(props_bin)?;
        let tree = NveValueTree::new(view);
        let map = tree.as_value_ref().as_map().unwrap_or(NvePropsRef::EMPTY);
        Ok(self.set_props(map))
    }

    /// Dispatches a named host imperative command with optional `NveBinValue` payload bytes.
    pub fn dispatch_command_binary(&mut self, command_name: &str, payload_bin: &[u8]) -> bool {
        let mut batch = EventBatchBuf::new();
        batch.push_custom(
            self.surface.surface_id(),
            NodeId::NULL,
            TimestampUs(0),
            command_name,
            payload_bin,
        );
        self.dispatch_events(batch.as_validated())
    }

    /// Drains outbound custom events emitted via [`HostEventEmitter`] and invokes `f(name, data)`
    /// for each custom event in order.
    pub fn drain_emitted_custom_events(&mut self, mut f: impl FnMut(&str, &[u8])) {
        let drained = self.drain_emitted_events();
        for ev in drained.iter() {
            if ev.is_custom() {
                f(ev.custom_name(), ev.custom_data());
            }
        }
    }

    /// Reconciles and commits directly into `backend` with zero wire serialization.
    pub fn commit_to<B: StoreBackend>(
        &mut self,
        frame_id: FrameId,
        backend: &mut B,
    ) -> Result<BackendApplyStats, BackendError> {
        self.mounted = true;
        self.surface.commit_to(frame_id, backend)
    }
}

impl<S: DioxusAppSpec> NveApp for DioxusSurfaceApp<S> {
    fn create(surface_id: SurfaceId) -> Self {
        let mut surface = S::create_surface(surface_id);
        let event_emitter = HostEventEmitter::new(surface_id);
        let (host_props, host_commands) = surface.in_root_scope(|| {
            let props = HostProps::new_reactive(ScopeId::ROOT);
            let commands = HostCommands::new_reactive(ScopeId::ROOT);
            dioxus_core::provide_context(props.clone());
            dioxus_core::provide_context(event_emitter.clone());
            dioxus_core::provide_context(commands.clone());
            (props, commands)
        });
        Self {
            surface,
            mounted: false,
            host_props,
            event_emitter,
            host_commands,
            emitted_drain: EventBatchBuf::new(),
            state_scratch: Vec::new(),
            _spec: PhantomData,
        }
    }

    fn render(&mut self, frame_id: FrameId) -> &[u8] {
        self.mounted = true;
        self.surface.render_nve2_slice(frame_id)
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut command_dirty = false;
        for ev in events.iter() {
            if ev.is_custom() && ev.node().raw() == 0 {
                let name = ev.custom_name();
                let data = ev.custom_data();
                let cmds = &self.host_commands;
                self.surface.in_root_scope(|| cmds.push(name, data));
                let _ = S::on_command(&mut self.surface, name, data);
                if self.mounted {
                    self.surface.vdom.mark_dirty(ScopeId::APP);
                }
                command_dirty = true;
            }
        }
        let surface_dirty = self.surface.dispatch_events(events);
        command_dirty || surface_dirty
    }

    fn set_props(&mut self, props: NvePropsRef<'_>) -> bool {
        let host_props = &self.host_props;
        let changed = self
            .surface
            .in_root_scope(|| host_props.replace_from_props(props));
        if changed && self.mounted {
            self.surface.vdom.mark_dirty(ScopeId::APP);
        }
        changed
    }

    fn drain_emitted_events(&mut self) -> ValidatedEvents<'_> {
        self.event_emitter.drain_into(&mut self.emitted_drain);
        self.emitted_drain.as_validated()
    }

    fn take_close_request(&mut self) -> bool {
        self.surface.take_close_request()
    }

    fn measure(&mut self, constraints: NveSizeConstraints) -> NveIntrinsicSize {
        S::measure(&mut self.surface, constraints)
    }

    fn hit_test(&mut self, x: f32, y: f32, pointer_phase: u8) -> NveGestureDisposition {
        S::hit_test(&mut self.surface, x, y, pointer_phase)
    }

    fn apply_hot_patch(&mut self, patch: &HotPatchMsg) -> bool {
        self.surface.apply_hot_patch(patch)
    }

    fn snapshot_state(&mut self) -> &[u8] {
        snapshot_surface_state(&self.surface, &mut self.state_scratch)
    }

    fn restore_state(&mut self, state: &[u8]) {
        if !state.is_empty() {
            let _ = self.surface.hydrate_signals(state);
        }
    }

    fn bind_host(&mut self, callbacks: Option<NveHostCallbacks>) {
        self.surface.bind_host(callbacks);
    }

    fn dispatch_host_events(&mut self, batch: &[u8]) -> bool {
        self.surface.dispatch_window_inset_events(batch).0
    }

    fn bind_direct_host(&mut self, env: Option<NveDirectHostEnv>) {
        self.surface.bind_direct_host(env);
    }

    fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        self.surface
            .dispatch_direct_completion(local_req_id, status, payload)
    }

    fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        self.surface
            .dispatch_direct_event(service_id, event_id, flags, payload)
    }
}
