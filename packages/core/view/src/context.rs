//! Synchronous mount/reconcile context ([`MountCx`]), child-insertion target ([`ChildTarget`]),
//! and zero-TLS payload carrier for `nativeview_reactive::flush_with_payload`.

use core::any::Any;
use core::ptr::NonNull;

use nativeview_engine::LayoutRect;
#[cfg(feature = "hot-reload")]
use nativeview_hot_reload::{AnchorKey, HotPatchIndex};
use nativeview_reactive::{
    catch_boundary_panic, create_child_scope, current_scope_id, current_scope_is_faulted,
    dispose_scope_with_payload, in_scope, is_scope_alive, is_scope_faulted,
    on_node_cleanup_in_scope, throw_error, with_component_mount, ScopeId, WriteSignal,
};
use nativeview_store::{NodeId, NodeSlotTable, NodeStore, Transaction};
use nativeview_style::StyleOverrideMask;
use smallvec::SmallVec;

use crate::events::EventRegistry;
use crate::region::{ChildGroupTree, RegionId};

/// Optional instrumentation counters enabled under `#[cfg(any(test, feature = "probe"))]`.
#[cfg(any(test, feature = "probe"))]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RenderProbe {
    /// Total number of `NodeStore` nodes mounted.
    pub nodes_mounted: u64,
    /// Total number of `NodeStore` nodes removed.
    pub nodes_removed: u64,
    /// Total number of parent child-list commits flushed.
    pub parent_commits: u64,
    /// Total number of events dispatched through `EventRegistry`.
    pub events_dispatched: u64,
    /// Total number of reactive effects executed during reconciliation.
    pub effects_run: u64,
}

/// Deferred FIFO post-mount callback registered via [`MountCx::on_post_mount`] or
/// [`MountCx::on_node_post_mount`].
pub(crate) struct PostMountEntry {
    pub(crate) owner_scope: ScopeId,
    pub(crate) node: Option<NodeId>,
    pub(crate) hook: Box<dyn FnOnce(&mut Transaction<'_>)>,
}

/// Per-node [`LayoutRect`] observer registry backing [`crate::use_node_rect`].
#[derive(Default)]
pub(crate) struct NodeRectRegistry {
    slots: NodeSlotTable<SmallVec<[WriteSignal<Option<LayoutRect>>; 1]>>,
}

impl NodeRectRegistry {
    pub(crate) fn register(&mut self, node: NodeId, writer: WriteSignal<Option<LayoutRect>>) {
        if node.is_null() {
            return;
        }
        if let Some(list) = self.slots.get_mut(node) {
            if !list.contains(&writer) {
                list.push(writer);
            }
        } else {
            let mut list = SmallVec::new();
            list.push(writer);
            self.slots.insert(node, list);
        }
    }

    pub(crate) fn unregister(&mut self, node: NodeId, writer: WriteSignal<Option<LayoutRect>>) {
        if let Some(list) = self.slots.get_mut(node) {
            list.retain(|w| *w != writer);
            if list.is_empty() {
                let _ = self.slots.remove(node);
            }
        }
    }

    pub(crate) fn update_rect(&mut self, node: NodeId, rect: LayoutRect) -> bool {
        let Some(list) = self.slots.get_mut(node) else {
            return false;
        };
        let mut updated = false;
        list.retain(|writer| {
            if writer.is_alive() {
                let _ = writer.try_set(Some(rect));
                updated = true;
                true
            } else {
                false
            }
        });
        if list.is_empty() {
            let _ = self.slots.remove(node);
        }
        updated
    }

    #[inline]
    pub(crate) fn has_observers(&self, node: NodeId) -> bool {
        self.slots.get(node).is_some_and(|list| !list.is_empty())
    }

    pub(crate) fn clear_node(&mut self, node: NodeId) {
        if let Some(list) = self.slots.remove(node) {
            for writer in list {
                if writer.is_alive() {
                    let _ = writer.try_set(None);
                }
            }
        }
    }
}

/// Stack-scoped `'static` pointer carrier passed through `flush_with_payload` and
/// `dispose_scope_with_payload` so reactive effects and node cleanups access [`MountCx`] with
/// zero thread-local `RefCell`s and zero heap allocations.
pub(crate) struct PayloadCarrier(NonNull<MountCx<'static>>);

impl PayloadCarrier {
    /// Creates a carrier from an already-derived raw [`NonNull<MountCx<'static>>`].
    ///
    /// # Safety
    /// The caller must ensure `ptr` remains valid for the lifetime of this carrier, is strictly
    /// stack-scoped to the synchronous call that owns the pointee, and is never concurrently
    /// dereferenced through another mutable reference while [`Self::with`] executes.
    #[inline]
    pub(crate) unsafe fn from_raw(ptr: NonNull<MountCx<'static>>) -> Self {
        Self(ptr)
    }

    /// Creates a carrier pointing to `cx`.
    ///
    /// # Safety
    /// The caller must ensure `PayloadCarrier` is strictly stack-scoped to the synchronous call
    /// that owns `cx`, is never stored beyond `cx`'s lifetime, and `cx` is not concurrently
    /// accessed through any other reference while `PayloadCarrier` is live.
    #[inline]
    pub(crate) unsafe fn from_mut(cx: &mut MountCx<'_>) -> Self {
        let ptr = NonNull::from(cx).cast::<MountCx<'static>>();
        // SAFETY: forwarded from caller's contract.
        unsafe { Self::from_raw(ptr) }
    }

    /// Invokes `f` with an exclusive short-lived `&mut MountCx<'_>` borrow.
    #[inline]
    pub(crate) fn with<R>(&mut self, f: impl FnOnce(&mut MountCx<'_>) -> R) -> R {
        // SAFETY: `PayloadCarrier` is only constructed on the stack during synchronous surface
        // transactions (`mount`, `reconcile`, `Drop`), and `&mut self` guarantees exclusive
        // access for the duration of `f`. The anonymous lifetime prevents escaping.
        let cx: &mut MountCx<'_> = unsafe { self.0.as_mut() };
        f(cx)
    }
}

/// Extracts `&mut MountCx<'_>` from a type-erased `nativeview_reactive` payload.
#[inline]
pub(crate) fn with_mount_cx<R>(
    payload: &mut dyn Any,
    f: impl FnOnce(&mut MountCx<'_>) -> R,
) -> Option<R> {
    payload.downcast_mut::<PayloadCarrier>().map(|c| c.with(f))
}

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
    #[cfg(feature = "hot-reload")]
    pub(crate) hot_patches: &'a mut HotPatchIndex,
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
    #[inline]
    pub fn in_child_scope(&mut self, f: impl FnOnce(&mut MountCx<'_>)) {
        if let Some(child_scope) = create_child_scope(current_scope_id()) {
            in_scope(child_scope, || {
                with_component_mount(|| f(self));
            });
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
        self.events.ensure_input_interceptor(key, kinds, priority, make)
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
        self.events
            .ensure_input_interceptor_with_scroll_kinds(key, kinds, scroll_kinds, priority, make)
    }

    /// Registers `node` under hot-patch anchor `key` (zero-cost inline no-op when
    /// `not(feature = "hot-reload")`). Preserves the innermost anchor if `node` is already bound.
    #[inline]
    pub fn register_hot_patch_anchor(&mut self, node: NodeId, key: u64) {
        #[cfg(feature = "hot-reload")]
        {
            if self.hot_patches.anchor_of(node).is_none() {
                self.hot_patches.register_anchor(node, AnchorKey::new(key));
            }
        }
        #[cfg(not(feature = "hot-reload"))]
        {
            let _ = (node, key);
        }
    }

    /// Unbinds `node` from the hot-patch anchor index (no-op when `not(feature = "hot-reload")`).
    #[inline]
    pub fn unbind_hot_patch_node(&mut self, node: NodeId) {
        #[cfg(feature = "hot-reload")]
        {
            self.hot_patches.unbind_node(node);
        }
        #[cfg(not(feature = "hot-reload"))]
        {
            let _ = node;
        }
    }

    /// Registers a FIFO post-mount hook running after reactive waves and `dirty_parents` settle.
    pub fn on_post_mount(&mut self, f: impl FnOnce(&mut Transaction<'_>) + 'static) {
        self.post_mount.push(PostMountEntry {
            owner_scope: current_scope_id(),
            node: None,
            hook: Box::new(f),
        });
    }

    /// Registers a FIFO post-mount hook gated on `node` being connected (`store.is_connected`)
    /// after reactive waves and `dirty_parents` settle.
    pub fn on_node_post_mount(
        &mut self,
        node: NodeId,
        f: impl FnOnce(&mut Transaction<'_>) + 'static,
    ) {
        self.post_mount.push(PostMountEntry {
            owner_scope: current_scope_id(),
            node: Some(node),
            hook: Box::new(f),
        });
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
        on_node_cleanup_in_scope(cur_scope, node_scope, move |payload, node_scope_disposing| {
            if node_scope_disposing {
                return;
            }
            let _ = with_mount_cx(payload, |cx| {
                if cx.tx.store().is_live(node) {
                    f(&mut cx.tx, node);
                }
            });
        });
    }

    /// Registers a `LayoutRect` observer for `node` (used by [`crate::use_node_rect`]) and syncs
    /// `Layout::LISTENERS` without clobbering `EventRegistry` listeners.
    #[inline]
    pub(crate) fn register_node_rect(
        &mut self,
        node: NodeId,
        writer: WriteSignal<Option<LayoutRect>>,
    ) {
        self.node_rects.register(node, writer);
        let has_obs = self.node_rects.has_observers(node);
        self.events
            .resync_layout_listeners(&mut self.tx, node, has_obs);
    }

    /// Unregisters a `LayoutRect` observer for `node` and re-syncs `Layout::LISTENERS` when the
    /// last observer is removed.
    #[inline]
    pub(crate) fn unregister_node_rect(
        &mut self,
        node: NodeId,
        writer: WriteSignal<Option<LayoutRect>>,
    ) {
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
    pub(crate) fn node_scope(&self, node: NodeId) -> Option<ScopeId> {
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
        self.unbind_hot_patch_node(node);
        if self.tx.store().is_live(node) {
            self.tx.remove(node);
            #[cfg(any(test, feature = "probe"))]
            {
                self.probe.nodes_removed += 1;
            }
        }
    }
}

enum ChildTargetMode<'a> {
    /// Static container fast path: collects direct child `NodeId`s on stack with zero
    /// `ChildGroup` overhead unless a dynamic control-flow child lazily promotes it.
    Direct {
        buf: &'a mut SmallVec<[NodeId; 8]>,
        promoted: &'a mut Option<RegionId>,
    },
    /// Dynamic child insertion directly into an existing [`RegionId`].
    Region(RegionId),
}

/// Destination where a [`crate::View`] mounts its emitted [`NodeId`]s or dynamic [`RegionId`]s.
pub struct ChildTarget<'a> {
    parent: NodeId,
    mode: ChildTargetMode<'a>,
    anchor_capture: Option<&'a mut Option<NodeId>>,
}

impl<'a> ChildTarget<'a> {
    /// Creates a direct static-container target backed by stack `buf`.
    #[inline]
    pub(crate) fn direct(
        parent: NodeId,
        buf: &'a mut SmallVec<[NodeId; 8]>,
        promoted: &'a mut Option<RegionId>,
    ) -> Self {
        Self {
            parent,
            mode: ChildTargetMode::Direct { buf, promoted },
            anchor_capture: None,
        }
    }

    /// Creates a target emitting directly into an existing [`RegionId`].
    #[inline]
    pub(crate) fn region(parent: NodeId, region_id: RegionId) -> Self {
        Self {
            parent,
            mode: ChildTargetMode::Region(region_id),
            anchor_capture: None,
        }
    }

    /// Returns the owning container `NodeId` in `NodeStore`.
    #[inline]
    pub fn parent(&self) -> NodeId {
        self.parent
    }

    /// Records `node` as the first emitted root node if an enclosing [`crate::AnchoredView`] is
    /// listening.
    #[inline]
    fn record_anchor(&mut self, node: NodeId) {
        if let Some(slot) = self.anchor_capture.as_deref_mut()
            && slot.is_none()
        {
            *slot = Some(node);
        }
    }

    /// Appends one mounted `node` to this target.
    #[inline]
    pub fn push_node(&mut self, cx: &mut MountCx<'_>, node: NodeId) {
        self.record_anchor(node);
        match &mut self.mode {
            ChildTargetMode::Direct { buf, promoted } => {
                if let Some(rid) = **promoted {
                    cx.regions.push_node(rid, node);
                } else {
                    buf.push(node);
                }
            }
            ChildTargetMode::Region(rid) => {
                cx.regions.push_node(*rid, node);
            }
        }
    }

    /// Ensures this target is backed by a [`RegionId`] (lazily promoting a static container's
    /// stack buffer on first dynamic child).
    pub fn ensure_region(&mut self, cx: &mut MountCx<'_>) -> RegionId {
        match &mut self.mode {
            ChildTargetMode::Region(rid) => *rid,
            ChildTargetMode::Direct { buf, promoted } => {
                if let Some(rid) = **promoted {
                    return rid;
                }
                let rid = cx.regions.create_root_group(self.parent);
                for node in buf.drain(..) {
                    cx.regions.push_node(rid, node);
                }
                **promoted = Some(rid);
                rid
            }
        }
    }

    /// Allocates and appends a nested [`crate::region::Region::Group`] under this target.
    pub fn push_group(&mut self, cx: &mut MountCx<'_>) -> RegionId {
        let owner = self.ensure_region(cx);
        cx.regions.create_child_group(self.parent, owner)
    }

    /// Allocates and appends a nested [`crate::region::Region::Switch`] (`[branch0, branch1]`) under this target.
    pub fn push_switch(
        &mut self,
        cx: &mut MountCx<'_>,
        initial_active: u8,
    ) -> (RegionId, [RegionId; 2]) {
        let owner = self.ensure_region(cx);
        cx.regions
            .create_child_switch(self.parent, owner, initial_active)
    }

    /// Runs `f` with a sub-target targeting `sub_region` while propagating anchor capture back to
    /// any enclosing [`crate::AnchoredView`].
    pub(crate) fn mount_into_region<R>(
        &mut self,
        sub_region: RegionId,
        f: impl FnOnce(&mut ChildTarget<'_>) -> R,
    ) -> R {
        let mut sub = ChildTarget {
            parent: self.parent,
            mode: ChildTargetMode::Region(sub_region),
            anchor_capture: self.anchor_capture.as_deref_mut(),
        };
        f(&mut sub)
    }

    /// Runs `f` capturing the first root [`NodeId`] emitted into `slot` without propagating the
    /// claimed node outward to outer [`crate::AnchoredView`] wrappers (so nested anchors keep
    /// their innermost `AnchorKey`).
    pub fn with_anchor_capture<R>(
        &mut self,
        slot: &mut Option<NodeId>,
        f: impl FnOnce(&mut ChildTarget<'_>) -> R,
    ) -> R {
        let mut sub = match &mut self.mode {
            ChildTargetMode::Direct { buf, promoted } => ChildTarget {
                parent: self.parent,
                mode: ChildTargetMode::Direct { buf, promoted },
                anchor_capture: Some(slot),
            },
            ChildTargetMode::Region(rid) => ChildTarget {
                parent: self.parent,
                mode: ChildTargetMode::Region(*rid),
                anchor_capture: Some(slot),
            },
        };
        f(&mut sub)
    }
}
