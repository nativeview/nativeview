//! Synchronous mount/reconcile context ([`MountCx`]), child-insertion target ([`ChildTarget`]),
//! and zero-TLS payload carrier for `nativeview_reactive::flush_with_payload`.

mod carrier;
mod child_target;
mod side_tables;

#[cfg(any(test, feature = "probe"))]
pub use carrier::RenderProbe;
pub(crate) use carrier::PayloadCarrier;
pub use carrier::with_mount_cx;
pub use child_target::ChildTarget;
pub(crate) use side_tables::{NodeRectRegistry, PendingExtension, PostMountEntry};

use core::panic::Location;
use std::any::Any;
use std::collections::BTreeSet;

use nativeview_abi::{EventSet, ScrollEvent};
use nativeview_engine::{BackendExtensionRegistrar, LayoutRect};
use nativeview_reactive::{
    ScopeId, WriteSignal, catch_boundary_panic, create_child_scope_at, current_scope_id,
    current_scope_is_faulted, dispose_scope_with_payload, in_scope, is_scope_alive,
    is_scope_faulted, on_node_cleanup_in_scope, throw_error, with_component_mount,
};
use nativeview_store::{HasEvents, NodeId, NodeSlotTable, NodeStore, Transaction};
use nativeview_style::StyleOverrideMask;
use nativeview_tables::tables::Scroll;
use rustc_hash::FxHashSet;

#[cfg(feature = "devtools")]
use crate::devtools::ComponentTrace;
use crate::events::EventRegistry;
use crate::region::ChildGroupTree;

/// Mutable mount and reconcile context threaded directly into [`crate::View::mount`],
/// [`crate::Modifier::apply`], and payload-receiving reactive effects.
pub struct MountCx<'a> {
    /// Active `NodeStore` transaction accumulating mutations for the current mount or flush pass.
    pub tx: Transaction<'a>,
    pub(crate) regions: &'a mut ChildGroupTree,
    pub(crate) events: &'a mut EventRegistry,
    pub(crate) style_overrides: &'a mut NodeSlotTable<StyleOverrideMask>,
    pub(crate) node_scopes: &'a mut NodeSlotTable<ScopeId>,
    pub(crate) post_mount: &'a mut Vec<PostMountEntry>,
    pub(crate) node_rects: &'a mut NodeRectRegistry,
    pub(crate) pending_extensions: &'a mut Vec<PendingExtension>,
    pub(crate) applied_extension_keys: &'a mut FxHashSet<&'static str>,
    pub(crate) mounted_split_chunks: &'a mut BTreeSet<&'static str>,
    #[cfg(feature = "devtools")]
    pub(crate) component_trace: Option<&'a mut ComponentTrace>,
    #[cfg(any(test, feature = "probe"))]
    pub(crate) probe: &'a mut RenderProbe,
}

impl<'a> MountCx<'a> {
    /// Returns a mutable reference to the active `NodeStore` [`Transaction`].
    #[inline]
    pub fn tx(&mut self) -> &mut Transaction<'a> {
        &mut self.tx
    }

    /// Returns a shared reference to the underlying [`NodeStore`].
    #[inline]
    pub fn store(&self) -> &NodeStore {
        self.tx.store()
    }

    /// Returns the currently active reactive [`ScopeId`].
    #[inline]
    pub fn current_scope(&self) -> ScopeId {
        current_scope_id()
    }

    /// Returns `true` if the active scope (or an ancestor inside the nearest `ErrorBoundary`)
    /// has already faulted.
    #[inline]
    pub fn scope_is_faulted(&self) -> bool {
        current_scope_is_faulted()
    }

    /// Executes `f` inside a fresh child [`ScopeId`] of the currently active scope with
    /// [`nativeview_reactive::with_component_mount`] active (used by `#[component]`).
    #[track_caller]
    #[inline]
    pub fn in_child_scope(&mut self, f: impl FnOnce(&mut MountCx<'_>)) {
        self.in_child_scope_at(Location::caller(), f);
    }

    /// Executes `f` inside a fresh child [`ScopeId`] keyed by explicit source [`Location`] `loc`.
    #[inline]
    pub fn in_child_scope_at(
        &mut self,
        loc: &'static Location<'static>,
        f: impl FnOnce(&mut MountCx<'_>),
    ) {
        if let Some(child_scope) = create_child_scope_at(current_scope_id(), loc) {
            in_scope(child_scope, || {
                with_component_mount(|| f(self));
            });
        }
    }

    /// Executes `f` inside a fresh child [`ScopeId`] while recording a [`ComponentTrace`] frame
    /// when the `devtools` feature is enabled. Zero-cost inline pass-through otherwise.
    #[track_caller]
    #[inline]
    pub fn in_component_scope(
        &mut self,
        name: &'static str,
        parent_node: NodeId,
        f: impl FnOnce(&mut MountCx<'_>),
    ) {
        self.in_component_scope_at(name, parent_node, Location::caller(), f);
    }

    /// Executes `f` inside a fresh child [`ScopeId`] keyed by explicit source [`Location`] `loc`,
    /// recording a [`ComponentTrace`] frame when the `devtools` feature is enabled.
    #[inline]
    pub fn in_component_scope_at(
        &mut self,
        _name: &'static str,
        _parent_node: NodeId,
        loc: &'static Location<'static>,
        f: impl FnOnce(&mut MountCx<'_>),
    ) {
        #[cfg(feature = "devtools")]
        {
            #[cfg(feature = "origins")]
            if crate::origins::capture::in_component_page_mount() {
                self.in_child_scope_at(loc, f);
                return;
            }
            let parent_scope = current_scope_id();
            if let Some(child_scope) = create_child_scope_at(parent_scope, loc) {
                let frame_id = self
                    .component_trace
                    .as_deref_mut()
                    .map(|trace| trace.push_frame(_name, child_scope, parent_scope, _parent_node));
                if let Some(id) = frame_id {
                    on_node_cleanup_in_scope(child_scope, child_scope, move |payload, _| {
                        let _ = with_mount_cx(payload, |cx| {
                            if let Some(trace) = cx.component_trace.as_deref_mut() {
                                trace.dispose_frame(id);
                            }
                        });
                    });
                }
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    in_scope(child_scope, || {
                        with_component_mount(|| f(self));
                    });
                }));
                if let Some(id) = frame_id
                    && let Some(trace) = self.component_trace.as_deref_mut()
                {
                    trace.pop_frame(id);
                }
                if let Err(payload) = result {
                    std::panic::resume_unwind(payload);
                }
            }
        }
        #[cfg(not(feature = "devtools"))]
        {
            self.in_child_scope_at(loc, f);
        }
    }

    /// Notes where the component that mounts now is defined, and where it is used (called by
    /// `#[component]`). It is the writer until the result is dropped.
    #[cfg(feature = "origins")]
    #[doc(hidden)]
    pub fn note_component<const N: usize>(
        &mut self,
        defined: crate::origins::Place,
        origin: crate::origins::ComponentOrigin<N>,
        inputs: [&'static str; N],
    ) -> crate::origins::Entered {
        if let Some(trace) = self.component_trace.as_deref_mut() {
            trace.note_places(crate::origins::ComponentPlaces::new(
                defined, origin, inputs,
            ));
        }
        crate::origins::enter(crate::origins::Writer::Component(defined))
    }

    /// Registers captured repeatable inputs for the mounting `#[component]` frame (`origins` only).
    #[cfg(feature = "origins")]
    #[doc(hidden)]
    pub fn note_component_capture(
        &mut self,
        captured: crate::origins::capture::CapturedComponentUse,
    ) {
        if let Some(trace) = self.component_trace.as_deref_mut() {
            trace.note_capture(captured);
        }
    }

    /// Records the owning component frame for a newly created `node`.
    #[cfg(feature = "devtools")]
    #[inline]
    pub(crate) fn bind_component_node(
        &mut self,
        node: NodeId,
        scope: ScopeId,
        parent_node: NodeId,
    ) {
        if let Some(trace) = self.component_trace.as_deref_mut() {
            trace.bind_node(node, scope, parent_node);
        }
    }

    /// Evicts `node` from the component provenance table (no-op without `devtools`).
    #[inline]
    pub(crate) fn unbind_component_node(&mut self, _node: NodeId) {
        #[cfg(feature = "devtools")]
        if let Some(trace) = self.component_trace.as_deref_mut() {
            trace.unbind_node(_node);
        }
    }

    /// Disposes `scope` and all its descendants, forwarding this [`MountCx`] to every registered
    /// `on_node_cleanup` callback inside the same `NodeStore` transaction.
    pub fn dispose_scope(&mut self, scope: ScopeId) {
        // SAFETY: `carrier` lives strictly on this stack frame for the duration of
        // `dispose_scope_with_payload`; `self` is exclusively borrowed by this method.
        let mut carrier = unsafe { PayloadCarrier::from_mut(self) };
        dispose_scope_with_payload(scope, &mut carrier);
    }

    /// Returns a shared reference to the surface's [`ChildGroupTree`].
    #[inline]
    pub fn regions(&self) -> &ChildGroupTree {
        self.regions
    }

    /// Returns the surface's [`ChildGroupTree`] so control-flow views outside this crate can
    /// allocate, reorder, and free child regions (zero wrapper nodes).
    #[inline]
    pub fn regions_mut(&mut self) -> &mut ChildGroupTree {
        self.regions
    }

    /// Appends the live nodes `region` currently contributes to its parent (see
    /// [`ChildGroupTree::collect_nodes`]) to `out`.
    #[inline]
    pub fn collect_region_nodes(&self, region: crate::region::RegionId, out: &mut Vec<NodeId>) {
        self.regions.collect_nodes(self.tx.store(), region, out);
    }

    /// Reads the recorded [`StyleOverrideMask`] for `node`, if any standalone overrides exist.
    #[inline]
    pub fn style_overrides(&self, node: NodeId) -> Option<&StyleOverrideMask> {
        self.style_overrides.get(node)
    }

    /// Mutates (or inserts) `node`'s [`StyleOverrideMask`] via `f`.
    ///
    /// Capability modules (e.g. `packages/modules/adaptive-paint`) use this hook or
    /// [`Self::mark_style_override_color_channels`] to register standalone overrides without any
    /// core→module dependency.
    #[inline]
    pub fn mark_style_override(&mut self, node: NodeId, f: impl FnOnce(&mut StyleOverrideMask)) {
        if let Some(mask) = self.style_overrides.get_mut(node) {
            f(mask);
        } else {
            let mut mask = StyleOverrideMask::EMPTY;
            f(&mut mask);
            if !mask.is_empty() {
                self.style_overrides.insert(node, mask);
            }
        }
    }

    /// Marks one or more `STYLE_COLOR_*` channels (`STYLE_COLOR_BG`, `STYLE_COLOR_TEXT`,
    /// `STYLE_COLOR_BORDER`) as overridden on `node`.
    #[inline]
    pub fn mark_style_override_color_channels(&mut self, node: NodeId, channels: u8) {
        if channels == 0 {
            return;
        }
        self.mark_style_override(node, |m| {
            m.mark_color_channels(channels);
        });
    }

    /// Merges `other` into `node`'s [`StyleOverrideMask`].
    #[inline]
    pub fn merge_style_override(&mut self, node: NodeId, other: &StyleOverrideMask) {
        if other.is_empty() {
            return;
        }
        self.mark_style_override(node, |m| {
            m.merge(other);
        });
    }

    /// Clears any [`StyleOverrideMask`] recorded for `node`.
    #[inline]
    pub fn clear_style_overrides(&mut self, node: NodeId) {
        let _ = self.style_overrides.remove(node);
    }

    /// Ensures a keyed pre-dispatch [`crate::events::ViewInputInterceptor`] (X1) is registered
    /// once on this surface's [`EventRegistry`]. Subsequent calls with the same `key` are O(1)
    /// no-ops without invoking `make`.
    #[inline]
    pub fn ensure_input_interceptor(
        &mut self,
        key: u64,
        kinds: nativeview_engine::ext::input::InputKinds,
        priority: nativeview_engine::ext::input::InputPriority,
        make: impl FnOnce() -> Box<crate::events::ViewInputInterceptor>,
    ) -> bool {
        self.events
            .ensure_input_interceptor(key, kinds, priority, make)
    }

    /// [`Self::ensure_input_interceptor`] also subscribing to [`nativeview_engine::ext::input::ScrollKinds`].
    #[inline]
    pub fn ensure_input_interceptor_with_scroll_kinds(
        &mut self,
        key: u64,
        kinds: nativeview_engine::ext::input::InputKinds,
        scroll_kinds: nativeview_engine::ext::input::ScrollKinds,
        priority: nativeview_engine::ext::input::InputPriority,
        make: impl FnOnce() -> Box<crate::events::ViewInputInterceptor>,
    ) -> bool {
        self.events.ensure_input_interceptor_with_scroll_kinds(
            key,
            kinds,
            scroll_kinds,
            priority,
            make,
        )
    }

    /// Calls `watcher` with every [`crate::ContactNotice`] of this surface. Registers it once per `key`.
    #[inline]
    pub fn ensure_contact_watcher(&mut self, key: u64, watcher: impl FnOnce() -> crate::ContactWatcher) {
        self.events.ensure_contact_watcher(key, watcher);
    }

    /// Last committed scroll offset `(x, y)` delivered to `node` on this surface, if any.
    #[inline]
    pub fn last_scroll_offset(&self, node: NodeId) -> Option<(f32, f32)> {
        self.node_rects.scrolls.at(node)
    }

    /// Registers surface-local frame-clock work under `key` once per surface (see
    /// [`crate::ViewFrameTick`]).
    #[inline]
    pub fn ensure_frame_tick(
        &mut self,
        key: u64,
        make: impl FnOnce() -> Box<dyn crate::ViewFrameTick>,
    ) -> bool {
        self.events.ensure_frame_tick(key, make)
    }

    /// The surface-local state registered under `key` (see [`EventRegistry::surface_state`]),
    /// created by `make` on first use; `None` when `key` holds another type.
    #[inline]
    pub fn surface_state<T: 'static>(
        &mut self,
        key: u64,
        make: impl FnOnce() -> T,
    ) -> Option<std::rc::Rc<T>> {
        self.events.surface_state(key, make)
    }

    /// Registers a scope-bound passive host-event subscription for `(T, event)` without installing
    /// any user callback (never sets `any_handled = true` or forces a re-render).
    ///
    /// When `only_if_attached` is `true`, `T::LISTENERS` is written only if `node` already has
    /// table `T` attached (preventing passive subscriptions on `Scroll` from materializing a
    /// default `ScrollAxes::Vertical` row on non-scroll nodes).
    pub fn subscribe_event_passive<T: HasEvents>(
        &mut self,
        node: NodeId,
        event: T::Event,
        only_if_attached: bool,
    ) {
        let cur_scope = current_scope_id();
        let node_scope = self.node_scope(node).unwrap_or(cur_scope);
        let token =
            self.events
                .add_passive_subscription::<T>(&mut self.tx, node, event, only_if_attached);
        on_node_cleanup_in_scope(
            cur_scope,
            node_scope,
            move |payload, node_scope_disposing| {
                let _ = with_mount_cx(payload, |cx| {
                    cx.events.remove_passive_subscription(
                        &mut cx.tx,
                        node,
                        token,
                        node_scope_disposing,
                    );
                });
            },
        );
    }

    /// Registers a passive `ScrollEvent::Snap` host subscription on `node` without attaching a
    /// `Scroll` row to non-scroll nodes and without registering a callback that forces re-renders.
    ///
    /// Also checks post-mount so modifier ordering (`haptic_snap` before `scroll(...)`) still
    /// synchronizes `Scroll::LISTENERS |= ScrollEvent::Snap` once `Scroll` is attached.
    pub fn subscribe_scroll_snap_passive(&mut self, node: NodeId) {
        self.subscribe_event_passive::<Scroll>(node, ScrollEvent::Snap, true);
        self.on_node_post_mount(node, move |tx| {
            if let Some(sc) = tx.store().try_row::<Scroll>(node) {
                let cur = sc.listeners();
                if !cur.contains(ScrollEvent::Snap) {
                    tx.set(
                        node,
                        Scroll::LISTENERS,
                        cur | EventSet::one(ScrollEvent::Snap),
                    );
                }
            }
        });
    }

    /// Registers a one-shot backend extension callback keyed by `key` to run via
    /// [`nativeview_engine::StoreBackend::apply_extension`] after reconciliation and strictly
    /// before [`nativeview_engine::StoreBackend::commit`] on the same frame.
    ///
    /// Subsequent calls with the same `key` return `false` immediately without boxing `f`
    /// (zero allocations once registered).
    #[inline]
    pub fn register_backend_extension_once(
        &mut self,
        key: &'static str,
        f: impl FnOnce(&mut dyn Any) + 'static,
    ) -> bool {
        if self.applied_extension_keys.contains(key) {
            return false;
        }
        self.applied_extension_keys.insert(key);
        self.pending_extensions.push(Box::new(f));
        true
    }

    /// Records that split chunk `chunk_id` mounted on this surface (used during SSR/SSG to emit
    /// route-scoped initial chunk `<link rel="preload">` tags with zero manual route tables).
    #[inline]
    pub fn record_split_chunk(&mut self, chunk_id: &'static str) {
        if !self.mounted_split_chunks.contains(chunk_id) {
            self.mounted_split_chunks.insert(chunk_id);
        }
    }

    /// Registers a FIFO post-mount hook running after reactive waves and `dirty_parents` settle.
    pub fn on_post_mount(&mut self, f: impl FnOnce(&mut Transaction<'_>) + 'static) {
        self.post_mount.push(PostMountEntry::new(None, f));
    }

    /// Registers a FIFO post-mount hook gated on `node` being connected (`store.is_connected`)
    /// after reactive waves and `dirty_parents` settle.
    pub fn on_node_post_mount(
        &mut self,
        node: NodeId,
        f: impl FnOnce(&mut Transaction<'_>) + 'static,
    ) {
        self.post_mount.push(PostMountEntry::new(Some(node), f));
    }

    /// Registers a cleanup callback for `node` bound to the currently active reactive scope.
    ///
    /// Runs with `(&mut Transaction<'_>, NodeId)` when a child scope (for example `.when(...)`)
    /// disposes while `node` stays live; skipped when `node`'s own scope is disposing or `node`
    /// is no longer live.
    pub fn on_node_cleanup(
        &mut self,
        node: NodeId,
        f: impl FnOnce(&mut Transaction<'_>, NodeId) + 'static,
    ) {
        let cur_scope = current_scope_id();
        let node_scope = self.node_scope(node).unwrap_or(cur_scope);
        if cur_scope == node_scope {
            return;
        }
        on_node_cleanup_in_scope(
            cur_scope,
            node_scope,
            move |payload, node_scope_disposing| {
                if node_scope_disposing {
                    return;
                }
                let _ = with_mount_cx(payload, |cx| {
                    if cx.tx.store().is_live(node) {
                        f(&mut cx.tx, node);
                    }
                });
            },
        );
    }

    /// Registers a `LayoutRect` observer for `node` (used by [`crate::use_node_rect`]) and syncs
    /// `Layout::LISTENERS` without clobbering `EventRegistry` listeners.
    #[inline]
    pub fn register_node_rect(&mut self, node: NodeId, writer: WriteSignal<Option<LayoutRect>>) {
        self.node_rects.register(node, writer);
        let has_obs = self.node_rects.has_observers(node);
        self.events
            .resync_layout_listeners(&mut self.tx, node, has_obs);
    }

    /// Unregisters a `LayoutRect` observer for `node` and re-syncs `Layout::LISTENERS` when the
    /// last observer is removed.
    #[inline]
    pub fn unregister_node_rect(&mut self, node: NodeId, writer: WriteSignal<Option<LayoutRect>>) {
        self.node_rects.unregister(node, writer);
        let has_obs = self.node_rects.has_observers(node);
        if !has_obs {
            self.events
                .resync_layout_listeners(&mut self.tx, node, false);
        }
    }

    /// Commits every parent marked dirty in [`ChildGroupTree`] once per parent.
    pub(crate) fn commit_dirty_parents(&mut self) {
        #[cfg(any(test, feature = "probe"))]
        let commits = self.regions.commit_dirty_parents(&mut self.tx);
        #[cfg(any(test, feature = "probe"))]
        {
            self.probe.parent_commits += commits;
        }
        #[cfg(not(any(test, feature = "probe")))]
        {
            let _ = self.regions.commit_dirty_parents(&mut self.tx);
        }
    }

    /// Drains pending post-mount hooks FIFO for live, non-faulted scopes (and connected nodes),
    /// routing any panics through the hook's `owner_scope` error boundary.
    pub(crate) fn drain_post_mount_hooks(&mut self) {
        if self.post_mount.is_empty() {
            return;
        }
        let entries = core::mem::take(self.post_mount);
        for entry in entries {
            if !is_scope_alive(entry.owner_scope) || is_scope_faulted(entry.owner_scope) {
                continue;
            }
            if let Some(node) = entry.node
                && !self.tx.store().is_connected(node)
            {
                continue;
            }
            let outcome = in_scope(entry.owner_scope, || {
                catch_boundary_panic(|| {
                    let _writer = entry.written_by.enter();
                    (entry.hook)(&mut self.tx);
                })
            });
            if let Err(captured) = outcome {
                in_scope(entry.owner_scope, || {
                    throw_error(captured);
                });
            }
        }
    }

    /// Returns the owning reactive [`ScopeId`] recorded when `node` was mounted.
    #[inline]
    pub fn node_scope(&self, node: NodeId) -> Option<ScopeId> {
        self.node_scopes.get(node).copied()
    }

    /// Records the owning reactive [`ScopeId`] for `node`.
    #[inline]
    pub(crate) fn set_node_scope(&mut self, node: NodeId, scope: ScopeId) {
        self.node_scopes.insert(node, scope);
    }

    /// Cleans up all side-table bindings for `node` and removes it from `NodeStore`.
    pub(crate) fn destroy_node(&mut self, node: NodeId) {
        self.clear_style_overrides(node);
        let _ = self.node_scopes.remove(node);
        self.events.remove_node(node);
        self.node_rects.clear_node(node);
        self.regions.remove_parent_root(node);
        self.unbind_component_node(node);
        if self.tx.store().is_live(node) {
            self.tx.remove(node);
            #[cfg(any(test, feature = "probe"))]
            {
                self.probe.nodes_removed += 1;
            }
        }
    }
}

impl BackendExtensionRegistrar for MountCx<'_> {
    #[inline]
    fn register_backend_extension_once(
        &mut self,
        key: &'static str,
        f: impl FnOnce(&mut dyn Any) + 'static,
    ) -> bool {
        MountCx::register_backend_extension_once(self, key, f)
    }
}
