//! [`LaidOutScene`]: one surface's laid-out view of a `NodeStore` shared by every native backend
//! and `nve-runtime` — the layout engine, viewport, text measurer, interaction pseudo-state
//! ([`InteractionTracker`]), scroll offsets, and reusable zero-alloc hit-walk scratch.
//!
//! Backends keep only what is theirs: `HeadlessBackend` adds mutation tracking and Frame-0
//! export, `SkiaBackend` adds painting, text focus, and motion, and `nve-runtime` adds the
//! zero-copy `NveSceneView` publisher (the only one) and C ABI.

mod focus_recovery;
mod hit_test;
mod hit_test_helpers;
mod interaction;
mod overlay_geometry;
mod overlay_scene;
mod scroll;
mod scroll_anchor;
mod scroll_chain;
mod scroll_physics;
mod scroll_physics_pool;
mod snapshot;
pub mod stacking;
mod stacking_build;
mod stacking_style;

use std::cell::Cell;
use std::sync::Arc;

use nve_engine::InteractionTracker;
use nve_tables::tables::{Interaction, Scroll};
use nve_engine::{LayoutRect, Viewport};
use nve_store::{ChangeSet, NodeId, NodeStore, NveTable};

use crate::{
    HeuristicTextMeasurer, ParagraphStore, SizeConstraints, StoreLayoutEngine, SurfaceMeasure,
    TaffyStoreLayout, TextMeasurer,
};

pub use hit_test_helpers::paragraph_content_insets;
pub use overlay_scene::{
    OverlayState, ResolvedOverlay, is_overlay_closed, is_subtree_closed_overlay,
};
pub use scroll::{
    ScrollChainOutcome, ScrollOffsets, compute_scroll_content_size, scroll_axes_allow,
};
pub use scroll_physics::{
    ActiveScrollAxis, AxisPhase, ScrollInputKind, ScrollPhysicsProfile, ScrollTouchPhase,
    normalize_shift_wheel, rubber_band_forward, rubber_band_inverse,
};
pub use scroll_physics_pool::{
    ActiveScrollEntry, MAX_ACTIVE_SCROLL_ENTRIES, ScrollPhysicsPool, ScrollTimestampMs,
};
pub use snapshot::{layout_snapshot_of, length_to_dim, visual_snapshot_of};
pub use stacking::{
    CS_CLIPS, CS_HAS_SCROLL, CS_IS_STICKY, CS_IS_TOP_LAYER, CS_IS_TRANSFORM, ClipScrollIdx,
    ClipScrollNode, ItemCount, ItemPaintPhase, SCOPE_HAS_BACKDROP_SCRIM, SCOPE_HAS_SCROLL,
    SCOPE_IS_MODAL, SCOPE_IS_STICKY, SCOPE_IS_TOP_LAYER, SceneStackingStyleSource, ScopeIdx,
    ScopeKind, StackingBucket, StackingItem, StackingPlan, StackingScope, StackingStyleSource,
    TopLayerScope, ZOrder, bucket_for_sc_z, classify_node_sc_with_parent_display,
    resolve_node_sc_state,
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
    pub(crate) scroll: ScrollOffsets,
    pub(crate) overlays: OverlayState,
    /// Cached reusable CSS 2.1 Appendix E stacking plan for hit-testing (retains capacity across
    /// rebuilds for 0 steady-state heap allocations). Keyed by `(store_id, commit_epoch,
    /// interaction_epoch, overlay_gen)`.
    pub(crate) stacking_cache: Cell<StackingPlan>,
    pub(crate) stacking_cache_key: Cell<(u64, u64, u64, u64)>,
    pub(crate) stacking_cache_has_tf_override: Cell<bool>,
    pub(crate) last_layout_ran: bool,
    pub(crate) focus_dfs_scratch: Vec<NodeId>,
    pub(crate) last_focus_transition: Option<(Option<NodeId>, Option<NodeId>, bool)>,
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
            scroll: ScrollOffsets::default(),
            overlays: OverlayState::default(),
            stacking_cache: Cell::new(StackingPlan::default()),
            stacking_cache_key: Cell::new((0, 0, 0, 0)),
            stacking_cache_has_tf_override: Cell::new(false),
            last_layout_ran: false,
            focus_dfs_scratch: Vec::new(),
            last_focus_transition: None,
        }
    }

    #[inline]
    pub fn layout_engine_name(&self) -> &'static str {
        self.layout.name()
    }

    #[inline]
    pub fn layout_engine(&self) -> &L {
        &self.layout
    }

    #[inline]
    pub fn layout_engine_mut(&mut self) -> &mut L {
        &mut self.layout
    }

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
    pub fn set_media_env(&mut self, env: nve_tables::media::MediaEnv) -> bool {
        self.layout.set_media_env(env)
    }

    #[inline]
    pub fn text_measurer(&self) -> &Arc<dyn TextMeasurer> {
        &self.text_measurer
    }

    pub fn set_text_measurer(&mut self, measurer: Arc<dyn TextMeasurer>) {
        self.text_measurer = Arc::clone(&measurer);
        self.layout.set_text_measurer(measurer);
    }

    /// Hot-swaps the layout engine, keeping viewport, text measurer, scroll, and interaction
    /// state. Follow with [`Self::recompute_layout`] for an immediate pass.
    pub fn swap_layout_engine<L2: StoreLayoutEngine>(self, mut next: L2) -> LaidOutScene<L2> {
        next.set_text_measurer(Arc::clone(&self.text_measurer));
        LaidOutScene {
            layout: next,
            viewport: self.viewport,
            text_measurer: self.text_measurer,
            interaction: self.interaction,
            interaction_epoch: self.interaction_epoch,
            scroll: self.scroll,
            overlays: self.overlays,
            stacking_cache: self.stacking_cache,
            stacking_cache_key: self.stacking_cache_key,
            stacking_cache_has_tf_override: self.stacking_cache_has_tf_override,
            last_layout_ran: self.last_layout_ran,
            focus_dfs_scratch: self.focus_dfs_scratch,
            last_focus_transition: self.last_focus_transition,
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
        self.layout = next;
    }

    /// Absolute (surface-space) rect of `id` from the latest layout pass.
    #[inline]
    pub fn layout_of(&self, id: NodeId) -> Option<LayoutRect> {
        self.layout.layout_of(id)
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

    /// Recompiles only paragraphs owning `dirty_nodes` after an interactive pseudo-state change.
    /// Returns `(layout_dirty_paragraphs, paint_dirty_paragraphs)`.
    #[inline]
    pub fn sync_interaction_paragraphs(
        &mut self,
        store: &NodeStore,
        dirty_nodes: &[NodeId],
    ) -> (&[NodeId], &[NodeId]) {
        self.layout
            .sync_interaction_paragraphs(store, &self.interaction, dirty_nodes)
    }

    /// Syncs interaction removals/disabled state, scroll removals, and layout changes without
    /// running the layout pass yet (useful when callers time layout separately).
    pub fn sync_changes(&mut self, store: &NodeStore, changes: &ChangeSet) {
        for &id in &changes.removed {
            let _ = self.interaction.remove_node_slice(id);
            self.scroll.remove(id);
            self.bump_interaction_epoch();
        }
        if let Some(tc) = changes.table(Scroll::slot()) {
            for &id in &tc.detached {
                self.scroll.remove(id);
            }
        }
        for &id in changes.created.iter().chain(&changes.touched) {
            if !store.is_live(id) {
                continue;
            }
            let disabled = store.try_row::<Interaction>(id).is_some_and(|i| i.disabled());
            if self.interaction.is_disabled(id) != disabled {
                let _ = self.interaction.set_disabled_slice(id, disabled);
                self.bump_interaction_epoch();
            }
        }
        if let Some(cap) = self.interaction.captured_node()
            && (!store.is_live(cap) || self.is_subtree_disabled(store, cap))
        {
            self.interaction.clear_capture();
            self.bump_interaction_epoch();
        }
        self.layout
            .sync_changes_with_interaction(store, changes, Some(&self.interaction));
    }

    /// Applies one committed `ChangeSet` and runs the layout engine's self-gated pass without
    /// running `reconcile_overlays` (used by backends that reconcile scroll offsets first and then
    /// reconcile overlays once).
    pub fn commit_without_overlays(&mut self, store: &NodeStore, changes: &ChangeSet) -> bool {
        self.sync_changes(store, changes);
        self.recompute_layout(store)
    }

    /// Applies one committed `ChangeSet`, runs the layout engine's self-gated pass, and reconciles
    /// open top-layer overlays when relevant state changed. Returns whether a layout pass ran.
    pub fn commit(&mut self, store: &NodeStore, changes: &ChangeSet) -> bool {
        let ran = self.commit_without_overlays(store, changes);
        self.reconcile_overlays_if_needed(store, changes, ran);
        let (_, focus_layout_ran) = self.reconcile_focus_after_commit(store);
        ran || focus_layout_ran
    }

    /// Runs the engine's self-gated layout pass for the store root at the current viewport.
    pub fn recompute_layout(&mut self, store: &NodeStore) -> bool {
        self.capture_scroll_anchors(store);
        let ran = self.layout.compute_layout_with_interaction(
            store,
            NodeId::ROOT,
            self.viewport,
            Some(&self.interaction),
        );
        if !ran {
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
        self.bump_interaction_epoch();
        self.scroll.clear();
        self.overlays.clear();
        let mut plan = self.stacking_cache.take();
        plan.clear();
        self.stacking_cache.set(plan);
        self.stacking_cache_key.set((0, 0, 0, 0));
        self.stacking_cache_has_tf_override.set(false);
        self.last_layout_ran = false;
        self.focus_dfs_scratch.clear();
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
