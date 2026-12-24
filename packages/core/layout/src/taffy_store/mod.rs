//! Direct Taffy 0.17 low-level layout (`LayoutPartialTree` / `CoreStyle`) over `NodeStore` columns.
//!
//! Eliminates `TaffyTree`, per-change 560 B `taffy::Style` rebuilds, `TaffySlot`, `TaffyNodeContext`,
//! and `unsafe impl Send`. Holds only dense `Vec<taffy::Cache>`, 16 B unrounded boxes, 16 B absolute
//! rounded rects, and resolved inherited direction/typography arrays.

#[macro_use]
mod display_env;
mod boundary;
mod box_edges;
mod calc;
pub(crate) mod container;
mod contents;
mod dry_run;
mod flex1d;
mod inherit;
mod view;
mod node;
pub(crate) mod responsive;
mod round;
mod style;
mod subgrid;
mod sync;
mod transform_cb;

use std::{cell::RefCell, sync::Arc};
use nativeview_engine::{InteractionTracker, LayoutRect, Viewport, ext::slot_registry::SlotRegistry};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::{media::MediaEnv, tables::ResolvedAnchorFallback};
use taffy::{compute_root_layout, geometry::Size, style::AvailableSpace, tree::Cache};
use crate::pixel_grid::sanitize_scale_factor;
use crate::{
    HeuristicTextMeasurer, LeafMeasureHook, ParagraphStore, ResolvedBoxEdges, ResolvedTextStyle,
    TextMeasurer, TopLayerIndex,
};

use boundary::BoundaryRecord;
use container::anchor::AnchorIndex;
use container::scope::{ActiveContainer, ContainerRecord, ContainerScope, GenSlots};
use contents::BoxChildren;
use dry_run::DryRunScratch;
use view::LayoutView;
use node::NodeLists;
use responsive::{MediaBreakpoints, SyncOnlyMut};
use responsive::sync::NodeStyleFlags;
use responsive::text::MeasureParagraphs;

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct UnroundedBox {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
}

const _: () = assert!(core::mem::size_of::<UnroundedBox>() == 16);

/// Non-zero generation tag stored in `TaffyStoreLayout::node_gens` (`0` = unvisited/empty slot,
/// `generation + 1` = visited/committed node).
#[inline(always)]
pub(super) fn gen_tag(id: NodeId) -> u16 {
    u16::from(id.generation()) + 1
}

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct RespMemoLen(usize);

/// Direct Taffy 0.17 layout engine reading `NodeStore` word columns zero-copy.
pub struct TaffyStoreLayout {
    caches: Vec<Cache>,
    boxes: Vec<UnroundedBox>,
    /// Opt-in resolved Taffy box edges (`capacity() == 0` when `capture_box_edges == false`).
    box_edges: Vec<ResolvedBoxEdges>,
    capture_box_edges: bool,
    box_edges_valid_gen: u64,
    rects: Vec<LayoutRect>,
    rect_gen: Vec<u64>,
    node_gens: Vec<u16>,
    resolved_rtl: Vec<bool>,
    resolved_text: Vec<ResolvedTextStyle>,
    paragraphs: ParagraphStore,
    /// Per slot: was `display: contents` at the last inheritance walk. A `display` / hidden-input
    /// change reshapes flattened box-children lists only when this flips.
    was_contents: Vec<bool>,
    /// Per slot: had a non-identity `Transform` row (CSS Transforms Level 1 containing block).
    was_transformed: Vec<bool>,
    /// Top-layer roots hoisted to the layout root (the single "effectively open" definition).
    top_layer: TopLayerIndex,
    /// Completed inheritance walks (full or subtree-scoped).
    inherit_walks: u64,
    /// Completed full-tree inheritance walks from `root`.
    full_inherit_walks: u64,
    /// Total box nodes visited across all inheritance walks.
    inherit_nodes_visited: u64,
    /// Out-of-flow boxes per containing block, in one flat pooled-CSR buffer.
    hoisted: NodeLists,
    /// Taffy-visible children of parents with `display: contents` / hoisted overlay children.
    box_children: BoxChildren,
    /// Monotonic counter of completed layout passes (full-root or boundary-scoped).
    layout_gen: u64,
    /// Validity epoch of `rect_gen`; bumped only on full-root passes (and dead root) so
    /// boundary-scoped passes keep untouched nodes' `layout_of` valid in O(1).
    rect_valid_gen: u64,
    /// Reusable buffer of exact reachable nodes whose committed `LayoutRect` changed in the
    /// latest layout pass (cleared on clean frames).
    changed_rects: Vec<NodeId>,
    /// Set only when `changed_rects` cannot cover the invalidation (e.g. dead root).
    all_rects_changed: bool,
    last_viewport: Option<(NodeId, f32, f32)>,
    /// Validated `viewport.scale_factor` (normal and `>= 1e-3`, else `1.0`) used for pixel-grid rounding.
    last_scale_factor: f32,
    committed_store_rev: Option<(u64, u64)>,
    measurer: Arc<dyn TextMeasurer>,
    /// Table-slot indexed intrinsic leaf measurement hooks (32 B inline when empty, 0 alloc).
    measure_hooks: SlotRegistry<Arc<dyn LeafMeasureHook>>,
    /// Reusable stack for inheritance walk (`(node_id, parent_rtl, parent_text, force_resp)`).
    inherit_stack: Vec<(NodeId, bool, ResolvedTextStyle, bool)>,
    /// Reusable stack of the post-layout commit walk ([`round::RoundFrame`]).
    round_stack: Vec<round::RoundFrame>,
    /// Active viewport & user-preference media environment for native `@media` evaluation.
    media_env: MediaEnv,
    /// Exact per-slot tracking for live `Responsive` and query-container nodes (Patch #19).
    style_flags: Vec<NodeStyleFlags>,
    responsive_node_count: u32,
    container_env_consumer_count: u32,
    container_node_count: u32,
    boundary_candidate_count: u32,
    anchored_node_count: u32,
    has_anchor_fallbacks: bool,
    responsive_changed_this_pass: bool,
    /// Global responsive env change flag; localized edits use `responsive_dirty_marks`.
    responsive_env_changed: bool,
    responsive_dirty_marks: Vec<u32>,
    responsive_dirty_epoch: u32,
    counts_dirty: bool,
    responsive_tree_dirty: bool,
    /// Some `@media` rule patches `Layout::display` (box children depend on the `MediaEnv`).
    media_reshapes_boxes: bool,
    /// Width edges of every `@media` rule, rebuilt with the responsive tree.
    media_breakpoints: MediaBreakpoints,
    /// [`MediaBreakpoints::signature`] of `media_env`, recomputed when either changes.
    media_signature: u64,
    media_signature_dirty: bool,
    /// See [`StoreLayoutEngine::responsive_epoch`].
    responsive_epoch: u64,
    /// Per node: dense slot into `resp_memo` (`u32::MAX` = no `Responsive` row), rebuilt with
    /// the responsive tree.
    resp_memo_slot: Vec<responsive::RespMemoSlot>,
    resp_memo: SyncOnlyMut<Vec<RefCell<responsive::RespMemo>>>,
    resp_memo_len: RespMemoLen,
    resp_pass_gen: u64,
    /// Lazy buffers allocated ONLY when `responsive_node_count > 0` / `container_node_count > 0`.
    subtree_has_responsive: Vec<u8>,
    has_responsive_typo: Vec<bool>,
    cached_env_hash: Vec<u64>,
    /// Per container: the scope its descendants see and its padding+border.
    container_records: GenSlots<ContainerRecord>,
    /// Per relayout-boundary node: saved layout input & parent origin for boundary relayout.
    boundary_records: GenSlots<BoundaryRecord>,
    /// Disjoint dirty relayout containment boundaries accumulated since the last pass.
    dirty_boundaries: Vec<NodeId>,
    /// Set when a full-root pass is required (root/viewport/topology/non-boundary edit).
    full_layout_needed: bool,
    /// Completed boundary-scoped layout passes (diagnostics & test guard).
    boundary_passes: u64,
    /// Completed full-root layout passes (diagnostics & test guard).
    full_layout_passes: u64,
    /// Per box: the scope its own `@container` rules resolved against in the committed pass.
    resolved_container_scope: GenSlots<ContainerScope>,
    /// Per anchored node (in-tree or top-layer overlay): its [`ResolvedAnchorFallback`].
    anchor_fallbacks: GenSlots<ResolvedAnchorFallback>,
    /// Reusable snapshot of open top-layer overlay fallbacks synced from `LaidOutScene`.
    overlay_anchor_fallbacks: Vec<(NodeId, ResolvedAnchorFallback)>,
    /// Reusable set of in-tree anchored nodes that resolved an anchor in the latest pass.
    active_in_tree_anchors: Vec<NodeId>,
    /// Reusable scratch copy of the prior pass's `active_in_tree_anchors` for stale slot cleanup.
    prev_active_in_tree_anchors: Vec<NodeId>,
    /// Reusable zero-alloc scoped anchor lookup index and DFS scratch.
    anchor_index: AnchorIndex,
    para_last_env_hash: Vec<u64>,
    /// Scratch paragraphs compiled under the live `@container` env while measuring responsive
    /// typography (the committed store holds the runs of the last committed env).
    measure_paragraphs: MeasureParagraphs,
    resp_order_scratch: Vec<NodeId>,
    /// Set when any structural / direction / typography change requires inheritance propagation.
    inherit_dirty: bool,
    /// Set when inheritance propagation must walk the entire tree from `root`.
    inherit_full: bool,
    /// Localized dirty roots for subtree-scoped `propagate_inheritance`.
    inherit_dirty_roots: Vec<NodeId>,
    /// Last committed DOM parent seen during `propagate_inheritance` (detects reparenting so
    /// untouched existing siblings are skipped in O(1) when appending children).
    inherit_parent: Vec<NodeId>,
    /// Count of non-inline children observed at the last inheritance visit per slot (enables
    /// pure child-append detection inside `ContainerType::Size` relayout boundaries).
    prev_child_count: Vec<u32>,
    /// Per-slot epoch marks for descendants explicitly enqueued beneath another dirty inherit root.
    inherit_must_visit_marks: Vec<u32>,
    inherit_must_visit_epoch: u32,
    /// Set when any cache entry was invalidated since the last full pass; when clear,
    /// `compute_layout` is a no-op (Taffy 0.17 re-runs the root positioning pass for unclaimed
    /// `position: fixed` boxes even on a full cache hit, allocating every frame).
    layout_dirty: bool,
    /// Root of the layout pass in flight; still set on entry only when that pass unwound.
    pass_root: Option<NodeId>,
    /// Isolated dry-run scratch so `measure_root` never mutates committed caches or state.
    dry: DryRunScratch,
    flex_scratch: flex1d::FlexScratch,
    subgrid_scratch: subgrid::SubgridScratch,
    calc_scratch: SyncOnlyMut<RefCell<calc::CalcScratch>>,
    /// Inside the one re-run a pass may take after `@container` flipped the hoisted set.
    top_layer_rerun: bool,
    /// Test-only switch to bypass `SIMPLE_FLEX_1D` and run pure Taffy 0.17.0 for differential parity.
    #[cfg(test)]
    pub(super) force_taffy_flexbox: bool,
    /// Test-only counter of completed `SIMPLE_FLEX_1D` invocations (proves fast path ran).
    #[cfg(test)]
    pub(super) flex1d_hits: u64,
}

// Compile-time guarantee: zero `unsafe impl Send`/`Sync` needed because no `CompactLength` is stored.
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<TaffyStoreLayout>();
};

impl Default for TaffyStoreLayout {
    fn default() -> Self {
        Self::new()
    }
}

impl TaffyStoreLayout {
    /// Creates an empty [`TaffyStoreLayout`] engine using [`HeuristicTextMeasurer`].
    pub fn new() -> Self {
        Self {
            caches: Vec::new(),
            boxes: Vec::new(),
            box_edges: Vec::new(),
            capture_box_edges: false,
            box_edges_valid_gen: 0,
            rects: Vec::new(),
            rect_gen: Vec::new(),
            node_gens: Vec::new(),
            resolved_rtl: Vec::new(),
            resolved_text: Vec::new(),
            paragraphs: ParagraphStore::new(),
            was_contents: Vec::new(),
            was_transformed: Vec::new(),
            top_layer: TopLayerIndex::new(),
            inherit_walks: 0,
            full_inherit_walks: 0,
            inherit_nodes_visited: 0,
            hoisted: NodeLists::default(),
            box_children: BoxChildren::default(),
            layout_gen: 0,
            rect_valid_gen: 0,
            changed_rects: Vec::new(),
            all_rects_changed: false,
            last_viewport: None,
            last_scale_factor: 1.0,
            committed_store_rev: None,
            measurer: Arc::new(HeuristicTextMeasurer),
            measure_hooks: SlotRegistry::new(),
            inherit_stack: Vec::new(),
            round_stack: Vec::new(),
            media_env: MediaEnv::default(),
            style_flags: Vec::new(),
            responsive_node_count: 0,
            container_env_consumer_count: 0,
            container_node_count: 0,
            boundary_candidate_count: 0,
            anchored_node_count: 0,
            has_anchor_fallbacks: false,
            responsive_changed_this_pass: true,
            responsive_env_changed: true,
            responsive_dirty_marks: Vec::new(),
            responsive_dirty_epoch: 1,
            counts_dirty: true,
            responsive_tree_dirty: true,
            media_reshapes_boxes: false,
            media_breakpoints: MediaBreakpoints::default(),
            media_signature: 0,
            media_signature_dirty: true,
            responsive_epoch: 0,
            resp_memo_slot: Vec::new(),
            resp_memo: SyncOnlyMut::new(Vec::new()),
            resp_memo_len: RespMemoLen(0),
            resp_pass_gen: 0,
            subtree_has_responsive: Vec::new(),
            has_responsive_typo: Vec::new(),
            cached_env_hash: Vec::new(),
            container_records: GenSlots::default(),
            boundary_records: GenSlots::default(),
            dirty_boundaries: Vec::new(),
            full_layout_needed: true,
            boundary_passes: 0,
            full_layout_passes: 0,
            resolved_container_scope: GenSlots::default(),
            anchor_fallbacks: GenSlots::default(),
            overlay_anchor_fallbacks: Vec::new(),
            active_in_tree_anchors: Vec::new(),
            prev_active_in_tree_anchors: Vec::new(),
            anchor_index: AnchorIndex::default(),
            para_last_env_hash: Vec::new(),
            measure_paragraphs: MeasureParagraphs::default(),
            resp_order_scratch: Vec::new(),
            inherit_dirty: true,
            inherit_full: true,
            inherit_dirty_roots: Vec::new(),
            inherit_parent: Vec::new(),
            prev_child_count: Vec::new(),
            inherit_must_visit_marks: Vec::new(),
            inherit_must_visit_epoch: 0,
            layout_dirty: true,
            pass_root: None,
            dry: DryRunScratch::default(),
            flex_scratch: flex1d::FlexScratch::default(),
            subgrid_scratch: subgrid::SubgridScratch::default(),
            calc_scratch: SyncOnlyMut::new(RefCell::new(calc::CalcScratch::default())),
            top_layer_rerun: false,
            #[cfg(test)]
            force_taffy_flexbox: false,
            #[cfg(test)]
            flex1d_hits: 0,
        }
    }

    pub(super) fn ensure_capacity(&mut self, cap: usize) {
        if self.caches.len() < cap {
            self.caches.resize_with(cap, Cache::new);
            self.boxes.resize(cap, UnroundedBox::default());
            self.rects.resize(cap, LayoutRect::default());
            self.rect_gen.resize(cap, 0);
            self.node_gens.resize(cap, 0);
            self.resolved_rtl.resize(cap, false);
            self.was_contents.resize(cap, false);
            self.was_transformed.resize(cap, false);
            self.style_flags.resize(cap, NodeStyleFlags::empty());
            self.resolved_text.resize(cap, ResolvedTextStyle::default());
            self.inherit_parent.resize(cap, NodeId::NULL);
            self.prev_child_count.resize(cap, 0);
        }
        if self.capture_box_edges && self.box_edges.len() < cap {
            self.box_edges.resize(cap, ResolvedBoxEdges::default());
        }
        self.paragraphs.ensure_capacity(cap);
        self.hoisted.ensure_len(cap);
        self.box_children.ensure_len(cap);
    }

    /// Computes layout for `root` at `viewport` directly from `store` columns, self-gated per the
    /// [`crate::StoreLayoutEngine::compute_layout`] contract: returns `false` without a pass when
    /// nothing was invalidated since the last one, `true` when rects may have changed.
    pub fn compute_layout(&mut self, store: &NodeStore, root: NodeId, viewport: Viewport) -> bool {
        self.compute_layout_with_interaction(store, root, viewport, None)
    }

    /// Computes layout like [`Self::compute_layout`], folding active `StateRules` from `interaction`.
    pub fn compute_layout_with_interaction(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        viewport: Viewport,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        self.ensure_capacity(store.capacity());
        if !store.is_live(root) {
            // Every rect becomes stale; stay dirty so a live root recomputes.
            self.layout_gen = self.layout_gen.wrapping_add(1).max(1);
            self.rect_valid_gen = self.layout_gen;
            self.changed_rects.clear();
            self.all_rects_changed = true;
            self.dirty_boundaries.clear();
            self.full_layout_needed = true;
            self.layout_dirty = true;
            return true;
        }

        if let Some(unwound) = self.pass_root.take() {
            // The previous pass unwound (host `TextMeasurer` panic behind `ffi_catch_unwind`).
            // Taffy caches the root's in-flow layout *before* its positioning pass records the
            // root's hoisted `position: fixed` boxes, so a retry hitting that cache would skip
            // them for good: drop the unwound root's cache and force a full pass.
            if let Some(cache) = self.caches.get_mut(unwound.index()) {
                cache.clear();
            }
            self.full_layout_needed = true;
        }

        // Unrounded layout runs in logical points, while committed `LayoutRect`s snap to the
        // physical pixel grid (`viewport.scale_factor`), matching `YogaLayoutEngine`.
        let scale = sanitize_scale_factor(viewport.scale_factor);
        let vp_key = (root, viewport.width, viewport.height);
        let vp_changed = self.last_viewport != Some(vp_key);
        if vp_changed && self.last_viewport.is_some_and(|(r, _, _)| r != root) {
            // A new root re-resolves inheritance from itself down and re-hoists fixed boxes
            // to itself; caches and hoisted lists recorded under the old root must be dropped.
            self.invalidate_all(store);
        }
        if self.counts_dirty {
            self.rebuild_responsive_counters(store);
        }
        if vp_changed {
            self.media_env.width_pt = viewport.width;
            self.media_env.height_pt = viewport.height;
            self.media_signature_dirty = true;
            if self.responsive_node_count > 0 {
                if self.media_change_reshapes_boxes() {
                    self.mark_inherit_full();
                }
                self.top_layer.invalidate();
            }
            self.caches[root.index()].clear();
            self.last_viewport = Some(vp_key);
            self.last_scale_factor = scale;
            self.layout_dirty = true;
            self.full_layout_needed = true;
        } else if self.last_scale_factor.to_bits() != scale.to_bits() {
            self.last_scale_factor = scale;
            self.layout_dirty = true;
            self.full_layout_needed = true;
        }

        if self
            .top_layer
            .refresh(store, root, &display_env!(self, interaction))
        {
            self.reshape_top_layer(store, root, interaction);
        }
        self.propagate_inheritance(store, root, interaction);
        let responsive_tree_changed = self.responsive_tree_dirty;
        self.rebuild_responsive_tree_if_needed(store, root);
        self.refresh_media_signature(store, responsive_tree_changed);
        if !self.layout_dirty {
            // Nothing was invalidated since the last pass: every box and rounded rect is current.
            if !self.top_layer_rerun {
                self.changed_rects.clear();
                self.all_rects_changed = false;
            }
            self.dirty_boundaries.clear();
            return false;
        }
        self.ensure_responsive_buffers(store.capacity());
        // Base rows may have changed since the last pass: advance per-pass epochs in O(1).
        if self.responsive_node_count > 0 {
            self.measure_paragraphs.begin_pass(store.capacity());
        }
        self.resp_pass_gen = self.resp_pass_gen.wrapping_add(1);
        if self.resp_pass_gen == 0 {
            for entry in &mut self.resp_memo.get_mut()[..self.resp_memo_len.0] {
                entry.get_mut().0 = 0;
            }
            self.resp_pass_gen = 1;
        }

        self.pass_root = Some(root);
        let mut force_all_rects = false;
        let can_use_boundaries = !self.full_layout_needed
            && !self.capture_box_edges
            && !self.top_layer_rerun
            && self.rect_valid_gen != 0
            && !self.dirty_boundaries.is_empty()
            && self.prepare_dirty_boundaries(store, root);

        if can_use_boundaries {
            match self.try_run_boundary_pass(store, root, viewport, interaction) {
                Ok(envs_changed) => {
                    let resp_envs_changed = envs_changed && self.container_env_consumer_count > 0;
                    self.responsive_epoch += u64::from(resp_envs_changed);
                    let top_layer_flipped = resp_envs_changed
                        && self.refresh_top_layer_after_pass(store, root, interaction);
                    if top_layer_flipped {
                        // A nested container env flipped top-layer hoisting: promote to root and
                        // run one top-layer re-run, signaling `None` (`all_rects_changed`) because
                        // `self.rects` was already updated by the boundary pass.
                        self.promote_dirty_boundaries_to_root(store, root);
                        self.full_layout_needed = true;
                        self.layout_dirty = true;
                        self.pass_root = None;
                        self.top_layer_rerun = true;
                        let _ = self.compute_layout_with_interaction(store, root, viewport, interaction);
                        self.top_layer_rerun = false;
                        self.all_rects_changed = true;
                        self.changed_rects.clear();
                        return true;
                    }
                    if resp_envs_changed && !self.top_layer.hoisted().is_empty() {
                        // Open overlays hoisted to `root` may query a nested container inside the
                        // boundary whose env just changed: fall straight into a normal full-root
                        // pass WITHOUT setting `top_layer_rerun`, so a first top-layer flip during
                        // that full pass still works cleanly.
                        self.promote_dirty_boundaries_to_root(store, root);
                        self.full_layout_needed = true;
                        force_all_rects = true;
                    } else {
                        if self.anchored_node_count > 0 || !self.active_in_tree_anchors.is_empty() {
                            self.resolve_in_tree_anchors(store, root, viewport, interaction);
                        }
                        if self.responsive_node_count > 0
                            && (envs_changed || self.responsive_changed_this_pass)
                        {
                            self.sync_committed_responsive_paragraphs(store, interaction);
                        }
                        self.boundary_passes = self.boundary_passes.wrapping_add(1);
                        self.dirty_boundaries.clear();
                        self.finish_layout_pass();
                        return true;
                    }
                }
                Err(()) => {
                    // Boundary escaped before `rects` was mutated: promote to full-root pass.
                    self.promote_dirty_boundaries_to_root(store, root);
                    self.full_layout_needed = true;
                }
            }
        } else if !self.dirty_boundaries.is_empty() {
            self.promote_dirty_boundaries_to_root(store, root);
        }

        self.flex_scratch.clear();
        self.subgrid_scratch.clear();
        let calc_scratch = self.calc_scratch.get_mut();
        calc_scratch.get_mut().clear();
        let calc_ctx =
            calc::CalcContext::new((viewport.width, viewport.height), &self.media_env, calc_scratch);
        let resp_memo = &self.resp_memo.get_mut()[..self.resp_memo_len.0];
        let mut view = LayoutView {
            store,
            root_index: root.index() as u32,
            root_fills_viewport: true,
            dry_run: false,
            viewport: (viewport.width, viewport.height),
            media_env: self.media_env,
            media_signature: self.media_signature,
            responsive_node_count: self.responsive_node_count,
            container_node_count: self.container_node_count,
            has_anchor_fallbacks: self.has_anchor_fallbacks,
            resolved_rtl: &self.resolved_rtl,
            resolved_text: &self.resolved_text,
            subtree_has_responsive: &self.subtree_has_responsive,
            has_responsive_typo: &self.has_responsive_typo,
            style_flags: &self.style_flags,
            paragraphs: &self.paragraphs,
            caches: &mut self.caches,
            cached_env_hash: &mut self.cached_env_hash,
            container_records: &mut self.container_records,
            anchor_fallbacks: self.has_anchor_fallbacks.then_some(&self.anchor_fallbacks),
            boundary_records: (self.boundary_candidate_count > 0)
                .then_some(&mut self.boundary_records),
            active_container: ActiveContainer::ROOT,
            measure_paragraphs: RefCell::new(&mut self.measure_paragraphs),
            resp_memo_slot: &self.resp_memo_slot,
            resp_memo,
            resp_pass_gen: self.resp_pass_gen,
            cache_gen: None,
            boxes: &mut self.boxes,
            box_edges: self
                .capture_box_edges
                .then_some(self.box_edges.as_mut_slice()),
            hoisted: Some(&mut self.hoisted),
            box_children: &self.box_children,
            top_layer: &self.top_layer,
            interaction,
            measurer: &*self.measurer,
            measure_hooks: &self.measure_hooks,
            flex_scratch: &mut self.flex_scratch,
            subgrid_scratch: &mut self.subgrid_scratch,
            calc_ctx: &calc_ctx,
            #[cfg(test)]
            force_taffy_flexbox: self.force_taffy_flexbox,
            #[cfg(test)]
            flex1d_hits: &mut self.flex1d_hits,
        };

        compute_root_layout(
            &mut view,
            taffy::NodeId::from(root.index() as u64),
            Size {
                width: AvailableSpace::Definite(viewport.width),
                height: AvailableSpace::Definite(viewport.height),
            },
        );
        self.hoisted.compact_if_fragmented();

        let envs_changed = self.commit_round_pass(store, root, interaction);
        if self.anchored_node_count > 0 || !self.active_in_tree_anchors.is_empty() {
            self.resolve_in_tree_anchors(store, root, viewport, interaction);
        }
        let resp_envs_changed = envs_changed && self.container_env_consumer_count > 0;
        self.responsive_epoch += u64::from(resp_envs_changed);
        if resp_envs_changed && self.refresh_top_layer_after_pass(store, root, interaction) {
            // New `@container` envs flipped a top-layer root's chain. Containment keeps each
            // container's own env independent of its contents, but a re-hoisted root can still
            // resize a sibling container and flip another env: re-run at most once, then defer.
            self.pass_root = None;
            if self.top_layer_rerun {
                debug_assert!(false, "top-layer hoisting did not converge after one re-run");
                self.all_rects_changed = true;
                self.changed_rects.clear();
                return true; // `layout_dirty` stays set: the next frame lays out the new set.
            }
            self.top_layer_rerun = true;
            let _ = self.compute_layout_with_interaction(store, root, viewport, interaction);
            self.top_layer_rerun = false;
            self.all_rects_changed = true;
            self.changed_rects.clear();
            return true;
        }
        if force_all_rects {
            self.all_rects_changed = true;
            self.changed_rects.clear();
        }
        if self.responsive_node_count > 0 {
            self.sync_committed_responsive_paragraphs(store, interaction);
        }
        if self.capture_box_edges {
            self.box_edges_valid_gen = self.rect_valid_gen;
        }
        // Cleared only once the pass completed: a pass unwinding out of a host `TextMeasurer`
        // leaves the engine dirty (and `pass_root` armed) so the next frame retries cleanly.
        self.full_layout_passes = self.full_layout_passes.wrapping_add(1);
        self.dirty_boundaries.clear();
        self.finish_layout_pass();
        true
    }

    fn finish_layout_pass(&mut self) {
        self.layout_dirty = false;
        self.full_layout_needed = false;
        self.responsive_changed_this_pass = false;
        self.responsive_env_changed = false;
        self.pass_root = None;
    }

}

#[cfg(test)] mod tests;
#[cfg(test)] mod hoisted_tests;
#[cfg(test)] mod clean_frame_tests;
