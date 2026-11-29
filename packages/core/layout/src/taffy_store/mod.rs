//! Direct Taffy 0.16 low-level layout (`LayoutPartialTree` / `CoreStyle`) over `NodeStore` columns.
//!
//! Eliminates `TaffyTree`, per-change 560 B `taffy::Style` rebuilds, `TaffySlot`, `TaffyNodeContext`,
//! and `unsafe impl Send`. Holds only dense `Vec<taffy::Cache>`, 16 B unrounded boxes, 16 B absolute
//! rounded rects, and resolved inherited direction/typography arrays.

#[macro_use]
mod display_env;
mod box_edges;
mod container_layout;
pub(crate) mod container_scope;
mod contents;
mod dry_run;
mod layout_view;
mod node_lists;
pub(crate) mod responsive;
pub(crate) mod responsive_text;
mod responsive_sync;
mod round;
mod style_view;
mod style_view_grid;
mod sync;
mod transform_cb;

use std::cell::RefCell;
use std::sync::Arc;

use nve_engine::{InteractionTracker, LayoutRect, Viewport};
use nve_tables::container::ContainerEnv;
use nve_tables::media::{ConditionalTier, MediaEnv};

use crate::{
    HeuristicTextMeasurer, ParagraphStore, ResolvedBoxEdges, ResolvedTextStyle, SizeConstraints,
    SurfaceMeasure, TextMeasurer, TopLayerIndex,
};
use nve_store::{NodeId, NodeStore};

use taffy::compute_root_layout;
use taffy::geometry::Size;
use taffy::style::AvailableSpace;
use taffy::tree::Cache;

use contents::BoxChildren;
use dry_run::{DryRunScratch, InheritView};
use layout_view::LayoutView;
use node_lists::NodeLists;
use container_scope::{ActiveContainer, ContainerRecord, GenSlots, committed_container_env};
use responsive::MediaBreakpoints;
use responsive_text::{MeasureParagraphs, ResponsiveTextEnv, paragraph_env_hash};

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct UnroundedBox {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) h: f32,
}

const _: () = assert!(core::mem::size_of::<UnroundedBox>() == 16);

/// Direct Taffy 0.16 layout engine reading `NodeStore` word columns zero-copy.
pub struct TaffyStoreLayout {
    caches: Vec<Cache>,
    boxes: Vec<UnroundedBox>,
    /// Opt-in resolved Taffy box edges (`capacity() == 0` when `capture_box_edges == false`).
    box_edges: Vec<ResolvedBoxEdges>,
    capture_box_edges: bool,
    box_edges_valid_gen: u64,
    rects: Vec<LayoutRect>,
    rect_gen: Vec<u64>,
    node_gens: Vec<u8>,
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
    /// Completed full inheritance walks (regression guard: display toggles must not trigger one).
    inherit_walks: u64,
    /// Out-of-flow boxes per containing block, in one flat pooled-CSR buffer.
    hoisted: NodeLists,
    /// Taffy-visible children of parents with `display: contents` / hoisted overlay children.
    box_children: BoxChildren,
    layout_gen: u64,
    last_viewport: Option<(NodeId, f32, f32)>,
    committed_store_rev: Option<(u64, u64)>,
    measurer: Arc<dyn TextMeasurer>,
    /// Reusable stack for inheritance walk (`(node_id, parent_rtl, parent_text)`).
    inherit_stack: Vec<(NodeId, bool, ResolvedTextStyle)>,
    /// Reusable stack of the post-layout commit walk ([`round::RoundFrame`]).
    round_stack: Vec<round::RoundFrame>,
    /// Active viewport & user-preference media environment for native `@media` evaluation.
    media_env: MediaEnv,
    /// Exact per-slot tracking for live `Responsive` and query-container nodes (Patch #19).
    had_responsive: Vec<bool>,
    had_container: Vec<bool>,
    responsive_node_count: u32,
    container_node_count: u32,
    counts_dirty: bool,
    responsive_tree_dirty: bool,
    /// Some `@media` rule patches `Layout::display` (box children depend on the `MediaEnv`).
    media_reshapes_boxes: bool,
    /// Width edges of every `@media` rule, rebuilt with the responsive tree.
    media_breakpoints: MediaBreakpoints,
    /// [`MediaBreakpoints::signature`] of `media_env`, recomputed when either changes.
    media_signature: u64,
    media_signature_dirty: bool,
    /// Per node: dense slot into `resp_memo` (`u32::MAX` = no `Responsive` row), rebuilt with
    /// the responsive tree.
    resp_memo_slot: Vec<responsive::RespMemoSlot>,
    resp_memo: Vec<responsive::RespMemo>,
    /// Lazy buffers allocated ONLY when `responsive_node_count > 0` / `container_node_count > 0`.
    subtree_has_responsive: Vec<bool>,
    has_responsive_typo: Vec<bool>,
    cached_env_hash: Vec<u64>,
    /// Per container: the scope its descendants see and its padding+border.
    container_records: GenSlots<ContainerRecord>,
    /// Per box: the env its own `@container` rules resolved against in the committed pass.
    resolved_container_env: GenSlots<ContainerEnv>,
    para_last_env_hash: Vec<u64>,
    /// Scratch paragraphs compiled under the live `@container` env while measuring responsive
    /// typography (the committed store holds the runs of the last committed env).
    measure_paragraphs: MeasureParagraphs,
    resp_order_scratch: Vec<NodeId>,
    /// Set when any structural / direction / typography change requires inheritance propagation.
    inherit_dirty: bool,
    /// Set when any cache entry was invalidated since the last full pass; when clear,
    /// `compute_layout` is a no-op (Taffy 0.16 re-runs the root positioning pass for unclaimed
    /// `position: fixed` boxes even on a full cache hit, allocating every frame).
    layout_dirty: bool,
    /// Root of the layout pass in flight; still set on entry only when that pass unwound.
    pass_root: Option<NodeId>,
    /// Isolated dry-run scratch so `measure_root` never mutates committed caches or state.
    dry: DryRunScratch,
    /// Inside the one re-run a pass may take after `@container` flipped the hoisted set.
    top_layer_rerun: bool,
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
            hoisted: NodeLists::default(),
            box_children: BoxChildren::default(),
            layout_gen: 0,
            last_viewport: None,
            committed_store_rev: None,
            measurer: Arc::new(HeuristicTextMeasurer),
            inherit_stack: Vec::new(),
            round_stack: Vec::new(),
            media_env: MediaEnv::default(),
            had_responsive: Vec::new(),
            had_container: Vec::new(),
            responsive_node_count: 0,
            container_node_count: 0,
            counts_dirty: true,
            responsive_tree_dirty: true,
            media_reshapes_boxes: false,
            media_breakpoints: MediaBreakpoints::default(),
            media_signature: 0,
            media_signature_dirty: true,
            resp_memo_slot: Vec::new(),
            resp_memo: Vec::new(),
            subtree_has_responsive: Vec::new(),
            has_responsive_typo: Vec::new(),
            cached_env_hash: Vec::new(),
            container_records: GenSlots::default(),
            resolved_container_env: GenSlots::default(),
            para_last_env_hash: Vec::new(),
            measure_paragraphs: MeasureParagraphs::default(),
            resp_order_scratch: Vec::new(),
            inherit_dirty: true,
            layout_dirty: true,
            pass_root: None,
            dry: DryRunScratch::default(),
            top_layer_rerun: false,
        }
    }

    /// Updates the active [`MediaEnv`]; returns `true` when it changed.
    pub fn set_media_env(&mut self, env: MediaEnv) -> bool {
        if self.media_env == env {
            return false;
        }
        self.media_env = env;
        self.media_signature_dirty = true;
        if self.responsive_node_count > 0 || self.counts_dirty {
            self.inherit_dirty |= self.media_change_reshapes_boxes();
            self.layout_dirty = true;
            self.top_layer.invalidate();
            self.dry.invalidate();
        }
        true
    }

    /// A `MediaEnv` change re-runs the inheritance walk only when an `@media` rule may flip a
    /// node into or out of `display: contents` (reshaping box children); responsive typography
    /// is resolved by measure-time compiles and the post-layout paragraph recompile.
    #[inline]
    fn media_change_reshapes_boxes(&self) -> bool {
        self.counts_dirty || self.responsive_tree_dirty || self.media_reshapes_boxes
    }

    #[inline]
    pub fn media_env(&self) -> MediaEnv {
        self.media_env
    }

    /// Visits `id`'s matching `@media` then `@container` patches under the last committed pass.
    pub fn visit_responsive_patches<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        f: &mut dyn FnMut(ConditionalTier, nve_store::RowPatchView<'a>),
    ) {
        if self.responsive_node_count == 0 || !store.has::<nve_tables::tables::Responsive>(id) {
            return;
        }
        let cenv = self.resolved_container_env(id);
        responsive::visit_node_responsive_patches(store, id, &self.media_env, cenv, f);
    }

    #[inline]
    pub fn layout_generation(&self) -> u64 {
        self.layout_gen
    }

    #[inline]
    pub fn responsive_node_count(&self) -> u32 {
        self.responsive_node_count
    }

    #[inline]
    pub fn container_node_count(&self) -> u32 {
        self.container_node_count
    }

    pub fn set_text_measurer(&mut self, measurer: Arc<dyn TextMeasurer>) {
        self.measurer = measurer;
        for c in &mut self.caches {
            c.clear();
        }
        self.dry.invalidate();
        self.layout_dirty = true;
    }

    pub fn text_measurer(&self) -> &Arc<dyn TextMeasurer> {
        &self.measurer
    }

    pub fn reset(&mut self) {
        self.caches.clear();
        self.boxes.clear();
        self.box_edges.clear();
        self.box_edges_valid_gen = 0;
        if !self.capture_box_edges {
            self.box_edges.shrink_to_fit();
        }
        self.rects.clear();
        self.rect_gen.clear();
        self.node_gens.clear();
        self.resolved_rtl.clear();
        self.resolved_text.clear();
        self.paragraphs.reset();
        self.was_contents.clear();
        self.was_transformed.clear();
        self.top_layer.clear();
        self.had_responsive.clear();
        self.had_container.clear();
        self.responsive_node_count = 0;
        self.container_node_count = 0;
        self.counts_dirty = true;
        self.responsive_tree_dirty = true;
        self.subtree_has_responsive.clear();
        self.has_responsive_typo.clear();
        self.cached_env_hash.clear();
        self.container_records.release();
        self.resolved_container_env.release();
        self.para_last_env_hash.clear();
        self.measure_paragraphs.reset();
        self.resp_order_scratch.clear();
        self.pass_root = None;
        self.hoisted.reset();
        self.box_children.reset();
        self.dry.reset();
        self.layout_gen = 0;
        self.last_viewport = None;
        self.committed_store_rev = None;
        self.inherit_dirty = true;
        self.layout_dirty = true;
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
            self.had_responsive.resize(cap, false);
            self.had_container.resize(cap, false);
            self.resolved_text.resize(cap, ResolvedTextStyle::default());
        }
        if self.capture_box_edges && self.box_edges.len() < cap {
            self.box_edges.resize(cap, ResolvedBoxEdges::default());
        }
        self.paragraphs.ensure_capacity(cap);
        self.hoisted.ensure_len(cap);
        self.box_children.ensure_len(cap);
    }

    pub(super) fn ensure_responsive_buffers(&mut self, cap: usize) {
        if self.responsive_node_count > 0 && self.cached_env_hash.len() < cap {
            self.cached_env_hash.resize(cap, 0);
            self.subtree_has_responsive.resize(cap, false);
            self.has_responsive_typo.resize(cap, false);
            self.para_last_env_hash.resize(cap, 0);
        }
        if self.container_node_count > 0 {
            self.container_records.ensure_len(cap);
            self.resolved_container_env.ensure_len(cap);
        }
    }

    #[inline]
    pub fn paragraphs(&self) -> &ParagraphStore {
        &self.paragraphs
    }

    /// Computes layout for `root` at `viewport` directly from `store` columns, self-gated per the
    /// [`StoreLayoutEngine::compute_layout`] contract: returns `false` without a pass when
    /// nothing was invalidated since the last one, `true` when rects may have changed.
    pub fn compute_layout(&mut self, store: &NodeStore, root: NodeId, viewport: Viewport) -> bool {
        self.compute_layout_with_interaction(store, root, viewport, None)
    }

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
            self.layout_dirty = true;
            return true;
        }

        if let Some(unwound) = self.pass_root.take() {
            // The previous pass unwound (host `TextMeasurer` panic behind `ffi_catch_unwind`).
            // Taffy caches the root's in-flow layout *before* its positioning pass records the
            // root's hoisted `position: fixed` boxes, so a retry hitting that cache would skip
            // them for good: drop the unwound root's cache. (A `Drop` guard cannot do this:
            // `LayoutView` borrows `caches` for the whole pass.)
            if let Some(cache) = self.caches.get_mut(unwound.index()) {
                cache.clear();
            }
        }

        // Layout runs in logical points; `scale_factor` only maps the result to device pixels
        // downstream, so it is not part of the key.
        let vp_key = (root, viewport.width, viewport.height);
        if self.last_viewport != Some(vp_key) {
            if self.last_viewport.is_some_and(|(r, _, _)| r != root) {
                // A new root re-resolves inheritance from itself down and re-hoists fixed boxes
                // to itself. Caches (keyed by size inputs only) and hoisted lists recorded under
                // the old root would otherwise be hit or walked again: e.g. a node laid out with
                // root-pass inputs under the new root would keep the old root's fixed boxes.
                self.invalidate_all(store);
            }
            self.media_env.width_pt = viewport.width;
            self.media_env.height_pt = viewport.height;
            self.media_signature_dirty = true;
            if self.responsive_node_count > 0 {
                self.inherit_dirty |= self.media_change_reshapes_boxes();
                self.top_layer.invalidate();
            }
            self.caches[root.index()].clear();
            self.last_viewport = Some(vp_key);
            self.layout_dirty = true;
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
        if self.responsive_node_count > 0 && (responsive_tree_changed || self.media_signature_dirty)
        {
            if responsive_tree_changed {
                self.media_breakpoints.rebuild(store);
            }
            self.media_signature = self.media_breakpoints.signature(&self.media_env);
            self.media_signature_dirty = false;
        }
        if !self.layout_dirty {
            // Nothing was invalidated since the last pass: every box and rounded rect is current.
            return false;
        }
        self.ensure_responsive_buffers(store.capacity());
        // Base rows may have changed since the last pass: memoized overlays are per pass.
        if self.responsive_node_count > 0 {
            self.measure_paragraphs.begin_pass(store.capacity());
        }
        for entry in &mut self.resp_memo {
            entry.0 = 0;
        }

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
            resolved_rtl: &self.resolved_rtl,
            resolved_text: &self.resolved_text,
            subtree_has_responsive: &self.subtree_has_responsive,
            has_responsive_typo: &self.has_responsive_typo,
            paragraphs: &self.paragraphs,
            caches: &mut self.caches,
            cached_env_hash: &mut self.cached_env_hash,
            container_records: &mut self.container_records,
            active_container: ActiveContainer::ROOT,
            in_oof_layout: false,
            measure_paragraphs: RefCell::new(&mut self.measure_paragraphs),
            resp_memo_slot: &self.resp_memo_slot,
            resp_memo: RefCell::new(&mut self.resp_memo),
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
        };

        self.pass_root = Some(root);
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
        if envs_changed && self.refresh_top_layer_after_pass(store, root, interaction) {
            // New `@container` envs flipped a top-layer root's chain. Containment keeps each
            // container's own env independent of its contents, but a re-hoisted root can still
            // resize a sibling container and flip another env: re-run at most once, then defer.
            self.pass_root = None;
            if self.top_layer_rerun {
                debug_assert!(false, "top-layer hoisting did not converge after one re-run");
                return true; // `layout_dirty` stays set: the next frame lays out the new set.
            }
            self.top_layer_rerun = true;
            let _ = self.compute_layout_with_interaction(store, root, viewport, interaction);
            self.top_layer_rerun = false;
            return true;
        }
        if self.responsive_node_count > 0 {
            self.sync_committed_responsive_paragraphs(store, interaction);
        }
        if self.capture_box_edges {
            self.box_edges_valid_gen = self.layout_gen;
        }
        // Cleared only once the pass completed: a pass unwinding out of a host `TextMeasurer`
        // leaves the engine dirty (and `pass_root` armed) so the next frame retries cleanly.
        self.layout_dirty = false;
        self.pass_root = None;
        true
    }

    /// Recompiles committed responsive paragraphs whose `(MediaEnv, @container env chain)` changed
    /// since their last compile, so painted runs match the runs layout measured.
    fn sync_committed_responsive_paragraphs(
        &mut self,
        store: &NodeStore,
        interaction: Option<&InteractionTracker>,
    ) {
        if self.has_responsive_typo.is_empty() {
            return;
        }
        let cenvs = &self.resolved_container_env;
        let lookup = |n: NodeId| committed_container_env(cenvs, n);
        let env = ResponsiveTextEnv {
            media: &self.media_env,
            container_env_of: &lookup,
        };
        for si in 0..self.paragraphs.spans().len() {
            let pid = self.paragraphs.spans()[si].owner_node_id;
            let pidx = pid.index();
            if !self.has_responsive_typo.get(pidx).copied().unwrap_or(false) {
                continue;
            }
            let h = paragraph_env_hash(store, pid, self.media_signature, &lookup);
            if self.para_last_env_hash[pidx] == h {
                continue;
            }
            self.para_last_env_hash[pidx] = h;
            let parent = store.parent(pid);
            let parent_text = parent
                .and_then(|p| self.resolved_text.get(p.index()).copied())
                .unwrap_or_default();
            let parent_rtl = parent
                .and_then(|p| self.resolved_rtl.get(p.index()).copied())
                .unwrap_or(false);
            self.paragraphs.recompile_paragraph(
                store,
                pid,
                parent_text,
                parent_rtl,
                interaction,
                Some(env),
            );
        }
    }

    /// Measures `root` under `constraints` (or unconstrained intrinsic sizing when `ideal` is
    /// `true`) into isolated dry-run scratch without mutating committed caches, boxes, rects,
    /// hoisted out-of-flow lists, resolved inheritance, `last_viewport`, or `layout_dirty`.
    pub fn measure_root(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        constraints: SizeConstraints,
        ideal: bool,
    ) -> SurfaceMeasure {
        // Committed lists stay valid with hoisted overlays present: dry runs read the root's
        // list without its appended top-layer roots (`BoxChildren::get_in_flow`).
        let committed_inherit = (!self.inherit_dirty
            && self.top_layer.root() == root
            && !self.counts_dirty
            && !self.responsive_tree_dirty
            && !self.media_signature_dirty
            && self.committed_store_rev == Some((store.instance_id(), store.frame()))
            && self.resolved_rtl.len() >= store.capacity()
            && self.last_viewport.is_some_and(|(r, _, _)| r == root))
        .then_some(InheritView {
            resolved_rtl: &self.resolved_rtl,
            resolved_text: &self.resolved_text,
            paragraphs: &self.paragraphs,
            box_children: &self.box_children,
            top_layer: &self.top_layer,
            responsive_node_count: self.responsive_node_count,
            container_node_count: self.container_node_count,
            media_signature: self.media_signature,
            subtree_has_responsive: &self.subtree_has_responsive,
            has_responsive_typo: &self.has_responsive_typo,
        });
        self.dry.measure_root(
            store,
            root,
            constraints,
            ideal,
            self.media_env,
            committed_inherit,
            &*self.measurer,
        )
    }

    #[inline]
    pub fn layout_of(&self, id: NodeId) -> Option<LayoutRect> {
        let idx = id.index();
        (idx < self.rect_gen.len()
            && self.layout_gen != 0
            && self.rect_gen[idx] == self.layout_gen
            && self.node_gens[idx] == id.generation())
        .then(|| self.rects[idx])
    }

    #[inline]
    pub fn resolved_rtl(&self, id: NodeId) -> bool {
        let idx = id.index();
        self.node_gens.get(idx).copied() == Some(id.generation())
            && self.resolved_rtl.get(idx).copied().unwrap_or(false)
    }

    #[inline]
    pub fn resolved_text(&self, id: NodeId) -> ResolvedTextStyle {
        let idx = id.index();
        if self.node_gens.get(idx).copied() == Some(id.generation()) {
            self.resolved_text.get(idx).copied().unwrap_or_default()
        } else {
            ResolvedTextStyle::default()
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod hoisted_tests;

#[cfg(test)]
mod contents_tests;

#[cfg(test)]
mod clean_frame_tests;
