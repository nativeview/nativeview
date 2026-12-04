//! `DioxusSurface` lifecycle over a single-owner [`NodeStore`], direct zero-copy
//! `commit_to<B: StoreBackend>`, cross-boundary `NV02` encoding (`render_nv02`), signal hydration,
//! and surgical Tier-1 hot-patching.

use std::cell::{Ref, RefCell, RefMut};
use std::rc::Rc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use dioxus_core::{ComponentFunction, Element, ScopeId, VirtualDom};
use nativeview_abi::{FrameId, HostServiceId, NvDirectHostEnv, NvHostCallbacks, SurfaceId};
use nativeview_engine::{BackendApplyStats, BackendError, HotPatchMsg, StoreBackend};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::media::MediaQuery;
use nativeview_tables::tables::{Responsive, ResponsiveRules, ResponsiveRulesView};

use crate::direct_host::{provide_root_direct_host, DirectEventBus, DirectHostHandle};
use crate::shared_atom::{provide_root_shared_atom_bridge, SharedAtomBridge};
use crate::hot_patch::PendingHotPatchQueue;
use crate::signal_archive::{
    provide_root_signal_registry, HydrationReport, SignalArchiveError, SignalRegistry,
    SignalRegistryHandle,
};
use crate::traits::{
    provide_root_trait_store, KeyboardInsets, ReactiveTraitStore, SafeAreaInsets, TextScale,
    TraitStore,
};
mod query;

use crate::writer::NvMutationWriter;

#[cfg(not(target_arch = "wasm32"))]
struct FrameTimer(Instant);

#[cfg(not(target_arch = "wasm32"))]
impl FrameTimer {
    fn start() -> Self {
        Self(Instant::now())
    }

    fn elapsed_us(&self) -> u64 {
        self.0.elapsed().as_micros() as u64
    }
}

#[cfg(target_arch = "wasm32")]
struct FrameTimer;

#[cfg(target_arch = "wasm32")]
impl FrameTimer {
    fn start() -> Self {
        Self
    }

    fn elapsed_us(&self) -> u64 {
        0
    }
}

/// Non-generic Dioxus-backed surface owning a single [`NodeStore`] and committing directly into
/// any [`StoreBackend`] in-process (zero encode/decode, zero mirror tree) or encoding `NV02`
/// deltas for cross-boundary FFI/wire hosts.
pub struct DioxusSurface {
    surface_id: SurfaceId,
    pub(crate) vdom: VirtualDom,
    pub(crate) writer: NvMutationWriter,
    pub(crate) event_slots: crate::events::EventSlots,
    /// Unconsumed close request of the last `dispatch_events` (see [`Self::take_close_request`]).
    pub(crate) close_request: bool,
    /// Whether the last key down of the last `dispatch_events` went unconsumed (see
    /// [`Self::take_unconsumed_key`]).
    pub(crate) unconsumed_key: bool,
    initialized: bool,
    pending_hot_patches: PendingHotPatchQueue,
    signal_registry: Rc<RefCell<SignalRegistry>>,
    wire_encoder: WireEncoder,
    wire_buf: Vec<u8>,
    traits: ReactiveTraitStore,
    direct_host: DirectHostHandle,
    direct_events: DirectEventBus,
    shared_atoms: SharedAtomBridge,
}

impl Drop for DioxusSurface {
    fn drop(&mut self) {
        // Clear `NvDirectHostEnv`, pending `LocalAsyncTable` continuations, event subscriber
        // closures, and `SharedAtom` signal slots inside `ScopeId::ROOT` strictly BEFORE `self.vdom`
        // drops so Signal-touching teardown never panics with `NoCurrentRuntime` and no `.dylib`
        // closure survives `dlclose`.
        let direct_host = self.direct_host.clone();
        let direct_events = self.direct_events.clone();
        let shared_atoms = self.shared_atoms.clone();
        self.vdom.in_scope(ScopeId::ROOT, || {
            direct_host.unbind_for_drop();
            direct_events.clear_all();
            shared_atoms.clear_for_drop();
        });
    }
}

impl DioxusSurface {
    fn from_vdom(surface_id: SurfaceId, vdom: VirtualDom) -> Self {
        let traits = ReactiveTraitStore::new_root(TraitStore::new());
        let signal_registry = Rc::new(RefCell::new(SignalRegistry::new(1)));
        let direct_events = DirectEventBus::new();
        let shared_atoms = SharedAtomBridge::new(surface_id);
        let direct_host = vdom.in_scope(ScopeId::ROOT, || {
            provide_root_trait_store(traits.clone());
            provide_root_signal_registry(SignalRegistryHandle::from_shared(Rc::clone(
                &signal_registry,
            )));
            let direct_host = DirectHostHandle::new_in_scope(ScopeId::ROOT);
            provide_root_direct_host(direct_host.clone(), direct_events.clone());
            provide_root_shared_atom_bridge(shared_atoms.clone());
            direct_host
        });
        Self {
            surface_id,
            vdom,
            writer: NvMutationWriter::new(surface_id),
            event_slots: crate::events::EventSlots::new(),
            close_request: false,
            unconsumed_key: false,
            initialized: false,
            pending_hot_patches: PendingHotPatchQueue::default(),
            signal_registry,
            wire_encoder: WireEncoder::default(),
            wire_buf: Vec::new(),
            traits,
            direct_host,
            direct_events,
            shared_atoms,
        }
    }

    pub fn new(surface_id: SurfaceId, root: fn() -> Element) -> Self {
        Self::from_vdom(surface_id, VirtualDom::new(root))
    }

    /// Creates a surface with typed root props passed directly to `root`.
    pub fn new_with_props<P: Clone + 'static, M: 'static>(
        surface_id: SurfaceId,
        root: impl ComponentFunction<P, M>,
        props: P,
    ) -> Self {
        Self::from_vdom(surface_id, VirtualDom::new_with_props(root, props))
    }

    /// Creates a surface and injects a typed initial context into `ScopeId::ROOT` before mount.
    pub fn new_with_context<C: Clone + 'static>(
        surface_id: SurfaceId,
        root: fn() -> Element,
        context: C,
    ) -> Self {
        Self::new(surface_id, root).with_context(context)
    }

    /// Injects an additional typed context value into `ScopeId::ROOT` before initial mount.
    pub fn with_context<C: Clone + 'static>(self, context: C) -> Self {
        self.vdom.in_scope(ScopeId::ROOT, || {
            dioxus_core::provide_context(context);
        });
        self
    }

    /// Runs `f` inside `VirtualDom`'s `ScopeId::ROOT` runtime context.
    #[inline]
    pub fn in_root_scope<R>(&mut self, f: impl FnOnce() -> R) -> R {
        self.vdom.in_scope(ScopeId::ROOT, f)
    }

    /// Root [`ReactiveTraitStore`] provisioned in `ScopeId::ROOT` and updated surgically by host
    /// `SERVICE_WINDOW` inset events (`KeyboardInsets`, `SafeAreaInsets`).
    #[inline]
    pub fn traits(&self) -> &ReactiveTraitStore {
        &self.traits
    }

    /// Dispatches canonical `SERVICE_WINDOW` inset push records (`KeyboardInsets`,
    /// `SafeAreaInsets`) from `batch` directly into this surface's root [`ReactiveTraitStore`]
    /// with zero heap allocations and without marking `ScopeId::APP` dirty.
    ///
    /// Returns `(any_trait_changed, has_other_records)`. Callers with a host-service bridge only
    /// need to ingest `batch` into `FfiHostServices` when `has_other_records` is `true`.
    pub fn dispatch_window_inset_events(&mut self, batch: &[u8]) -> (bool, bool) {
        if batch.is_empty() {
            return (false, false);
        }
        let traits = &self.traits;
        let Some(dispatch) = self
            .vdom
            .in_scope(ScopeId::ROOT, || crate::window_traits::apply_window_inset_records(batch, traits))
        else {
            return (false, false);
        };
        (dispatch.any_trait_changed, dispatch.has_other_records)
    }

    /// Updates the root [`TextScale`] trait inside `ScopeId::ROOT` (sanitized to `[0.5, 3.5]`),
    /// notifying only `TextScale` subscribers (including `use_theme()`) with zero heap allocations
    /// and without marking `ScopeId::APP` dirty. Returns `true` when the sanitized scale changed.
    pub fn set_text_scale(&mut self, scale: f32) -> bool {
        let traits = &self.traits;
        let sanitized = TextScale::sanitize(scale);
        self.vdom
            .in_scope(ScopeId::ROOT, || traits.set::<TextScale>(sanitized))
    }

    /// Live root [`DirectHostHandle`] provisioned in `ScopeId::ROOT`.
    #[inline]
    pub fn direct_host(&self) -> &DirectHostHandle {
        &self.direct_host
    }

    /// Live root retained-only [`DirectEventBus`] provisioned in `ScopeId::ROOT`.
    #[inline]
    pub fn direct_events(&self) -> &DirectEventBus {
        &self.direct_events
    }

    /// Binds or clears `NV_IFACE_HOST = 5` callbacks so cross-surface [`crate::SharedAtom`]
    /// wakes route through `SERVICE_WINDOW::METHOD_WINDOW_REQUEST_FRAME` in `cdylib` deployments.
    pub fn bind_host(&mut self, callbacks: Option<NvHostCallbacks>) {
        self.shared_atoms.set_host_callbacks(callbacks);
    }

    /// Binds or unbinds `NV_IFACE_DIRECT_HOST = 6` (`NvDirectHostEnv`) inside `ScopeId::ROOT`.
    ///
    /// On unbind (`None`) or rebind to a different host generation, clears `env`, cancels the
    /// previous env's in-flight slab slots on that previous env, drops pending `LocalAsyncTable`
    /// continuations, and clears stale retained snapshots. Returns `true` when the active host
    /// environment actually changed (idempotent re-binds of an identical env return `false`).
    pub fn bind_direct_host(&mut self, env: Option<NvDirectHostEnv>) -> bool {
        let direct_host = self.direct_host.clone();
        let direct_events = self.direct_events.clone();
        let unbinding = env.is_none();
        self.vdom.in_scope(ScopeId::ROOT, || {
            let had_prev = direct_host.peek_env().is_some();
            let changed = direct_host.bind_in_root_scope(env);
            if unbinding || (had_prev && changed) {
                direct_events.clear_retained();
            }
            changed
        })
    }

    /// Dispatches one completed Direct-FFI async continuation (`NV_IFACE_DIRECT_HOST = 6`) inside
    /// `ScopeId::ROOT` so Signal-writing continuations never panic with `NoCurrentRuntime`.
    pub fn dispatch_direct_completion(
        &mut self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        let direct_host = self.direct_host.clone();
        self.vdom
            .in_scope(ScopeId::ROOT, || direct_host.complete_in_root_scope(local_req_id, status, payload))
    }

    /// Dispatches one Direct-FFI push event (`NV_IFACE_DIRECT_HOST = 6`) through the root
    /// [`DirectEventBus`] inside `ScopeId::ROOT`.
    ///
    /// Retained events (`NV_DIRECT_EVENT_FLAG_RETAINED`) update the retained snapshot in place
    /// so components mounting on tick 0 immediately receive them on subscribe; non-retained events
    /// are delivered strictly to active subscribers with zero heap allocations in steady state.
    pub fn dispatch_direct_event(
        &mut self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        let direct_events = self.direct_events.clone();
        self.vdom.in_scope(ScopeId::ROOT, || {
            direct_events.dispatch(service_id, event_id, flags, payload)
        })
    }

    /// Copies live host state (`KeyboardInsets`, `SafeAreaInsets`, `TextScale`, bound
    /// `NvDirectHostEnv`, and retained Direct-FFI event snapshots) from `prev` onto this surface
    /// when an `NvApp` rebuilds its `DioxusSurface` (e.g. on route/prop changes or state restore).
    pub fn inherit_host_state_from(&self, prev: &Self) {
        self.traits
            .set::<KeyboardInsets>(prev.traits.peek::<KeyboardInsets>());
        self.traits
            .set::<SafeAreaInsets>(prev.traits.peek::<SafeAreaInsets>());
        self.traits
            .set::<TextScale>(prev.traits.peek::<TextScale>());
        self.direct_host.inherit_env_from(&prev.direct_host);
        self.direct_events.copy_retained_from(&prev.direct_events);
    }

    /// Polls Dioxus's internal async task/effect scheduler (`VirtualDom::wait_for_work`) once
    /// without blocking, registering `waker` if no work is immediately ready.
    ///
    /// Returns `true` when one or more scopes became dirty and a subsequent `commit_to` /
    /// `render_nv02` should run. Hosts should re-call `poll_work` after flushing so newly
    /// spawned futures are polled and `waker` stays armed on the scheduler channel.
    /// Borrows this surface's cross-surface [`SharedAtomBridge`].
    #[inline]
    pub fn shared_atoms(&self) -> &SharedAtomBridge {
        &self.shared_atoms
    }

    /// Flushes dirty [`crate::SharedAtom`] generations into this surface's local `Signal<u64>`s
    /// on the owner thread. Returns `true` when any subscribed atom changed.
    pub fn sync_shared_atoms(&mut self) -> bool {
        let bridge = self.shared_atoms.clone();
        self.vdom
            .in_scope(ScopeId::ROOT, || bridge.sync_dirty_signals_in_root_scope())
    }

    pub fn poll_work(&mut self, waker: &core::task::Waker) -> bool {
        let atoms_dirty = self.sync_shared_atoms();
        let mut cx = core::task::Context::from_waker(waker);
        let fut = core::pin::pin!(self.vdom.wait_for_work());
        let vdom_ready = matches!(
            core::future::Future::poll(fut, &mut cx),
            core::task::Poll::Ready(())
        );
        atoms_dirty || vdom_ready
    }

    /// Awaits the next dirty scope or completed async task on the underlying `VirtualDom`.
    ///
    /// Used by streaming SSR executors (`nativeview-ssr`) inside a cancellation-safe `select!` loop
    /// paired with [`Self::commit_to`] so mutations are streamed out as suspense boundaries
    /// resolve.
    pub async fn wait_for_work(&mut self) {
        self.vdom.wait_for_work().await;
    }

    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    #[inline]
    pub fn store(&self) -> &NodeStore {
        self.writer.store()
    }

    #[inline]
    pub fn store_mut(&mut self) -> &mut NodeStore {
        self.writer.store_mut()
    }

    #[inline]
    pub fn last_changes(&self) -> &ChangeSet {
        self.writer.last_changes()
    }

    #[inline]
    pub fn node_show_on(&self, node_id: NodeId) -> Option<MediaQuery> {
        self.writer
            .store()
            .try_row::<Responsive>(node_id)
            .and_then(|r| r.show_on())
    }

    #[inline]
    pub fn node_responsive_rules(&self, node_id: NodeId) -> Option<ResponsiveRulesView<'_>> {
        let store = self.writer.store();
        let resp = store.try_row::<Responsive>(node_id)?;
        let res = resp.rules();
        if res.is_none() {
            return None;
        }
        store.resource::<ResponsiveRules>(res)
    }

    pub fn signal_registry(&self) -> Ref<'_, SignalRegistry> {
        self.signal_registry.borrow()
    }

    pub fn signal_registry_mut(&mut self) -> RefMut<'_, SignalRegistry> {
        self.signal_registry.borrow_mut()
    }

    /// Shared root [`SignalRegistryHandle`] provisioned in `ScopeId::ROOT`.
    #[inline]
    pub fn signal_registry_handle(&self) -> SignalRegistryHandle {
        SignalRegistryHandle::from_shared(Rc::clone(&self.signal_registry))
    }

    /// Returns `true` when this surface has registered signal slots or unconsumed pre-mount
    /// hydration entries awaiting tick-0 mount.
    #[inline]
    pub fn has_snapshot_signals(&self) -> bool {
        let reg = self.signal_registry.borrow();
        !reg.is_empty() || reg.has_pending_hydration()
    }

    /// Encodes all signals registered on this surface (preserving any unconsumed pre-mount
    /// hydration entries if called before initial mount) into a binary `NV_SIG1` archive inside
    /// `ScopeId::ROOT` so live `dioxus_signals::Signal<T>` readers never panic with `NoCurrentRuntime`.
    pub fn snapshot_signals(&self) -> Result<Vec<u8>, SignalArchiveError> {
        let registry = Rc::clone(&self.signal_registry);
        self.vdom.in_scope(ScopeId::ROOT, || {
            registry.borrow().encode_full_including_pending()
        })
    }

    /// Hydrates registered signals on this surface from a binary `NV_SIG1` archive inside
    /// `ScopeId::ROOT` so live `dioxus_signals::Signal<T>` writers never panic with `NoCurrentRuntime`.
    ///
    /// Unregistered slots are cached in `SignalRegistry`'s pre-mount hydration snapshot until the
    /// next [`Self::reconcile`] completes so components mounting on tick 0 hydrate immediately.
    pub fn hydrate_signals(&mut self, bytes: &[u8]) -> Result<HydrationReport, SignalArchiveError> {
        let registry = Rc::clone(&self.signal_registry);
        let report = self
            .vdom
            .in_scope(ScopeId::ROOT, || registry.borrow_mut().hydrate_from_bytes(bytes))?;
        if self.initialized && report.hydrated_slots > 0 {
            self.vdom.mark_dirty(ScopeId::APP);
        }
        Ok(report)
    }

    /// Reconciles the Dioxus `VirtualDom` directly into the owned [`NodeStore`] and populates
    /// [`Self::last_changes`]. Returns reconcile time in microseconds.
    pub fn reconcile(&mut self, _frame_id: FrameId) -> u64 {
        let t_rec = FrameTimer::start();
        let _ = self.sync_shared_atoms();
        let vdom = &mut self.vdom;
        let initialized = &mut self.initialized;
        let patches = &mut self.pending_hot_patches;

        self.writer.with_transaction(|mtx| {
            if !*initialized {
                vdom.rebuild(mtx);
                *initialized = true;
            }
            // Exactly two synchronous passes: the second flushes scopes dirtied by the first (a
            // parent `ErrorBoundary` catching a render error, a `SuspenseBoundary` restoring its
            // fallback). Deeper cascades (a boundary's `on_error` re-rendering an ancestor that
            // throws into another boundary) settle in the drive loop, before anything is painted
            // or streamed: host pumps (`poll_work` -> commit, `MAX_PUMPS` per tick) and
            // `nativeview-ssr`'s `flush_ssr_until_quiescent`. More passes here would not be safe: every
            // pass also polls already-woken tasks, so a render-chained async burst (render wakes
            // a task, the task dirties the scope) would advance once per pass and defeat the
            // host's `MAX_PUMPS` paint yield; edit counts cannot tell the two apart (a re-render
            // that throws keeps its last good nodes and emits zero edits).
            vdom.render_immediate(mtx);
            vdom.render_immediate(mtx);
            patches.apply_all(mtx);
        });
        if self.signal_registry.borrow().has_pending_hydration() {
            self.signal_registry.borrow_mut().clear_pending_hydration();
        }
        t_rec.elapsed_us()
    }

    /// Reconciles the `VirtualDom` into `NodeStore` and commits the resulting [`ChangeSet`]
    /// directly into `backend` with zero wire serialization.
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
        let reconcile_us = self.reconcile(frame_id);
        let stats = backend.commit(self.writer.store(), self.writer.last_changes())?;
        Ok((reconcile_us, stats))
    }

    /// Reconciles the `VirtualDom` and encodes the incremental `NV02` delta frame into `out`.
    /// Returns `(reconcile_us, encode_us)`.
    pub fn render_nv02(&mut self, frame_id: FrameId, out: &mut Vec<u8>) -> (u64, u64) {
        let reconcile_us = self.reconcile(frame_id);
        let t_enc = FrameTimer::start();
        out.clear();
        self.wire_encoder
            .encode(self.writer.store(), self.writer.last_changes(), out);
        (reconcile_us, t_enc.elapsed_us())
    }

    /// Reconciles the `VirtualDom` and returns a borrowed `NV02` delta slice valid until the next
    /// frame (used by cross-boundary FFI `dlopen` / `nativeview-wire` hosts).
    pub fn render_nv02_slice(&mut self, frame_id: FrameId) -> &[u8] {
        let _ = self.reconcile(frame_id);
        self.wire_buf.clear();
        self.wire_encoder.encode(
            self.writer.store(),
            self.writer.last_changes(),
            &mut self.wire_buf,
        );
        &self.wire_buf
    }

    /// Resets the `NV02` encoder session so the next frame re-declares all tables.
    pub fn reset_wire_encoder(&mut self) {
        self.wire_encoder.reset();
    }

    pub fn apply_hot_patch(&mut self, patch: &HotPatchMsg) -> bool {
        self.pending_hot_patches.push(patch)
    }

    /// Applies one Tier-1 hot patch immediately onto `NodeStore` (populating [`Self::last_changes`])
    /// without queuing or touching the `VirtualDom`. Zero steady-state heap allocations.
    pub fn apply_hot_patch_now(&mut self, patch: &HotPatchMsg) -> bool {
        self.writer.apply_hot_patch(patch)
    }
}
