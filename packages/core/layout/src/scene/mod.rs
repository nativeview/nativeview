//! [`LaidOutScene`]: one surface's laid-out view of a `NodeStore` shared by every native backend
//! and `nativeview-runtime` — the layout engine, viewport, text measurer, interaction pseudo-state
//! ([`InteractionTracker`]), scroll offsets, and reusable zero-alloc hit-walk scratch.
//!
//! Backends keep only what is theirs: `HeadlessBackend` adds mutation tracking and Frame-0
//! export, `SkiaBackend` adds painting, text focus, and motion, and `nativeview-runtime` adds the
//! zero-copy `NvSceneView` publisher (the only one) and C ABI.

mod cascade_support;
mod close_request;
mod color_scheme;
mod commit;
mod events;
mod focus_recovery;
mod focus_traversal;
mod hit;
mod hooks;
mod interaction;
mod light;
mod overlay;
pub mod pointer;
pub mod top_layer_conformance;
mod scroll;
mod snapshot;
pub mod stacking;
mod style_cascade;
mod text_overflow;
pub(crate) use style_cascade::state_rules_patch_direction;
pub use style_cascade::{
    EffectiveBox, NoResponsivePatches, ResponsivePatches, StyleCascade, state_rules_patch_box,
};

use std::cell::Cell;
use std::sync::Arc;

use nativeview_engine::drag::DragPayloadRegistry;
use nativeview_engine::ext::slot_registry::SlotRegistry;
use nativeview_engine::{InteractionTracker, LayoutRect, Viewport};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, SurfaceEventTracker};
use nativeview_tables::tables::{Interaction, Layout as NvLayout, Scroll};

use crate::{
    DynLayoutEngine, HeuristicTextMeasurer, LeafHitTestHook, LeafMeasureHook,
    ParagraphStore, SizeConstraints, StoreLayoutEngine, SurfaceMeasure,
    TextMeasurer, TopLayerIndex,
};
#[cfg(feature = "taffy")]
use crate::TaffyStoreLayout;

pub use close_request::CloseRequestAction;
pub use color_scheme::{color_scheme_inputs_touched, outermost_color_scheme};
pub use commit::{CommitHooks, CommitOutcome, NoCommitHooks};
pub use focus_traversal::{
    FocusTraversalCtx, FocusTraversalOutcome, FocusTraversalPolicy, FocusTraversalScratch,
    FocusTraverseFlags, FocusTraverseOutFlags, TabOrderPolicy,
};
pub use pointer::SceneGeometry;
pub use interaction::InteractionChange;
pub use events::LAYOUT_HYSTERESIS_PX;
pub use light::{PressOutcome, PressedOverlay, TopLayerPress, hide_popovers_until, top_layer_press};
pub use overlay::scene::OverlayState;
pub use overlay::resolved::{ResolvedOverlay, close_request_owner, topmost_modal_index};
pub use scroll::{
    AxisAnchorTarget, MaintainAnchorParams, ScrollAnchorBox, ScrollChainOutcome, ScrollOffsets,
    axis_anchor_is_partial, compute_axis_anchor_target, push_unique_node,
    store_find_maintain_anchor, store_maintain_container_affected,
    store_resolve_maintain_list_parent,
};
pub use scroll::engine::{
    InstantScrollPhysics, ScrollAxis, ScrollBoundsLookup, ScrollContainerCtx, ScrollDeltaResult,
    ScrollGestureEnd, ScrollInputKind, ScrollPhysicsEngine, ScrollTimestampMs, ScrollTouchPhase,
    default_px_per_line, normalize_shift_wheel,
};
pub use scroll::snap::{
    AxisSnapParams, ResolvedSnapTarget, SceneSnapItemIter, SnapItemSpan, SnapItemStyle, item_snap_offset,
    resolve_axis_snap, resolve_axis_snap_iter, resolve_scene_active_snap_index,
    resolve_scene_axis_snap, scroll_snap_proximity_threshold,
};
pub use scroll::extent::{
    SCROLLBAR_THUMB_COLOR, compute_scroll_content_size, effective_scrollbar_content,
    for_each_scrollbar_thumb_geom, intersect_rects, intersects_clip, scrollbar_thumb_drag_offset,
    scrollbar_thumbs, shows_scrollbars,
};
pub use hit::{
    EpochTransformOverrides, HitOverrideSourceId, HitOverrides, TransformOverrides,
};
pub use snapshot::{layout_snapshot_of, visual_snapshot_of};
pub use stacking::{
    BAND_CULL_MIN_ITEMS, BandAxis, CS_CLIPS, CS_HAS_SCROLL, CS_IS_STICKY, CS_IS_TOP_LAYER,
    CS_IS_TRANSFORM, ClipScrollIdx, ClipScrollNode, ItemCount, ItemOutsetPads, ItemPaintPhase,
    SCOPE_ALL_DESC_CLIPPED, SCOPE_CLIPS, SCOPE_HAS_CLIPPING_DESCENDANT, SCOPE_HAS_SCROLL,
    SCOPE_IS_MODAL, SCOPE_IS_STICKY, SCOPE_IS_TOP_LAYER, SPATIAL_GRID_THRESHOLD,
    SceneStackingStyleSource, ScopeBand, ScopeIdx, ScopeKind, ScopeSpatialGrid, StackingBucket,
    StackingItem, StackingNodeRole, StackingOverrides, StackingPlan, StackingScope,
    StackingStyleSource, TopLayerScope, ZOrder, bucket_for_sc_z,
    classify_node_sc_with_parent_display, resolve_node_sc_state, visible_item_band,
    visible_point_band,
};

/// One surface's laid-out view of a `NodeStore`.
///
/// Holds zero copies of the tree: every query reads `&NodeStore` plus the engine's rects.
pub struct LaidOutScene<L: StoreLayoutEngine = DynLayoutEngine> {
    pub(crate) layout: L,
    pub(crate) viewport: Viewport,
    pub(crate) text_measurer: Arc<dyn TextMeasurer>,
    pub(crate) interaction: InteractionTracker,
    pub(crate) interaction_epoch: u64,
    pub(crate) interaction_epochs: cascade_support::InteractionEpochs,
    /// Core gesture arenas of the active pointers (`scene::pointer::gesture`).
    pub(crate) gestures: nativeview_engine::ext::gesture::GestureArenas,
    /// Resolved live OS gesture settings (`set_gesture_settings`).
    pub(crate) gesture: nativeview_abi::runtime::NvGestureSettings,
    /// The installed gesture engine (`pointer::engine`); `None`: the core arenas alone.
    pub(crate) gesture_engine: Option<Box<dyn pointer::GestureEngine>>,
    /// The node whose long press opened a menu, while core scrubs that menu with the raw samples
    /// of the same contact (`pointer::scrub`); `None`: a host feeds the scrub, or there is none.
    pub(crate) scrub_trigger: Option<NodeId>,
    /// See `set_menu_trigger`.
    pub(crate) menu_trigger: Option<fn(&NodeStore, NodeId) -> bool>,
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
    pub(crate) stacking_cache_overrides: Cell<StackingOverrideState>,
    pub(crate) stacking_bands_epoch: Cell<u64>,
    pub(crate) stacking_build_count: Cell<u64>,
    pub(crate) hit_scratch: Cell<hit::HitScratch>,
    /// Cached `(store instance_id, rules epoch, any StateRules/Responsive patches hit_outset)`.
    pub(crate) hit_outset_rules: Cell<(u64, u64, bool)>,
    pub(crate) layout_epoch: u64,
    pub(crate) last_layout_ran: bool,
    pub(crate) commit_changed_rects: Vec<NodeId>,
    pub(crate) commit_changed_marks: Vec<u32>,
    pub(crate) commit_changed_epoch: u32,
    pub(crate) commit_changed_override: Option<bool>,
    pub(crate) layout_emit_marks: Vec<u32>,
    pub(crate) layout_emit_epoch: u32,
    pub(crate) layout_dfs_scratch: Vec<NodeId>,
    pub(crate) layout_listeners: SurfaceEventTracker,
    pub(crate) layout_listeners_store_id: u64,
    pub(crate) last_resize_sizes: Vec<events::ResizeTrackSlot>,
    pub(crate) layout_commit_epoch: u64,
    pub(crate) focus_dfs_scratch: Vec<NodeId>,
    pub(crate) focus_policy: Box<dyn FocusTraversalPolicy>,
    pub(crate) focus_scratch: FocusTraversalScratch,
    pub(crate) last_focus_transition: Option<(Option<NodeId>, Option<NodeId>, bool)>,
    pub(crate) measure_hooks: SlotRegistry<Arc<dyn LeafMeasureHook>>,
    pub(crate) drag_contributors: DragPayloadRegistry,
    pub(crate) hit_test_hooks: SlotRegistry<Arc<dyn LeafHitTestHook>>,
    /// `(paragraph slot, content width)` scratch of [`Self::apply_text_overflow`].
    pub(crate) text_overflow_roots: Vec<(u32, f32)>,
    /// Paragraph epoch the `text-overflow` cuts were last applied at.
    pub(crate) text_overflow_epoch: u64,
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
    stacking_epoch: u64,
    interaction_epoch: u64,
    overlay_gen: u64,
    responsive_epoch: u64,
}

/// Cached override provenance of `LaidOutScene::stacking_cache`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum StackingOverrideState {
    /// Built without live overrides (`with_stacking_plan`).
    #[default]
    None,
    /// Built (or verified clean) against an epoch-bearing [`HitOverrides`] at `(source_id, epoch)`.
    Epoch(HitOverrideSourceId, u64),
    /// Built against an unkeyed [`HitOverrides`] (`overrides_epoch() == None`).
    Unkeyed,
}

#[cfg(feature = "taffy")]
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
        nativeview_tables::tables::register_core_tables();
        layout.set_text_measurer(Arc::clone(&text_measurer));
        let mut layout_listeners = SurfaceEventTracker::new();
        layout_listeners.track::<NvLayout>();
        Self {
            layout,
            viewport: Viewport::default(),
            text_measurer,
            interaction: InteractionTracker::new(),
            interaction_epoch: 1,
            interaction_epochs: cascade_support::InteractionEpochs::new(),
            gestures: Default::default(),
            gesture: nativeview_abi::runtime::NvGestureSettings::DEFAULT,
            gesture_engine: None,
            scrub_trigger: None,
            menu_trigger: None,
            overlay_scrollbars: false,
            scrollbar_drag: None,
            scroll: ScrollOffsets::default(),
            scroll_bounds_cache: Cell::new(scroll::bounds_cache::ScrollBoundsCache::default()),
            scroll_physics: Box::new(InstantScrollPhysics),
            overlays: OverlayState::default(),
            stacking_cache: Cell::new(StackingPlan::default()),
            stacking_cache_key: Cell::new(StackingCacheKey::default()),
            stacking_cache_overrides: Cell::new(StackingOverrideState::None),
            stacking_bands_epoch: Cell::new(0),
            stacking_build_count: Cell::new(0),
            hit_scratch: Cell::new(hit::HitScratch::default()),
            hit_outset_rules: Cell::new((0, 0, false)),
            layout_epoch: 0,
            last_layout_ran: false,
            commit_changed_rects: Vec::new(),
            commit_changed_marks: Vec::new(),
            commit_changed_epoch: 0,
            commit_changed_override: None,
            layout_emit_marks: Vec::new(),
            layout_emit_epoch: 0,
            layout_dfs_scratch: Vec::new(),
            layout_listeners,
            layout_listeners_store_id: 0,
            last_resize_sizes: Vec::new(),
            layout_commit_epoch: 0,
            focus_dfs_scratch: Vec::new(),
            focus_policy: Box::new(TabOrderPolicy),
            focus_scratch: FocusTraversalScratch::default(),
            last_focus_transition: None,
            measure_hooks: SlotRegistry::new(),
            drag_contributors: DragPayloadRegistry::new(),
            hit_test_hooks: SlotRegistry::new(),
            text_overflow_roots: Vec::new(),
            text_overflow_epoch: 0,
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
        if self.viewport.scale_factor.to_bits() != viewport.scale_factor.to_bits() {
            self.text_measurer.clear_cache();
        }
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
        if let Some(paras) = self.layout.paragraphs_mut() {
            paras.invalidate_text_overflow();
        }
        self.text_overflow_epoch = 0;
        self.scroll_bounds_cache.get_mut().invalidate_all();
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
        self.last_resize_sizes.fill(events::ResizeTrackSlot::UNEMITTED);
        LaidOutScene {
            layout: next,
            viewport: self.viewport,
            text_measurer: self.text_measurer,
            interaction: self.interaction,
            interaction_epoch: self.interaction_epoch,
            interaction_epochs: self.interaction_epochs,
            gestures: self.gestures,
            gesture: self.gesture,
            gesture_engine: self.gesture_engine,
            scrub_trigger: self.scrub_trigger,
            menu_trigger: self.menu_trigger,
            overlay_scrollbars: self.overlay_scrollbars,
            scrollbar_drag: None,
            scroll: self.scroll,
            scroll_bounds_cache: self.scroll_bounds_cache,
            scroll_physics: self.scroll_physics,
            overlays: self.overlays,
            stacking_cache: self.stacking_cache,
            stacking_cache_key: self.stacking_cache_key,
            stacking_cache_overrides: self.stacking_cache_overrides,
            stacking_bands_epoch: Cell::new(0),
            stacking_build_count: self.stacking_build_count,
            hit_scratch: self.hit_scratch,
            hit_outset_rules: self.hit_outset_rules,
            layout_epoch: self.layout_epoch.wrapping_add(1),
            last_layout_ran: self.last_layout_ran,
            commit_changed_rects: Vec::new(),
            commit_changed_marks: Vec::new(),
            commit_changed_epoch: 0,
            commit_changed_override: None,
            layout_emit_marks: self.layout_emit_marks,
            layout_emit_epoch: self.layout_emit_epoch,
            layout_dfs_scratch: self.layout_dfs_scratch,
            layout_listeners: self.layout_listeners,
            layout_listeners_store_id: self.layout_listeners_store_id,
            last_resize_sizes: self.last_resize_sizes,
            layout_commit_epoch: self.layout_commit_epoch,
            focus_dfs_scratch: self.focus_dfs_scratch,
            focus_policy: self.focus_policy,
            focus_scratch: self.focus_scratch,
            last_focus_transition: self.last_focus_transition,
            measure_hooks: self.measure_hooks,
            drag_contributors: self.drag_contributors,
            hit_test_hooks: self.hit_test_hooks,
            text_overflow_roots: self.text_overflow_roots,
            text_overflow_epoch: 0,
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
        self.last_resize_sizes.fill(events::ResizeTrackSlot::UNEMITTED);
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
        self.layout_commit_epoch = self.layout_commit_epoch.wrapping_add(1).max(1);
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
        self.sync_layout_listeners(store, changes);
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
        self.layout_commit_epoch = self.layout_commit_epoch.wrapping_add(1).max(1);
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
        self.apply_text_overflow(store, ran);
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
        if let Some(e) = self.gesture_engine.as_mut() {
            e.reset();
        }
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
        self.stacking_cache_overrides.set(StackingOverrideState::None);
        self.stacking_bands_epoch.set(0);
        self.hit_outset_rules.set((0, 0, false));
        self.layout_epoch = 0;
        self.last_layout_ran = false;
        self.commit_changed_rects.clear();
        self.commit_changed_marks.clear();
        self.commit_changed_epoch = 0;
        self.commit_changed_override = None;
        self.layout_emit_marks.clear();
        self.layout_emit_epoch = 0;
        self.layout_dfs_scratch.clear();
        self.layout_listeners.reset();
        self.layout_listeners_store_id = 0;
        self.last_resize_sizes.fill(events::ResizeTrackSlot::UNEMITTED);
        self.layout_commit_epoch = 0;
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

    /// Number of times this scene's cached [`StackingPlan`] has been rebuilt.
    #[inline]
    pub fn stacking_plan_build_count(&self) -> u64 {
        self.stacking_build_count.get()
    }
}
