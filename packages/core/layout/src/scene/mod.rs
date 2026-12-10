//! [`LaidOutScene`]: one surface's laid-out view of a `NodeStore` shared by every native backend
//! and `nativeview-runtime` — the layout engine, viewport, text measurer, interaction pseudo-state
//! ([`InteractionTracker`]), scroll offsets, and reusable zero-alloc hit-walk scratch.
//!
//! Backends keep only what is theirs: `HeadlessBackend` adds mutation tracking and Frame-0
//! export, `SkiaBackend` adds painting, text focus, and motion, and `nativeview-runtime` adds the
//! zero-copy `NvSceneView` publisher (the only one) and C ABI.

mod cascade_support;
mod close_request;
mod commit;
mod focus_recovery;
mod focus_traversal;
mod hit;
mod interaction;
mod light;
mod overlay;
pub mod pointer;
pub mod top_layer_conformance;
mod scroll;
mod snapshot;
pub mod stacking;
mod style_cascade;
#[cfg(test)]
mod style_cascade_tests;
pub(crate) use style_cascade::{
    state_rules_of, state_rules_patch_direction, state_rules_patch_transform,
};
pub use style_cascade::{
    EffectiveBox, NoResponsivePatches, ResponsivePatches, StyleCascade, state_rules_patch_box,
};

use std::cell::Cell;
use std::sync::Arc;

use nativeview_abi::DragPayload;
use nativeview_engine::drag::{DragPayloadContributor, DragPayloadRegistry};
use nativeview_engine::ext::slot_registry::SlotRegistry;
use nativeview_engine::{InteractionTracker, LayoutRect, Viewport};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableSet, TableSlot};
use nativeview_tables::tables::{Interaction, Scroll};

use crate::{
    HeuristicTextMeasurer, LeafHitOutcome, LeafHitTestContext, LeafHitTestHook, LeafMeasureHook,
    ParagraphStore, SizeConstraints, StoreLayoutEngine, SurfaceMeasure, TaffyStoreLayout,
    TextMeasurer, TopLayerIndex,
};

pub use close_request::CloseRequestAction;
pub use commit::{CommitHooks, CommitOutcome, NoCommitHooks};
pub use focus_traversal::{
    FocusTraversalCtx, FocusTraversalOutcome, FocusTraversalPolicy, FocusTraversalScratch,
    FocusTraverseFlags, FocusTraverseOutFlags, TabOrderPolicy,
};
pub use pointer::SceneGeometry;
pub use interaction::InteractionChange;
pub use light::{PressOutcome, PressedOverlay, TopLayerPress, hide_popovers_until, top_layer_press};
pub use overlay::scene::OverlayState;
pub use overlay::resolved::{ResolvedOverlay, close_request_owner, topmost_modal_index};
pub use scroll::{
    AxisAnchorTarget, MaintainAnchorParams, ScrollChainOutcome, ScrollOffsets,
    axis_anchor_is_partial, compute_axis_anchor_target, push_unique_node,
    store_find_maintain_anchor, store_is_rtl, store_maintain_container_affected,
    store_resolve_maintain_list_parent,
};
pub use scroll::engine::{
    InstantScrollPhysics, ScrollAxis, ScrollBoundsLookup, ScrollContainerCtx, ScrollDeltaResult,
    ScrollGestureEnd, ScrollInputKind, ScrollPhysicsEngine, ScrollTimestampMs, ScrollTouchPhase,
    default_px_per_line, normalize_shift_wheel,
};
pub use scroll::extent::{
    SCROLLBAR_THUMB_COLOR, compute_scroll_content_size, effective_scrollbar_content,
    for_each_scrollbar_thumb_geom, intersect_rects, intersects_clip, scrollbar_thumb_drag_offset,
    scrollbar_thumbs, shows_scrollbars,
};
pub use hit::{HitOverrides, TransformOverrides};
pub use snapshot::{layout_snapshot_of, visual_snapshot_of};
pub use stacking::{
    BAND_CULL_MIN_ITEMS, BandAxis, CS_CLIPS, CS_HAS_SCROLL, CS_IS_STICKY, CS_IS_TOP_LAYER,
    CS_IS_TRANSFORM, ClipScrollIdx, ClipScrollNode, ItemCount, ItemOutsetPads, ItemPaintPhase,
    SCOPE_ALL_DESC_CLIPPED, SCOPE_CLIPS, SCOPE_HAS_CLIPPING_DESCENDANT, SCOPE_HAS_SCROLL,
    SCOPE_IS_MODAL, SCOPE_IS_STICKY, SCOPE_IS_TOP_LAYER, SceneStackingStyleSource, ScopeBand,
    ScopeIdx, ScopeKind, StackingBucket, StackingItem, StackingNodeRole, StackingOverrides,
    StackingPlan, StackingScope, StackingStyleSource, TopLayerScope, ZOrder, bucket_for_sc_z,
    classify_node_sc_with_parent_display, resolve_node_sc_state, visible_item_band,
    visible_point_band,
};

/// One surface's laid-out view of a `NodeStore`.
///
/// Holds zero copies of the tree: every query reads `&NodeStore` plus the engine's rects.
pub struct LaidOutScene<L: StoreLayoutEngine = TaffyStoreLayout> {
    pub(crate) layout: L,
    pub(crate) viewport: Viewport,
    pub(crate) text_measurer: Arc<dyn TextMeasurer>,
    pub(crate) interaction: InteractionTracker,
    pub(crate) interaction_epoch: u64,
    /// Core gesture arenas of the active pointers (`scene::pointer::gesture`).
    pub(crate) gestures: nativeview_engine::ext::gesture::GestureArenas,
    /// Resolved live OS gesture settings (`set_gesture_settings`).
    pub(crate) gesture: nativeview_abi::runtime::NvGestureSettings,
    /// The installed gesture engine (`pointer::engine`); `None`: the core arenas alone.
    pub(crate) gesture_engine: Option<Box<dyn pointer::GestureEngine>>,
    /// Opt-in core overlay scrollbar thumb drag (`SkiaBackend`, Windows D2D).
    pub(crate) overlay_scrollbars: bool,
    pub(crate) scrollbar_drag: Option<pointer::ScrollbarDrag>,
    pub(crate) scroll: ScrollOffsets,
    pub(crate) scroll_bounds_cache: Cell<scroll::bounds_cache::ScrollBoundsCache>,
    pub(crate) scroll_physics: Box<dyn ScrollPhysicsEngine>,
    pub(crate) overlays: OverlayState,
    /// Cached reusable CSS 2.1 Appendix E stacking plan for hit-testing (retains capacity across
    /// rebuilds for 0 steady-state heap allocations). Keyed by [`StackingCacheKey`].
    pub(crate) stacking_cache: Cell<StackingPlan>,
    pub(crate) stacking_cache_key: Cell<StackingCacheKey>,
    pub(crate) stacking_cache_has_tf_override: Cell<bool>,
    pub(crate) stacking_bands_epoch: Cell<u64>,
    pub(crate) layout_epoch: u64,
    pub(crate) last_layout_ran: bool,
    pub(crate) commit_changed_rects: Vec<NodeId>,
    pub(crate) commit_changed_marks: Vec<u32>,
    pub(crate) commit_changed_epoch: u32,
    pub(crate) commit_changed_override: Option<bool>,
    pub(crate) layout_emit_marks: Vec<u32>,
    pub(crate) layout_emit_epoch: u32,
    pub(crate) layout_dfs_scratch: Vec<NodeId>,
    pub(crate) focus_dfs_scratch: Vec<NodeId>,
    pub(crate) focus_policy: Box<dyn FocusTraversalPolicy>,
    pub(crate) focus_scratch: FocusTraversalScratch,
    pub(crate) last_focus_transition: Option<(Option<NodeId>, Option<NodeId>, bool)>,
    pub(crate) measure_hooks: SlotRegistry<Arc<dyn LeafMeasureHook>>,
    pub(crate) drag_contributors: DragPayloadRegistry,
    pub(crate) hit_test_hooks: SlotRegistry<Arc<dyn LeafHitTestHook>>,
}

/// [`LaidOutScene::style_cascade`] from disjoint field borrows (callers also hold `&mut`
/// scratch or the focus anchor).
#[inline]
pub(crate) fn cascade_of<'a, L: StoreLayoutEngine>(
    layout: &'a L,
    interaction: &'a InteractionTracker,
) -> StyleCascade<'a, L> {
    StyleCascade {
        responsive: layout,
        interaction: Some(interaction),
        inert: None,
    }
}

/// Everything a cached [`StackingPlan`] depends on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct StackingCacheKey {
    store: u64,
    commit_epoch: u64,
    interaction_epoch: u64,
    overlay_gen: u64,
    responsive_epoch: u64,
}

impl Default for LaidOutScene<TaffyStoreLayout> {
    fn default() -> Self {
        Self::new(TaffyStoreLayout::new())
    }
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Wraps `layout`, installing the deterministic [`HeuristicTextMeasurer`].
    pub fn new(layout: L) -> Self {
        Self::with_text_measurer(layout, Arc::new(HeuristicTextMeasurer))
    }

    /// Wraps `layout` and installs `text_measurer` into it.
    pub fn with_text_measurer(mut layout: L, text_measurer: Arc<dyn TextMeasurer>) -> Self {
        layout.set_text_measurer(Arc::clone(&text_measurer));
        Self {
            layout,
            viewport: Viewport::default(),
            text_measurer,
            interaction: InteractionTracker::new(),
            interaction_epoch: 1,
            gestures: Default::default(),
            gesture: nativeview_abi::runtime::NvGestureSettings::DEFAULT,
            gesture_engine: None,
            overlay_scrollbars: false,
            scrollbar_drag: None,
            scroll: ScrollOffsets::default(),
            scroll_bounds_cache: Cell::new(scroll::bounds_cache::ScrollBoundsCache::default()),
            scroll_physics: Box::new(InstantScrollPhysics),
            overlays: OverlayState::default(),
            stacking_cache: Cell::new(StackingPlan::default()),
            stacking_cache_key: Cell::new(StackingCacheKey::default()),
            stacking_cache_has_tf_override: Cell::new(false),
            stacking_bands_epoch: Cell::new(0),
            layout_epoch: 0,
            last_layout_ran: false,
            commit_changed_rects: Vec::new(),
            commit_changed_marks: Vec::new(),
            commit_changed_epoch: 0,
            commit_changed_override: None,
            layout_emit_marks: Vec::new(),
            layout_emit_epoch: 0,
            layout_dfs_scratch: Vec::new(),
            focus_dfs_scratch: Vec::new(),
            focus_policy: Box::new(TabOrderPolicy),
            focus_scratch: FocusTraversalScratch::default(),
            last_focus_transition: None,
            measure_hooks: SlotRegistry::new(),
            drag_contributors: DragPayloadRegistry::new(),
            hit_test_hooks: SlotRegistry::new(),
        }
    }

    /// Returns the active [`StoreLayoutEngine`]'s diagnostic name (e.g. `"taffy"`).
    #[inline]
    pub fn layout_engine_name(&self) -> &'static str {
        self.layout.name()
    }

    /// Returns a shared reference to the underlying [`StoreLayoutEngine`].
    #[inline]
    pub fn layout_engine(&self) -> &L {
        &self.layout
    }

    /// Returns a mutable reference to the underlying [`StoreLayoutEngine`].
    #[inline]
    pub fn layout_engine_mut(&mut self) -> &mut L {
        &mut self.layout
    }

    /// Returns the currently configured [`Viewport`].
    #[inline]
    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    /// Sets the viewport; returns `true` when it changed (the next pass re-runs layout).
    pub fn set_viewport(&mut self, viewport: Viewport) -> bool {
        let changed = self.viewport != viewport;
        self.viewport = viewport;
        changed
    }

    /// Sets the `@media` environment (color scheme, reduced motion, pointer; the viewport size
    /// comes from [`Self::set_viewport`]). Returns `true` when it changed (the next pass
    /// re-resolves `@media` / `@container` rules).
    pub fn set_media_env(&mut self, env: nativeview_tables::media::MediaEnv) -> bool {
        let changed = self.layout.set_media_env(env);
        if changed {
            self.scroll_bounds_cache.get_mut().invalidate_all();
        }
        changed
    }

    /// Returns the currently active `@media` environment.
    #[inline]
    pub fn media_env(&self) -> nativeview_tables::media::MediaEnv {
        self.layout.media_env()
    }

    /// Returns the currently installed [`TextMeasurer`].
    #[inline]
    pub fn text_measurer(&self) -> &Arc<dyn TextMeasurer> {
        &self.text_measurer
    }

    /// Installs a new [`TextMeasurer`] on both the scene and its underlying layout engine.
    pub fn set_text_measurer(&mut self, measurer: Arc<dyn TextMeasurer>) {
        self.text_measurer = Arc::clone(&measurer);
        self.layout.set_text_measurer(measurer);
        self.scroll_bounds_cache.get_mut().invalidate_all();
    }

    /// Registers an intrinsic [`LeafMeasureHook`] for `slot` (mirrored across engine swaps).
    pub fn register_measure_hook(&mut self, slot: TableSlot, hook: Arc<dyn LeafMeasureHook>) -> bool {
        self.measure_hooks.register(slot, Arc::clone(&hook), TableSet::EMPTY);
        self.layout.register_measure_hook(slot, hook)
    }

    /// Removes any [`LeafMeasureHook`] registered at `slot`, returning `true` when removed.
    pub fn unregister_measure_hook(&mut self, slot: TableSlot) -> bool {
        let removed_mirror = self.measure_hooks.unregister(slot).is_some();
        let removed_layout = self.layout.unregister_measure_hook(slot);
        removed_mirror || removed_layout
    }

    /// Registers a [`DragPayloadContributor`] for nodes carrying `slot`, returning `true` when
    /// an existing contributor at `slot` was replaced.
    pub fn register_drag_contributor(
        &mut self,
        slot: TableSlot,
        contributor: Arc<dyn DragPayloadContributor>,
    ) -> bool {
        self.drag_contributors.register(slot, contributor)
    }

    /// Removes any [`DragPayloadContributor`] registered at `slot`, returning `true` if removed.
    pub fn unregister_drag_contributor(&mut self, slot: TableSlot) -> bool {
        self.drag_contributors.unregister(slot)
    }

    /// Borrows this scene's [`DragPayloadRegistry`].
    #[inline]
    pub fn drag_contributors(&self) -> &DragPayloadRegistry {
        &self.drag_contributors
    }

    /// Resolves an internal drag-start [`DragPayload`] for `node` via registered
    /// [`DragPayloadContributor`]s (explicit non-empty `explicit_data` takes precedence).
    #[inline]
    pub fn resolve_internal_drag_payload(
        &self,
        store: &NodeStore,
        node: NodeId,
        explicit_mime: &str,
        explicit_data: &str,
    ) -> DragPayload {
        self.drag_contributors
            .resolve_internal_payload(store, node, explicit_mime, explicit_data)
    }

    /// Registers a [`LeafHitTestHook`] for nodes carrying `slot`, returning `true` when an
    /// existing hook at `slot` was replaced.
    pub fn register_hit_test_hook(
        &mut self,
        slot: TableSlot,
        hook: Arc<dyn LeafHitTestHook>,
    ) -> bool {
        self.hit_test_hooks.register(slot, hook, TableSet::EMPTY)
    }

    /// Removes any [`LeafHitTestHook`] registered at `slot`, returning `true` if one was removed.
    pub fn unregister_hit_test_hook(&mut self, slot: TableSlot) -> bool {
        self.hit_test_hooks.unregister(slot).is_some()
    }

    /// Returns `true` when a [`LeafHitTestHook`] is registered at `slot`.
    #[inline]
    pub fn has_hit_test_hook(&self, slot: TableSlot) -> bool {
        self.hit_test_hooks.get(slot).is_some()
    }

    /// Returns `true` when any registered [`LeafHitTestHook`] matching `node` reports Step 7
    /// foreground content (1-bit fast path when empty).
    #[inline]
    pub fn has_leaf_foreground(&self, store: &NodeStore, node: NodeId) -> bool {
        if self.hit_test_hooks.is_empty() {
            return false;
        }
        let mask = store.node_tables(node).raw();
        self.hit_test_hooks
            .any_in_mask(mask, |h| h.has_foreground(store, node))
    }

    /// Evaluates registered [`LeafHitTestHook::hit_test`] hooks for `node` at node-local
    /// `(local_x, local_y)` inside `(width, height)`. Empty registry exits in 1 branch with
    /// zero allocations and returns `true` (standard border-box hit).
    #[inline]
    pub fn leaf_hit_test(
        &self,
        store: &NodeStore,
        node: NodeId,
        local_x: f32,
        local_y: f32,
        width: f32,
        height: f32,
    ) -> bool {
        if self.hit_test_hooks.is_empty() {
            return true;
        }
        let mask = store.node_tables(node).raw();
        if (mask & self.hit_test_hooks.registered_mask()) == 0 {
            return true;
        }
        let ctx = LeafHitTestContext {
            store,
            node,
            local_x,
            local_y,
            width,
            height,
        };
        self.hit_test_hooks
            .find_map_in_mask(mask, |h| match h.hit_test(&ctx) {
                LeafHitOutcome::Defer => None,
                LeafHitOutcome::Hit => Some(true),
                LeafHitOutcome::Miss => Some(false),
            })
            .unwrap_or(true)
    }

    /// Hot-swaps the layout engine, keeping viewport, text measurer, scroll, and interaction
    /// state. Resolved overlays belong to the old engine's top-layer index and are dropped; follow
    /// with [`Self::commit_frame`] (empty or full `ChangeSet`) to lay out and re-resolve them.
    pub fn swap_layout_engine<L2: StoreLayoutEngine>(mut self, mut next: L2) -> LaidOutScene<L2> {
        next.set_text_measurer(Arc::clone(&self.text_measurer));
        next.set_media_env(self.layout.media_env());
        for &slot in self.measure_hooks.order_slots() {
            if let Some(hook) = self.measure_hooks.get(slot) {
                next.register_measure_hook(slot, Arc::clone(hook));
            }
        }
        self.overlays.clear();
        self.scroll_bounds_cache.get_mut().reset();
        LaidOutScene {
            layout: next,
            viewport: self.viewport,
            text_measurer: self.text_measurer,
            interaction: self.interaction,
            interaction_epoch: self.interaction_epoch,
            gestures: self.gestures,
            gesture: self.gesture,
            gesture_engine: self.gesture_engine,
            overlay_scrollbars: self.overlay_scrollbars,
            scrollbar_drag: None,
            scroll: self.scroll,
            scroll_bounds_cache: self.scroll_bounds_cache,
            scroll_physics: self.scroll_physics,
            overlays: self.overlays,
            stacking_cache: self.stacking_cache,
            stacking_cache_key: self.stacking_cache_key,
            stacking_cache_has_tf_override: self.stacking_cache_has_tf_override,
            stacking_bands_epoch: Cell::new(0),
            layout_epoch: self.layout_epoch.wrapping_add(1),
            last_layout_ran: self.last_layout_ran,
            commit_changed_rects: Vec::new(),
            commit_changed_marks: Vec::new(),
            commit_changed_epoch: 0,
            commit_changed_override: None,
            layout_emit_marks: self.layout_emit_marks,
            layout_emit_epoch: self.layout_emit_epoch,
            layout_dfs_scratch: self.layout_dfs_scratch,
            focus_dfs_scratch: self.focus_dfs_scratch,
            focus_policy: self.focus_policy,
            focus_scratch: self.focus_scratch,
            last_focus_transition: self.last_focus_transition,
            measure_hooks: self.measure_hooks,
            drag_contributors: self.drag_contributors,
            hit_test_hooks: self.hit_test_hooks,
        }
    }

    /// Whether the most recent [`Self::recompute_layout`] / commit actually ran a layout pass.
    #[inline]
    pub fn last_layout_ran(&self) -> bool {
        self.last_layout_ran
    }

    /// Replaces the layout engine in-place when keeping the same engine type `L` (e.g.,
    /// `DynLayoutEngine`), avoiding any intermediate allocation.
    pub fn replace_layout_engine(&mut self, mut next: L) {
        next.set_text_measurer(Arc::clone(&self.text_measurer));
        next.set_media_env(self.layout.media_env());
        for &slot in self.measure_hooks.order_slots() {
            if let Some(hook) = self.measure_hooks.get(slot) {
                next.register_measure_hook(slot, Arc::clone(hook));
            }
        }
        self.layout = next;
        self.overlays.clear();
        self.scroll_bounds_cache.get_mut().reset();
        self.layout_epoch = self.layout_epoch.wrapping_add(1);
        self.commit_changed_override = None;
    }

    /// Absolute (surface-space) rect of `id` from the latest layout pass.
    #[inline]
    pub fn layout_of(&self, id: NodeId) -> Option<LayoutRect> {
        self.layout.layout_of(id)
    }

    /// Exact nodes whose committed absolute layout rect changed during the latest layout pass (or
    /// the union across both layout passes of a focus-recovery commit), or `None` when callers
    /// must fall back to scanning all live nodes (e.g. dead root or an engine without incremental
    /// rect tracking).
    #[inline]
    pub fn changed_rects(&self) -> Option<&[NodeId]> {
        match self.commit_changed_override {
            None => self.layout.changed_rects(),
            Some(true) => Some(&self.commit_changed_rects),
            Some(false) => None,
        }
    }

    /// Borrowed compiled [`ParagraphStore`] from the active layout engine.
    #[inline]
    pub fn paragraphs(&self) -> Option<&ParagraphStore> {
        self.layout.paragraphs()
    }

    /// Mutable borrow of the compiled [`ParagraphStore`] from the active layout engine.
    #[inline]
    pub fn paragraphs_mut(&mut self) -> Option<&mut ParagraphStore> {
        self.layout.paragraphs_mut()
    }

    /// The layout engine's [`TopLayerIndex`]: which overlay roots are hoisted, in paint order.
    #[inline]
    pub fn top_layer(&self) -> &TopLayerIndex {
        self.layout.top_layer()
    }

    /// The topmost (last painted) resolved modal overlay: what hit-testing blocks below and what
    /// accessibility (`A11yGeometryProvider::topmost_modal`) emits from.
    #[inline]
    pub fn topmost_modal(&self) -> Option<NodeId> {
        self.overlays.topmost_modal()
    }

    /// `true` when a modal is open and `id` is neither inside the topmost modal's subtree nor
    /// inside a top-layer overlay painted above it. The one modal-inertness rule shared by
    /// scroll chaining, hit-testing, focus, and accessibility (all read resolved overlays).
    #[inline]
    pub fn is_inert_under_modal(&self, store: &NodeStore, id: NodeId) -> bool {
        self.overlays.is_inert_under_modal(store, id)
    }

    /// Syncs interaction removals/disabled state, scroll removals, and layout changes without
    /// running the layout pass yet.
    fn sync_changes(&mut self, store: &NodeStore, changes: &ChangeSet) {
        for &id in &changes.removed {
            let _ = self.interaction.remove_node_slice(id);
            self.scroll.remove(id);
            self.scroll_physics.cancel_node(id);
            self.bump_interaction_epoch();
        }
        if let Some(tc) = changes.table(Scroll::slot()) {
            for &id in &tc.detached {
                self.scroll.remove(id);
                self.scroll_physics.cancel_node(id);
            }
            for &id in &tc.nodes {
                let enabled = store.is_live(id)
                    && store
                        .try_row::<Scroll>(id)
                        .is_some_and(|s| s.maintain_visible_content_position());
                self.scroll.sync_maintain_node(id, enabled);
            }
        }
        for &id in changes.created.iter().chain(&changes.touched) {
            if !store.is_live(id) {
                continue;
            }
            let disabled = store
                .try_row::<Interaction>(id)
                .is_some_and(|i| i.disabled());
            if self.interaction.is_disabled(id) != disabled {
                let _ = self.interaction.set_disabled_slice(id, disabled);
                self.bump_interaction_epoch();
            }
        }
        if self.prune_disconnected_in_store(store) {
            self.bump_interaction_epoch();
        }
        if self.prune_invalid_captures(store) {
            self.bump_interaction_epoch();
        }
        self.sync_a11y_state_epoch(store, changes);
        self.layout
            .sync_changes_with_interaction(store, changes, Some(&self.interaction));
        let cascade = cascade_of(&self.layout, &self.interaction);
        self.scroll_bounds_cache.get_mut().sync_changes(
            store,
            changes,
            self.layout.responsive_epoch(),
            |id| cascade.display(store, id),
        );
    }

    /// Runs the engine's self-gated layout pass for the store root at the current viewport
    /// (state-rule re-layouts between commits; commits go through [`Self::commit_frame`]).
    pub fn recompute_layout(&mut self, store: &NodeStore) -> bool {
        self.commit_changed_override = None;
        self.capture_scroll_anchors(store);
        let ran = self.layout.compute_layout_with_interaction(
            store,
            NodeId::ROOT,
            self.viewport,
            Some(&self.interaction),
        );
        if ran {
            self.layout_epoch = self.layout_epoch.wrapping_add(1);
        }
        let changed_rects = self.layout.changed_rects();
        let resp_epoch = self.layout.responsive_epoch();
        let cascade = cascade_of(&self.layout, &self.interaction);
        self.scroll_bounds_cache.get_mut().after_layout(
            store,
            ran,
            changed_rects,
            resp_epoch,
            |id| cascade.display(store, id),
        );
        if !ran && self.scroll.last_top_spacers.is_empty() {
            self.scroll.captured_anchors.clear();
        }
        self.last_layout_ran = ran;
        ran
    }

    /// Pure sizing pass over the store root without mutating committed layout boxes or rects.
    pub fn measure_root(
        &mut self,
        store: &NodeStore,
        constraints: SizeConstraints,
        ideal: bool,
    ) -> SurfaceMeasure {
        self.layout
            .measure_root(store, NodeId::ROOT, constraints, ideal)
    }

    /// Clears layout, interaction, scroll, and overlay state (keeps viewport and text measurer).
    pub fn reset(&mut self) {
        self.layout.reset();
        self.interaction.clear();
        self.gestures.clear();
        self.scrollbar_drag = None;
        self.bump_interaction_epoch();
        self.scroll.clear();
        self.scroll_bounds_cache.get_mut().reset();
        self.scroll_physics.clear();
        self.overlays.clear();
        let mut plan = self.stacking_cache.take();
        plan.clear();
        self.stacking_cache.set(plan);
        self.stacking_cache_key.set(StackingCacheKey::default());
        self.stacking_cache_has_tf_override.set(false);
        self.stacking_bands_epoch.set(0);
        self.layout_epoch = 0;
        self.last_layout_ran = false;
        self.commit_changed_rects.clear();
        self.commit_changed_marks.clear();
        self.commit_changed_epoch = 0;
        self.commit_changed_override = None;
        self.layout_emit_marks.clear();
        self.layout_emit_epoch = 0;
        self.layout_dfs_scratch.clear();
        self.focus_dfs_scratch.clear();
        self.focus_scratch.clear();
        self.last_focus_transition = None;
    }

    /// Current length and high-water capacity of the reusable stacking-plan item buffer.
    #[inline]
    pub fn hit_scratch_stats(&self) -> (usize, usize) {
        let plan = self.stacking_cache.take();
        let stats = (plan.ordered_items.len(), plan.ordered_items.capacity());
        self.stacking_cache.set(plan);
        stats
    }
}
