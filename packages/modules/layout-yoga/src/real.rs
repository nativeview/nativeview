//! Real React Native Yoga C++20 [`StoreLayoutEngine`] implementation.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nativeview_engine::ext::slot_registry::SlotRegistry;
use nativeview_engine::{InteractionTracker, LayoutRect, Viewport};
use nativeview_layout::overlay::{FittedOverlay, OverlayLimits, Size};
use nativeview_layout::{
    HeuristicTextMeasurer, LeafMeasureHook, ParagraphStore, ResolvedTextStyle, SizeConstraints,
    StoreLayoutEngine, SurfaceMeasure, TextMeasurer, TopLayerIndex,
};
use nativeview_store::{ChangeSet, NodeId, NodeStore, RowPatchView, TableSet, TableSlot};
use nativeview_tables::media::{ConditionalTier, MediaEnv};
use nativeview_tables::rules::RuleSummaryMask;

use crate::YogaUnavailableError;
use crate::ffi::{
    YGConfigRef, YGNodeRef, nv_yg_config_free, nv_yg_config_new,
    nv_yg_node_detach_and_clear, nv_yg_node_free, nv_yg_node_mark_dirty,
};
use crate::measure::YogaNodeEntry;
use crate::overlay_fit::YogaOverlayFit;
use crate::responsive::{MAX_CONTAINER_PASSES, YogaResponsiveState, display_env_of};

/// Real React Native Yoga C++20 implementation of [`StoreLayoutEngine`].
pub struct YogaLayoutEngine {
    pub(crate) config: YGConfigRef,
    pub(crate) nodes: HashMap<NodeId, YogaNodeEntry>,
    pub(crate) computed_rects: HashMap<NodeId, LayoutRect>,
    pub(crate) paragraphs: ParagraphStore,
    pub(crate) resolved_text: Vec<ResolvedTextStyle>,
    /// `@media` and `@container` query state shared with `nativeview_layout::responsive`.
    pub(crate) resp: YogaResponsiveState,
    pub(crate) resolved_rtl: Vec<bool>,
    /// Per-node `1` flag for `LeafMeasureHook` leaves in indefinite-height rows (strips speculative
    /// `known.height` inside `rust_measure_callback` with zero allocations).
    pub(crate) indef_row_leaves: Vec<u8>,
    /// Temporary `(host_id, border_box_width)` override during localized subtree relayout so
    /// percentage-bearing `calc(...)` children evaluate against the host's new width.
    pub(crate) calc_override_width: Option<(NodeId, f32)>,
    pub(crate) text_measurer: Arc<dyn TextMeasurer>,
    pub(crate) measure_hooks: SlotRegistry<Arc<dyn LeafMeasureHook>>,
    pub(crate) hooks_dirty: bool,
    pub(crate) measurer_panicked: Arc<AtomicBool>,
    pub(crate) child_scratch: Vec<YGNodeRef>,
    /// Reusable stack for inherited typography propagation `(node_id, parent_rtl, parent_text, depth)`.
    pub(crate) typo_stack: Vec<(NodeId, bool, ResolvedTextStyle, usize)>,
    /// Reusable stack for iterative bounded subtree syncing `(node_id, depth, children_pushed)`.
    pub(crate) sync_stack: Vec<(NodeId, usize, bool)>,
    /// Reusable stack for iterative bounded rect collection `(node_id, ox, oy, depth, ancestor_hidden)`.
    pub(crate) rect_stack: Vec<(NodeId, f32, f32, usize, bool)>,
    /// Reusable zero-alloc scoped anchor lookup index for post-layout in-tree anchoring.
    pub(crate) anchor_index: nativeview_layout::AnchorIndex,
    /// `true` when the store currently contains live in-tree anchored nodes.
    pub(crate) has_in_tree_anchors: bool,
    /// Count of live nodes awaiting localized Pass-2 `%`-height relayout under an indefinite-row
    /// stretched item (`0` on standard trees, skipping any post-pass scan).
    pub(crate) deferred_stretch_count: usize,
    /// Reentrancy guard preventing nested `relayout_deferred_stretched_subtrees_in` recursion.
    pub(crate) in_deferred_stretch_pass: bool,
    /// Count of live nodes awaiting Pass-2 settled-width relayout under a fit-content container.
    pub(crate) deferred_width_count: usize,
    /// Count of live nodes needing a post-Pass-1 containing-block width re-sync (`%`-bearing
    /// horizontal `calc(...)`, `%` `aspect-ratio`, or flexible `aspect-ratio` items).
    pub(crate) post_width_resync_count: usize,
    /// `true` while `apply_post_width_resync_levels` re-syncs flexible `aspect-ratio` nodes
    /// against their Pass-1 laid-out main-axis size (`P1-7`).
    pub(crate) in_post_width_resync: bool,
    /// `true` during `measure_root` when the active root itself has loose/ideal (fit-content)
    /// width rather than a fixed viewport width.
    pub(crate) root_width_is_fit_content: bool,
    /// Monotonic per-`sync_changes` epoch used to avoid redundant FFI prop/child re-syncs.
    pub(crate) sync_epoch: u32,
    /// Whether the active root's full subtree has been synced after `new` / `reset`.
    tree_seeded: bool,
    /// Set when box-tree structure or box-level `Typography` changed so paragraphs refresh inheritance.
    pub(crate) typo_dirty: bool,
    /// `StoreLayoutEngine::compute_layout` self-gate.
    pub(crate) layout_dirty: bool,
    /// Which overlay roots are hoisted (the single "effectively open" definition).
    pub(crate) top_layer: TopLayerIndex,
    /// Top-layer roots currently attached as direct Yoga children of `active_root`.
    pub(crate) hoisted_overlays: Vec<NodeId>,
    /// The hoisted overlays that something has asked for, each with its limits and its size within them.
    pub(crate) overlay_fits: Vec<YogaOverlayFit>,
    /// Set when `top_layer`'s hoisted set changed, so attachments are reconciled once.
    pub(crate) overlays_dirty: bool,
    /// Completed hoist re-attachment passes (regression guard against per-frame reconciles).
    pub(crate) hoist_reconciles: u64,
    /// Reused next-hoisted list, parent resync list, and `sync_children_of` attach list (zero
    /// steady-state allocations).
    pub(crate) overlay_hoist_scratch: Vec<NodeId>,
    pub(crate) overlay_resync_scratch: Vec<NodeId>,
    pub(crate) attach_scratch: Vec<NodeId>,
    pub(crate) ph_scratch: crate::measure::PlaceholderYogaScratch,
    /// Layout root for hoisting (`NodeId::ROOT` unless overridden).
    pub(crate) active_root: NodeId,
    /// When `true` (`measure_root` scratch), exclude open overlays everywhere (do not hoist to root).
    pub(crate) dry_run: bool,
    /// When `true`, containing-block width/height lookups read `computed_rects` before `yg_node`
    /// so dry overlay probes restore mutated `post_resync` nodes cleanly (`P2-1`).
    pub(crate) prefer_committed_rects: bool,
    /// `(root, width, height, scale)` of the last completed pass.
    pub(crate) last_pass: Option<(NodeId, f32, f32, f32)>,
}

// SAFETY: `YogaLayoutEngine` exclusively owns its `YGConfigRef`, all `YGNodeRef`s, and every
// `YogaMeasureHook` (`TextMeasurer: Send + Sync`). Yoga nodes have no thread affinity and
// are never shared across threads concurrently (`&mut self` required for all mutations).
unsafe impl Send for YogaLayoutEngine {}

impl YogaLayoutEngine {
    pub const fn is_available() -> bool {
        true
    }

    pub fn new() -> Result<Self, YogaUnavailableError> {
        Self::with_text_measurer(Arc::new(HeuristicTextMeasurer))
    }

    pub fn with_text_measurer(
        text_measurer: Arc<dyn TextMeasurer>,
    ) -> Result<Self, YogaUnavailableError> {
        // SAFETY: Allocates a fresh `YGConfigRef` freed in `Drop`.
        let config = unsafe { nv_yg_config_new() };
        if config.is_null() {
            return Err(YogaUnavailableError::with_message(
                "React Native Yoga YGConfigNew returned null",
            ));
        }
        Ok(Self {
            config,
            nodes: HashMap::new(),
            computed_rects: HashMap::new(),
            paragraphs: ParagraphStore::new(),
            resolved_text: Vec::new(),
            resp: YogaResponsiveState::new(),
            resolved_rtl: Vec::new(),
            indef_row_leaves: Vec::new(),
            calc_override_width: None,
            text_measurer,
            measure_hooks: SlotRegistry::new(),
            hooks_dirty: false,
            measurer_panicked: Arc::new(AtomicBool::new(false)),
            child_scratch: Vec::new(),
            typo_stack: Vec::new(),
            sync_stack: Vec::new(),
            rect_stack: Vec::new(),
            anchor_index: nativeview_layout::AnchorIndex::new(),
            has_in_tree_anchors: false,
            deferred_stretch_count: 0,
            in_deferred_stretch_pass: false,
            deferred_width_count: 0,
            post_width_resync_count: 0,
            in_post_width_resync: false,
            root_width_is_fit_content: false,
            sync_epoch: 0,
            tree_seeded: false,
            typo_dirty: true,
            layout_dirty: true,
            top_layer: TopLayerIndex::new(),
            hoisted_overlays: Vec::new(),
            overlay_fits: Vec::new(),
            overlays_dirty: true,
            hoist_reconciles: 0,
            overlay_hoist_scratch: Vec::new(),
            overlay_resync_scratch: Vec::new(),
            attach_scratch: Vec::new(),
            ph_scratch: crate::measure::PlaceholderYogaScratch::default(),
            active_root: NodeId::ROOT,
            dry_run: false,
            prefer_committed_rects: false,
            last_pass: None,
        })
    }

    /// Completed hoist re-attachment passes (runs only when the hoisted set changed).
    #[inline]
    pub fn hoist_reconcile_count(&self) -> u64 {
        self.hoist_reconciles
    }

    /// Number of allocated native `YGNodeRef`s (exposed for `[INV:inline-zero-boxes]` tests).
    #[inline]
    pub fn yoga_node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Whether `id` owns a native `YGNodeRef` (`false` for all `INLINE` nodes).
    #[inline]
    pub fn has_yoga_node(&self, id: NodeId) -> bool {
        self.nodes.contains_key(&id)
    }

    /// Whether `id` currently holds a heap-allocated `YogaMeasureHook` (for transition leak tests).
    #[inline]
    pub fn has_measure_hook_allocated(&self, id: NodeId) -> bool {
        self.nodes.get(&id).is_some_and(|e| e.measure_hook.is_some())
    }

    #[inline]
    pub(crate) fn layout_ctx<'a>(
        &'a self,
        store: &'a NodeStore,
        interaction: Option<&'a InteractionTracker>,
    ) -> crate::sizing::YogaLayoutCtx<'a> {
        crate::sizing::YogaLayoutCtx {
            store,
            top_layer: &self.top_layer,
            resp: &self.resp,
            interaction,
            active_root: self.active_root,
            root_width_is_fit_content: self.root_width_is_fit_content,
        }
    }

    pub(crate) fn ensure_inherit_capacity(&mut self, cap: usize) {
        if self.resolved_text.len() < cap {
            self.resolved_text.resize(cap, ResolvedTextStyle::default());
            self.resolved_rtl.resize(cap, false);
        }
        if self.indef_row_leaves.len() < cap {
            self.indef_row_leaves.resize(cap, 0);
        }
    }

    pub(crate) fn next_sync_epoch(&mut self) -> u32 {
        self.sync_epoch = self.sync_epoch.wrapping_add(1);
        if self.sync_epoch == 0 {
            for entry in self.nodes.values_mut() {
                entry.synced_epoch = 0;
                entry.children_synced_epoch = 0;
            }
            self.sync_epoch = 1;
        }
        self.sync_epoch
    }

    fn clear_all_nodes(&mut self) {
        for entry in self.nodes.values() {
            // SAFETY: Detaches every live Yoga node before freeing.
            unsafe {
                nv_yg_node_detach_and_clear(entry.yg_node);
            }
        }
        for (_, mut entry) in self.nodes.drain() {
            // SAFETY: Every `yg_node` was detached above and is freed once here.
            unsafe {
                nv_yg_node_free(entry.yg_node);
            }
            if let Some(hook) = entry.measure_hook.take() {
                // SAFETY: `yg_node` was detached and freed above.
                unsafe { hook.free_after_detach() };
            }
        }
        self.computed_rects.clear();
        self.deferred_stretch_count = 0;
        self.deferred_width_count = 0;
        self.post_width_resync_count = 0;
        self.in_post_width_resync = false;
    }
}

impl Drop for YogaLayoutEngine {
    fn drop(&mut self) {
        self.clear_all_nodes();
        if !self.config.is_null() {
            // SAFETY: All nodes using `self.config` were freed above.
            unsafe {
                nv_yg_config_free(self.config);
            }
            self.config = std::ptr::null_mut();
        }
    }
}

impl StoreLayoutEngine for YogaLayoutEngine {
    fn name(&self) -> &'static str {
        "yoga"
    }

    fn sync_changes(&mut self, store: &NodeStore, changes: &ChangeSet) {
        self.sync_changes_impl(store, changes, None);
    }

    fn top_layer(&self) -> &TopLayerIndex {
        &self.top_layer
    }

    fn sync_changes_with_interaction(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        interaction: Option<&InteractionTracker>,
    ) {
        self.sync_changes_impl(store, changes, interaction);
    }

    fn sync_interaction_paragraphs(
        &mut self,
        store: &NodeStore,
        interaction: &InteractionTracker,
        dirty_nodes: &[NodeId],
    ) -> (&[NodeId], &[NodeId]) {
        let layout_count = if self.resp.active() {
            let scopes = &self.resp.container_scopes;
            let records = &self.resp.container_records;
            let lookup = |n: NodeId| {
                nativeview_layout::responsive::scope::committed_container_scope(scopes, n)
            };
            let resp_env = nativeview_layout::ResponsiveTextEnv::new(
                &self.resp.media_env,
                &lookup,
                Some(records),
            );
            self.paragraphs
                .sync_interaction_dirty(store, interaction, dirty_nodes, Some(resp_env))
                .0
                .len()
        } else {
            self.paragraphs
                .sync_interaction_dirty(store, interaction, dirty_nodes, None)
                .0
                .len()
        };
        for i in 0..layout_count {
            let pid = self.paragraphs.dirty_layout_paragraphs()[i];
            self.mark_paragraph_dirty(pid);
        }
        // `StateRules` `display` patches reflow their node; on an overlay's chain they re-hoist.
        for &id in dirty_nodes {
            let _ = self.refresh_state_display(store, id, interaction);
        }
        let env = display_env_of(&self.resp, Some(interaction));
        if self.top_layer.sync_nodes(store, dirty_nodes, &env) {
            self.overlays_dirty = true;
            self.layout_dirty = true;
        }
        (
            self.paragraphs.dirty_layout_paragraphs(),
            self.paragraphs.dirty_paint_paragraphs(),
        )
    }

    fn paragraphs(&self) -> Option<&ParagraphStore> {
        Some(&self.paragraphs)
    }

    fn paragraphs_mut(&mut self) -> Option<&mut ParagraphStore> {
        Some(&mut self.paragraphs)
    }

    fn reconcile_clipped_placeholders(&mut self, store: &NodeStore) {
        self.reconcile_clipped_placeholders_impl(store);
    }

    fn compute_layout(&mut self, store: &NodeStore, root: NodeId, viewport: Viewport) -> bool {
        self.compute_layout_with_interaction(store, root, viewport, None)
    }

    fn compute_layout_with_interaction(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        if !store.is_live(root) {
            self.computed_rects.clear();
            self.layout_dirty = true;
            return true;
        }
        let scale = nativeview_layout::sanitize_scale_factor(viewport.scale_factor);
        let pass_key = (root, viewport.width, viewport.height, scale);
        if let Some((prev_root, _, _, _)) = self.last_pass
            && prev_root != root
        {
            self.active_root = root;
            if store.is_live(prev_root) && self.nodes.contains_key(&prev_root) {
                self.sync_node_props(store, prev_root, 0);
            }
            if self.nodes.contains_key(&root) {
                self.sync_node_props(store, root, 0);
            }
            self.tree_seeded = false;
            self.typo_dirty = true;
            self.layout_dirty = true;
        }
        self.active_root = root;
        self.ensure_inherit_capacity(store.capacity());
        self.prepare_responsive_pass(store, viewport);
        let top_changed = {
            let env = display_env_of(&self.resp, interaction);
            self.top_layer.refresh(store, root, &env)
        };
        if top_changed {
            self.overlays_dirty = true;
        }
        if !self.tree_seeded || !self.nodes.contains_key(&root) {
            self.sync_subtree_if_unseen_with_state(store, root, interaction, viewport.width);
            self.tree_seeded = true;
            self.typo_dirty = true;
            self.overlays_dirty = true;
            self.layout_dirty = true;
        }
        self.resync_media_responsive_nodes(store, interaction);
        {
            let env = display_env_of(&self.resp, interaction);
            if self.top_layer.refresh(store, root, &env) {
                self.overlays_dirty = true;
            }
        }
        self.reconcile_hoisted_overlays(store, root, interaction);
        self.propagate_typography(store, root, interaction);
        self.sync_responsive_paragraphs(store, interaction);
        if self.hooks_dirty {
            self.reconcile_leaf_measure_hooks(store, interaction);
            self.hooks_dirty = false;
        }
        if !self.layout_dirty && self.last_pass == Some(pass_key) {
            return false;
        }
        let Some(root_yg) = self.nodes.get(&root).map(|e| e.yg_node) else {
            self.computed_rects.clear();
            self.layout_dirty = true;
            return true;
        };
        self.measurer_panicked.store(false, Ordering::Release);
        let _ = self.prelayout_placeholder_widgets_with_interaction(store, viewport.width, scale, false, interaction);
        self.run_yoga_layout_pass(store, root_yg, viewport, scale, interaction);
        // Converge `@container` queries across nested containers (fixed-point, bounded).
        if self.resp.has_container_nodes {
            for _ in 0..MAX_CONTAINER_PASSES {
                if !self.update_container_scopes_after_pass(store, root, interaction) {
                    break;
                }
                let _ = self.prelayout_placeholder_widgets_with_interaction(store, viewport.width, scale, false, interaction);
                self.run_yoga_layout_pass(store, root_yg, viewport, scale, interaction);
            }
        }
        // Refine percentage state insets and placeholder widgets against laid-out containing-block widths.
        let insets_refined = self.refresh_active_state_insets_after_layout(store, viewport.width, interaction);
        let ph_refined = self.prelayout_placeholder_widgets_with_interaction(store, viewport.width, scale, true, interaction);
        if insets_refined || ph_refined {
            self.run_yoga_layout_pass(store, root_yg, viewport, scale, interaction);
        }
        self.computed_rects.clear();
        self.collect_rects(store, root, viewport.width, interaction);
        if self.deferred_stretch_count > 0 {
            self.relayout_deferred_stretched_subtrees(store, viewport, interaction);
        }
        self.refit_overlays(store, viewport, interaction);
        self.resolve_in_tree_anchors_with_scene(store, viewport, interaction, &|_| (0.0, 0.0), None);
        self.last_pass = Some(pass_key);
        if self.measurer_panicked.swap(false, Ordering::AcqRel) {
            for entry in self.nodes.values() {
                if entry.measure_attached {
                    // SAFETY: `entry.yg_node` is a live owned Yoga node.
                    unsafe { nv_yg_node_mark_dirty(entry.yg_node) };
                }
            }
            self.layout_dirty = true;
        } else {
            self.layout_dirty = false;
        }
        true
    }

    fn measure_root(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        constraints: SizeConstraints,
        ideal: bool,
    ) -> SurfaceMeasure {
        crate::measure_root::measure_root_dry_run(self, store, root, constraints, ideal)
    }

    fn layout_of(&self, id: NodeId) -> Option<LayoutRect> {
        self.computed_rects.get(&id).copied()
    }

    fn changed_rects(&self) -> Option<&[NodeId]> {
        None
    }

    fn set_text_measurer(&mut self, measurer: Arc<dyn TextMeasurer>) {
        self.text_measurer = measurer;
        for entry in self.nodes.values() {
            if entry.measure_attached {
                // SAFETY: `entry.yg_node` is a live owned Yoga node.
                unsafe { nv_yg_node_mark_dirty(entry.yg_node) };
            }
        }
        self.layout_dirty = true;
    }

    fn register_measure_hook(&mut self, slot: TableSlot, hook: Arc<dyn LeafMeasureHook>) -> bool {
        let replaced = self.measure_hooks.register(slot, hook, TableSet::EMPTY);
        self.hooks_dirty = true;
        self.layout_dirty = true;
        replaced
    }

    fn unregister_measure_hook(&mut self, slot: TableSlot) -> bool {
        let removed = self.measure_hooks.unregister(slot).is_some();
        if removed {
            self.hooks_dirty = true;
            self.layout_dirty = true;
        }
        removed
    }

    fn reset(&mut self) {
        self.clear_all_nodes();
        self.paragraphs.reset();
        self.resolved_text.clear();
        self.resolved_rtl.clear();
        self.indef_row_leaves.clear();
        self.calc_override_width = None;
        self.resp.reset();
        self.top_layer.clear();
        self.hoisted_overlays.clear();
        self.overlay_fits.clear();
        self.overlays_dirty = true;
        self.active_root = NodeId::ROOT;
        self.in_deferred_stretch_pass = false;
        self.root_width_is_fit_content = false;
        self.tree_seeded = false;
        self.typo_dirty = true;
        self.layout_dirty = true;
        self.last_pass = None;
        self.anchor_index.clear();
        self.has_in_tree_anchors = false;
    }

    fn set_media_env(&mut self, env: MediaEnv) -> bool {
        if self.resp.media_env == env {
            return false;
        }
        self.resp.media_env = env;
        self.resp.media_signature_dirty = true;
        if self.resp.active() || self.resp.counts_dirty {
            self.resp.responsive_epoch = self.resp.responsive_epoch.wrapping_add(1).max(1);
            self.resp.media_props_dirty = true;
            self.typo_dirty = true;
            self.layout_dirty = true;
            self.top_layer.invalidate();
        }
        true
    }

    fn media_env(&self) -> MediaEnv {
        self.resp.media_env
    }

    fn visit_style_rules_scoped<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
        scope: nativeview_layout::responsive::RuleVisitScope,
        f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>),
    ) {
        let cscope = nativeview_layout::responsive::scope::committed_container_scope(
            &self.resp.container_scopes,
            id,
        );
        nativeview_layout::responsive::visit_node_style_rules_scoped(
            store,
            id,
            Some(&self.resp.media_env),
            cscope,
            Some(&self.resp.container_records),
            interaction,
            RuleSummaryMask::NONE,
            scope,
            f,
        );
    }

    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        self.is_node_show_on_hidden_yoga(store, id)
    }

    fn responsive_epoch(&self) -> u64 {
        self.resp.responsive_epoch
    }

    fn committed_cq_basis(&self, id: NodeId) -> (f32, f32) {
        self.cq_basis_of(id)
    }

    fn measure_overlay(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        limits: &OverlayLimits,
        interaction: Option<&InteractionTracker>,
    ) -> Option<Size> {
        self.measure_overlay_within(store, id, limits, interaction)
    }

    fn fit_overlay(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        limits: &OverlayLimits,
        interaction: Option<&InteractionTracker>,
    ) -> Option<FittedOverlay> {
        self.fit_overlay_within(store, id, limits, interaction)
    }

    fn has_in_tree_anchors(&self) -> bool {
        self.has_in_tree_anchors
    }

    fn reconcile_in_tree_anchors_with_scene(
        &mut self,
        store: &NodeStore,
        _root: NodeId,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
        scroll_offset: &dyn Fn(NodeId) -> (f32, f32),
        fixed_visual_rects: &[(NodeId, LayoutRect)],
    ) -> bool {
        self.resolve_in_tree_anchors_with_scene(
            store,
            viewport,
            interaction,
            scroll_offset,
            Some(fixed_visual_rects),
        )
    }
}
