//! Direct Taffy 0.16 low-level layout (`LayoutPartialTree` / `CoreStyle`) over `NodeStore` columns.
//!
//! Eliminates `TaffyTree`, per-change 560 B `taffy::Style` rebuilds, `TaffySlot`, `TaffyNodeContext`,
//! and `unsafe impl Send`. Holds only dense `Vec<taffy::Cache>`, 16 B unrounded boxes, 16 B absolute
//! rounded rects, and resolved inherited direction/typography arrays.

mod box_edges;
mod contents;
mod dry_run;
mod layout_view;
mod node_lists;
mod style_view;
mod sync;
mod transform_cb;

use std::sync::Arc;

use nve_engine::{InteractionTracker, LayoutRect, Viewport};
use nve_tables::tables::{
    Layout as NveLayout, Position as NvePosition, is_display_contents, is_node_display_none,
    is_open_overlay,
};

use crate::{
    HeuristicTextMeasurer, ParagraphStore, ResolvedBoxEdges, ResolvedTextStyle, SizeConstraints,
    SurfaceMeasure, TextMeasurer,
};
use nve_store::{NodeId, NodeStore};

use taffy::compute_root_layout;
use taffy::geometry::Size;
use taffy::style::AvailableSpace;
use taffy::tree::Cache;

use contents::BoxChildren;
use dry_run::DryRunScratch;
use layout_view::LayoutView;
use node_lists::NodeLists;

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
    /// Per slot: was hoisted to the layout root as an effectively-open top-layer `Overlay`.
    was_hoisted_overlay: Vec<bool>,
    /// Effectively-open top-layer `Overlay` nodes hoisted to the layout root in DFS document order.
    hoisted_overlays: Vec<NodeId>,
    /// O(1) gate indicating whether `hoisted_overlays` is non-empty.
    has_hoisted_overlays: bool,
    /// Out-of-flow boxes per containing block, in one flat pooled-CSR buffer.
    hoisted: NodeLists,
    /// Taffy-visible children of parents with `display: contents` / hoisted overlay children.
    box_children: BoxChildren,
    layout_gen: u64,
    last_viewport: Option<(NodeId, f32, f32)>,
    committed_store_rev: Option<(u64, u64)>,
    measurer: Arc<dyn TextMeasurer>,
    /// Reusable stack for inheritance walk (`(node_id, parent_rtl, parent_text, ancestor_hidden)`).
    inherit_stack: Vec<(NodeId, bool, ResolvedTextStyle, bool)>,
    /// Reusable stack for fused rounding + absolute origin accumulation (`(id, px, py, hidden)`).
    round_stack: Vec<(NodeId, f32, f32, bool)>,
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
}

#[inline]
fn is_out_of_flow(store: &NodeStore, id: NodeId) -> bool {
    // `display: contents` generates no box, so `position` does not take it out of flow: its
    // children flatten into the parent box in flow (CSS Display 3 §2.5).
    !is_node_display_none(store, id)
        && !is_display_contents(store, id)
        && (is_open_overlay(store, id)
            || store
                .try_row::<NveLayout>(id)
                .is_some_and(|l| matches!(l.position(), NvePosition::Absolute | NvePosition::Fixed)))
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
            was_hoisted_overlay: Vec::new(),
            hoisted_overlays: Vec::new(),
            has_hoisted_overlays: false,
            hoisted: NodeLists::default(),
            box_children: BoxChildren::default(),
            layout_gen: 0,
            last_viewport: None,
            committed_store_rev: None,
            measurer: Arc::new(HeuristicTextMeasurer),
            inherit_stack: Vec::new(),
            round_stack: Vec::new(),
            inherit_dirty: true,
            layout_dirty: true,
            pass_root: None,
            dry: DryRunScratch::default(),
        }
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
        self.was_hoisted_overlay.clear();
        self.hoisted_overlays.clear();
        self.has_hoisted_overlays = false;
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
            self.was_hoisted_overlay.resize(cap, false);
            self.resolved_text.resize(cap, ResolvedTextStyle::default());
        }
        if self.capture_box_edges && self.box_edges.len() < cap {
            self.box_edges.resize(cap, ResolvedBoxEdges::default());
        }
        self.paragraphs.ensure_capacity(cap);
        self.hoisted.ensure_len(cap);
        self.box_children.ensure_len(cap);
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
            self.caches[root.index()].clear();
            self.last_viewport = Some(vp_key);
            self.layout_dirty = true;
        }

        self.propagate_inheritance(store, root, interaction);
        if !self.layout_dirty {
            // Nothing was invalidated since the last pass: every box and rounded rect is current.
            return false;
        }

        let mut view = LayoutView {
            store,
            root_index: root.index() as u32,
            root_fills_viewport: true,
            dry_run: false,
            viewport: (viewport.width, viewport.height),
            resolved_rtl: &self.resolved_rtl,
            paragraphs: &self.paragraphs,
            caches: &mut self.caches,
            cache_gen: None,
            boxes: &mut self.boxes,
            box_edges: self
                .capture_box_edges
                .then_some(self.box_edges.as_mut_slice()),
            hoisted: Some(&mut self.hoisted),
            box_children: &self.box_children,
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

        // Fused cumulative rounding + absolute origin accumulation (honoring containing-block
        // hoisting for `position: absolute` and `position: fixed`).
        self.layout_gen = self.layout_gen.wrapping_add(1).max(1);
        let cur_gen = self.layout_gen;
        self.round_stack.clear();
        self.round_stack.push((root, 0.0, 0.0, false));
        while let Some((id, px, py, ancestor_hidden)) = self.round_stack.pop() {
            if !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            let idx = id.index();
            // `display: contents` generates no box: a zero rect at the parent origin, which its
            // children (laid out by Taffy as the parent's) inherit unchanged.
            let b = if id != root && is_display_contents(store, id) {
                if self.capture_box_edges && idx < self.box_edges.len() {
                    self.box_edges[idx] = ResolvedBoxEdges::default();
                }
                UnroundedBox::default()
            } else {
                self.boxes[idx]
            };
            let cx = px + b.x;
            let cy = py + b.y;
            let rx = cx.round();
            let ry = cy.round();
            let rw = (cx + b.w).round() - rx;
            let rh = (cy + b.h).round() - ry;
            self.rects[idx] = LayoutRect {
                x: rx,
                y: ry,
                width: rw,
                height: rh,
            };
            self.rect_gen[idx] = cur_gen;
            self.node_gens[idx] = id.generation();

            let self_hidden = ancestor_hidden || is_node_display_none(store, id);

            if !self_hidden {
                for &child in self.hoisted.get(idx).iter().rev() {
                    if store.is_live(child) {
                        self.round_stack.push((child, cx, cy, false));
                    }
                }
            }
            if !store.is_inline_context_root(id) {
                for &child in store.children(id).iter().rev() {
                    let child_hoisted = self.has_hoisted_overlays
                        && self
                            .was_hoisted_overlay
                            .get(child.index())
                            .copied()
                            .unwrap_or(false);
                    if child_hoisted || (!self_hidden && is_out_of_flow(store, child)) {
                        continue;
                    }
                    self.round_stack.push((child, cx, cy, self_hidden));
                }
            }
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
        let committed_inherit = (!self.inherit_dirty
            && !self.has_hoisted_overlays
            && self.committed_store_rev == Some((store.instance_id(), store.frame()))
            && self.resolved_rtl.len() >= store.capacity()
            && self.last_viewport.is_some_and(|(r, _, _)| r == root))
        .then_some((
            self.resolved_rtl.as_slice(),
            &self.paragraphs,
            &self.box_children,
        ));
        self.dry.measure_root(
            store,
            root,
            constraints,
            ideal,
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
