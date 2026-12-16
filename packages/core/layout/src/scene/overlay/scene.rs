//! Top-layer floating [`Overlay`] reconciliation and visual-rect queries on [`LaidOutScene`].
//!
//! Resolves viewport-space top-layer origins for every hoisted `nv.overlay` root of the layout
//! engine's [`crate::TopLayerIndex`] (anchored via `DebugId::id` through
//! [`crate::overlay::compute_overlay_position`], or viewport-centered for unanchored modals)
//! using reusable zero-alloc dense storage.

use nativeview_abi::ColorRgba;
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, TableStorage};
use nativeview_tables::tables::{
    AnchorFallbackKind, AnchorSizeMatch, DebugId, Layout as NvLayout, Overlay, OverlayFlags,
    OverlayLayer, Position as NvPosition, ResolvedAnchorFallback, Responsive,
    Transform as TransformTable,
};
use nativeview_tables::transform::Transform2D;

use crate::overlay::{
    PositionOptions, Rect, Size, Viewport as OverlayViewport, compute_overlay_position,
};
use crate::anchor::AnchorIndex;
use crate::{MAX_TREE_DEPTH, StoreLayoutEngine};

use super::super::LaidOutScene;
use super::resolved::{ResolvedOverlay, topmost_modal_index};

const OVERLAY_NONE: u32 = u32::MAX;

/// Reusable zero-allocation top-layer overlay state owned by [`LaidOutScene`].
#[derive(Debug, Clone, Default)]
pub struct OverlayState {
    resolved: Vec<ResolvedOverlay>,
    /// Dense `NodeId::index() -> index into resolved` (`OVERLAY_NONE` when absent).
    node_to_overlay: Vec<u32>,
    /// `TopLayerIndex::generation` the resolved set was built from.
    top_layer_generation: u64,
    /// Reusable scoped anchor index (`Responsive::anchor_name` + `DebugId::id`) rebuilt only when
    /// open anchored overlays exist (0 steady-state allocations).
    anchor_index: AnchorIndex,
    /// Reusable buffer forwarding `(overlay_node, ResolvedAnchorFallback)` to the layout engine.
    pub(crate) fallback_scratch: Vec<(NodeId, ResolvedAnchorFallback)>,
    /// Reusable buffer of `(anchor_node, visual_rect)` for `position: fixed` in-tree anchors.
    pub(crate) fixed_anchor_rects: Vec<(NodeId, LayoutRect)>,
    /// Set by `reconcile_overlays_with_transform` when a layout-affecting anchored-fallback rule
    /// flipped on an overlay descendant and requires one localized re-layout pass.
    pub(crate) fallback_needs_relayout: bool,
    /// Resolved anchor `NodeId`s for currently open anchored overlays (empty when only unanchored
    /// modals or zero overlays are open), enabling O(1) composite-frame gating.
    anchored_nodes: Vec<NodeId>,
    /// Index in `resolved` (paint order) of the last modal.
    topmost_modal: Option<u32>,
    /// Monotonic count of completed full overlay reconcile passes (diagnostic & regression guard).
    reconcile_count: u64,
    /// Monotonic generation bumped whenever open overlay state changes (invalidates `stacking_cache`).
    generation: u64,
}

impl OverlayState {
    /// Returns the monotonic generation counter bumped whenever open overlay state changes.
    #[inline]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Returns the total number of overlay reconciliation passes executed.
    #[inline]
    pub fn reconcile_count(&self) -> u64 {
        self.reconcile_count
    }

    /// Returns the slice of open overlay node IDs currently anchored to another node.
    #[inline]
    pub fn anchored_nodes(&self) -> &[NodeId] {
        &self.anchored_nodes
    }

    #[inline]
    fn bump_generation(&mut self) {
        self.generation = self.generation.wrapping_add(1).max(1);
    }

    /// Returns all currently open top-layer overlays in back-to-front paint order.
    #[inline]
    pub fn open_overlays(&self) -> &[ResolvedOverlay] {
        &self.resolved
    }

    /// Looks up the [`ResolvedOverlay`] for `id` in O(1), or `None` if not open.
    #[inline]
    pub fn get(&self, id: NodeId) -> Option<ResolvedOverlay> {
        let &idx = self.node_to_overlay.get(id.index())?;
        if idx == OVERLAY_NONE {
            return None;
        }
        let ro = *self.resolved.get(idx as usize)?;
        (ro.node == id).then_some(ro)
    }

    /// Returns `true` if `id` is currently an open top-layer overlay.
    #[inline]
    pub fn is_open_overlay(&self, id: NodeId) -> bool {
        self.get(id).is_some()
    }

    /// Clears all resolved overlays and anchor indices, bumping [`Self::generation`].
    #[inline]
    pub fn clear(&mut self) {
        self.topmost_modal = None;
        for ro in &self.resolved {
            let i = ro.node.index();
            if i < self.node_to_overlay.len() {
                self.node_to_overlay[i] = OVERLAY_NONE;
            }
        }
        self.resolved.clear();
        // Never a real generation: the next gated reconcile always runs.
        self.top_layer_generation = u64::MAX;
        self.anchor_index.clear();
        self.fallback_scratch.clear();
        self.fixed_anchor_rects.clear();
        self.fallback_needs_relayout = false;
        self.anchored_nodes.clear();
        self.bump_generation();
    }

    /// The topmost (last painted) resolved modal.
    #[inline]
    pub fn topmost_modal(&self) -> Option<NodeId> {
        self.topmost_modal.map(|i| self.resolved[i as usize].node)
    }

    /// Paint-order index in [`Self::open_overlays`] of the topmost resolved modal, in O(1).
    #[inline]
    pub fn topmost_modal_index(&self) -> Option<usize> {
        self.topmost_modal.map(|i| i as usize)
    }

    /// `true` when a modal is resolved and `id`'s nearest resolved ancestor-or-self overlay is
    /// painted below the topmost modal, or there is none (the background): HTML modal-dialog
    /// `inert`. O(depth) with an O(1) paint position per hop. Non-modal backdrop scrims block
    /// pointers in hit-testing but make nothing inert.
    pub fn is_inert_under_modal(&self, store: &NodeStore, id: NodeId) -> bool {
        let Some(modal) = self.topmost_modal else {
            return false;
        };
        let mut cur = id;
        for _ in 0..MAX_TREE_DEPTH {
            if let Some(&pos) = self.node_to_overlay.get(cur.index())
                && pos != OVERLAY_NONE
                && self.resolved[pos as usize].node == cur
            {
                return pos < modal;
            }
            match store.parent(cur) {
                Some(p) if p != cur => cur = p,
                _ => return true,
            }
        }
        true
    }

    fn clear_indices(&mut self) {
        let had = !self.resolved.is_empty();
        self.topmost_modal = None;
        for ro in &self.resolved {
            let i = ro.node.index();
            if i < self.node_to_overlay.len() {
                self.node_to_overlay[i] = OVERLAY_NONE;
            }
        }
        self.resolved.clear();
        self.anchored_nodes.clear();
        if had {
            self.bump_generation();
        }
    }

    fn set_index(&mut self, id: NodeId, idx: u32) {
        let i = id.index();
        if i >= self.node_to_overlay.len() {
            self.node_to_overlay.resize(i + 1, OVERLAY_NONE);
        }
        self.node_to_overlay[i] = idx;
    }

    #[inline]
    pub(crate) fn take_fallback_needs_relayout(&mut self) -> bool {
        core::mem::replace(&mut self.fallback_needs_relayout, false)
    }
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Open top-layer overlays in deterministic document paint order.
    #[inline]
    pub fn open_overlays(&self) -> &[ResolvedOverlay] {
        self.overlays.open_overlays()
    }

    /// Reconciled top-layer geometry for `id` if it is currently an open [`Overlay`].
    #[inline]
    pub fn resolved_overlay(&self, id: NodeId) -> Option<ResolvedOverlay> {
        self.overlays.get(id)
    }

    /// Monotonic count of completed full overlay reconcile passes.
    #[inline]
    pub fn overlay_reconcile_count(&self) -> u64 {
        self.overlays.reconcile_count()
    }

    /// Returns `true` iff any open anchored overlay's resolved anchor (or one of its DOM
    /// ancestors) is present in `dirty_nodes`. O(1) `false` when no anchored overlays are open
    /// (e.g., no overlays or only unanchored modals).
    pub fn any_overlay_anchor_affected(&self, store: &NodeStore, dirty_nodes: &[NodeId]) -> bool {
        let anchors = self.overlays.anchored_nodes();
        if anchors.is_empty() || dirty_nodes.is_empty() {
            return false;
        }
        for &anchor_id in anchors {
            let mut cur = Some(anchor_id);
            for _ in 0..MAX_TREE_DEPTH {
                let Some(nid) = cur else {
                    break;
                };
                if dirty_nodes.contains(&nid) {
                    return true;
                }
                cur = store.parent(nid).filter(|&p| p != nid);
            }
        }
        false
    }

    /// Fast-path guard around [`Self::reconcile_overlays_with_transform`] for the commit
    /// pipeline: skips all work in `O(1)` when neither the hoisted set nor any overlay input
    /// (`layout`, `scroll`, `transform`, `DebugId`, `Responsive`, tree structure) changed.
    pub(crate) fn reconcile_overlays_if_needed(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        layout_or_scroll_changed: bool,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
    ) {
        let top_layer = self.layout.top_layer();
        let top_layer_gen = top_layer.generation();
        if top_layer.hoisted().is_empty() {
            if !self.overlays.resolved.is_empty() {
                self.overlays.clear_indices();
                let _ = self.sync_overlay_anchor_fallbacks(store);
            }
            self.overlays.top_layer_generation = top_layer_gen;
            return;
        }
        if !layout_or_scroll_changed
            && self.overlays.top_layer_generation == top_layer_gen
            && changes.removed.is_empty()
            && changes.children.is_empty()
            && changes.table(Overlay::slot()).is_none()
            && changes.table(DebugId::slot()).is_none()
            && changes.table(Responsive::slot()).is_none()
            && changes.table(TransformTable::slot()).is_none()
            && changes.table(NvLayout::slot()).is_none()
        {
            return;
        }
        self.reconcile_overlays_with_transform(store, resolve_transform);
    }

    /// Reconciles viewport-space top-layer coordinates for every hoisted overlay root of the
    /// layout engine's [`crate::TopLayerIndex`], in its document paint order (O(1) fast-exit
    /// when nothing is hoisted; zero heap allocations in steady state). Anchor visual rects are
    /// read through `resolve_transform` so animated anchor transforms reposition anchored
    /// overlays in lockstep (backends call this directly after scroll-only frames).
    pub fn reconcile_overlays_with_transform(
        &mut self,
        store: &NodeStore,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
    ) {
        self.overlays.clear_indices();
        self.scroll.take_moved();
        let top_layer = self.layout.top_layer();
        self.overlays.top_layer_generation = top_layer.generation();
        let hoisted_len = top_layer.hoisted().len();
        if hoisted_len == 0 {
            return;
        }
        let any_anchored = top_layer.hoisted().iter().any(|&id| {
            store
                .try_row::<Overlay>(id)
                .is_some_and(|ov| !ov.anchor_id().is_empty())
        });
        self.overlays.reconcile_count = self.overlays.reconcile_count.wrapping_add(1);

        let mut anchor_index = core::mem::take(&mut self.overlays.anchor_index);
        if any_anchored {
            anchor_index.rebuild_named(store);
        }

        for i in 0..hoisted_len {
            let id = self.layout.top_layer().hoisted()[i];
            let Some(ov) = store.try_row::<Overlay>(id) else {
                continue;
            };
            let ro =
                self.compute_resolved_overlay(store, id, ov, &mut anchor_index, &resolve_transform);
            if !ro.anchor.is_null() && !self.overlays.anchored_nodes.contains(&ro.anchor) {
                self.overlays.anchored_nodes.push(ro.anchor);
            }
            let slot_idx = self.overlays.resolved.len() as u32;
            self.overlays.resolved.push(ro);
            self.overlays.set_index(id, slot_idx);
        }
        self.overlays.topmost_modal = topmost_modal_index(&self.overlays.resolved).map(|i| i as u32);
        self.overlays.bump_generation();
        self.overlays.anchor_index = anchor_index;
        if self.sync_overlay_anchor_fallbacks(store) {
            self.overlays.fallback_needs_relayout = true;
        }
    }

    /// Re-resolves in-tree anchored elements (`Responsive::anchor_target`) against live scene
    /// scroll offsets and transform-aware anchor visual rects (`position: fixed` anchors).
    /// O(1) no-op when no in-tree anchors exist.
    pub fn reconcile_in_tree_anchors_with_transform(
        &mut self,
        store: &NodeStore,
        resolve_transform: impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
    ) {
        if !self.layout.has_in_tree_anchors() {
            return;
        }
        let mut fixed_rects = core::mem::take(&mut self.overlays.fixed_anchor_rects);
        fixed_rects.clear();
        let mut anchor_index = core::mem::take(&mut self.overlays.anchor_index);
        let mut rebuilt = false;
        if let Some(TableStorage {
            owners, row_count, ..
        }) = store.table_storage(Responsive::slot())
        {
            for &nid in owners.iter().take(row_count) {
                if nid.is_null()
                    || !store.is_connected(nid)
                    || store.is_inline(nid)
                    || self.layout.top_layer().is_hoisted(nid)
                {
                    continue;
                }
                let effective = self.style_cascade().effective_box(store, nid);
                if effective.is_out_of_flow()
                    && effective.position == NvPosition::Fixed
                    && let Some(resp) = store.try_row::<Responsive>(nid)
                    && resp.has_anchor_target()
                {
                    if !rebuilt {
                        anchor_index.rebuild_named(store);
                        rebuilt = true;
                    }
                    if let Some(aid) =
                        anchor_index.lookup_scoped(store, nid, resp.anchor_target(), true)
                        && !fixed_rects.iter().any(|&(k, _)| k == aid)
                        && let Some(vr) =
                            self.visual_rect_of_with_transform(store, aid, &resolve_transform)
                    {
                        fixed_rects.push((aid, vr));
                    }
                }
            }
        }
        self.overlays.anchor_index = anchor_index;
        let scroll = &self.scroll;
        let interaction = &self.interaction;
        let updated = self.layout.reconcile_in_tree_anchors_with_scene(
            store,
            NodeId::ROOT,
            self.viewport,
            Some(interaction),
            &|nid| scroll.get(nid),
            &fixed_rects,
        );
        self.overlays.fixed_anchor_rects = fixed_rects;
        if updated {
            self.layout_epoch = self.layout_epoch.wrapping_add(1);
            self.scroll_bounds_cache.get_mut().invalidate_all();
        }
    }

    /// Pushes open anchored overlays' [`ResolvedAnchorFallback`] state into the layout engine so
    /// descendant `@container anchored(fallback: ...)` rules update immediately. Returns `true`
    /// when a layout-affecting fallback rule changed and requires one localized re-layout pass.
    pub(crate) fn sync_overlay_anchor_fallbacks(&mut self, store: &NodeStore) -> bool {
        let mut scratch = core::mem::take(&mut self.overlays.fallback_scratch);
        scratch.clear();
        for ro in &self.overlays.resolved {
            if !ro.anchor.is_null() {
                scratch.push((ro.node, ro.fallback));
            }
        }
        let needs_relayout =
            self.layout
                .sync_overlay_anchor_fallbacks(store, &scratch, Some(&self.interaction));
        self.overlays.fallback_scratch = scratch;
        needs_relayout
    }

    fn compute_resolved_overlay(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        ov: nativeview_tables::tables::OverlayRef<'_>,
        anchor_index: &mut AnchorIndex,
        resolve_transform: &impl Fn(NodeId, Option<Transform2D>) -> Option<Transform2D>,
    ) -> ResolvedOverlay {
        let base_rect = self.layout.layout_of(id).unwrap_or_default();
        let opts = ov.options();
        let layer = ov.layer();
        let presentation = ov.presentation();
        let is_modal = layer == OverlayLayer::Modal;
        let has_backdrop_scrim = is_modal || opts.contains(OverlayFlags::BACKDROP_SCRIM);
        let light_dismiss = opts.light_dismiss_on(layer);
        let close_on_escape = opts.closes_on_escape();
        let backdrop_color = ColorRgba::from(ov.backdrop_color());
        let pad = if ov.viewport_padding_px().is_finite() {
            ov.viewport_padding_px().max(0.0)
        } else {
            0.0
        };
        let vp_w = if self.viewport.width.is_finite() {
            self.viewport.width.max(0.0)
        } else {
            0.0
        };
        let vp_h = if self.viewport.height.is_finite() {
            self.viewport.height.max(0.0)
        } else {
            0.0
        };

        let anchor_id = ov.anchor_id();
        let anchor = anchor_index.lookup_scoped(store, id, anchor_id, true);
        if let Some(aid) = anchor
            && let Some(ar) = self.visual_rect_of_with_transform(store, aid, resolve_transform)
        {
            let auto_size = opts.contains(OverlayFlags::AUTO_SIZE);
            let size_match = ov.size_match();
            let pos_opts = PositionOptions {
                placement: ov.placement(),
                offset: ov.offset_px(),
                viewport_padding: pad,
                flip: opts.contains(OverlayFlags::FLIP),
                shift: opts.contains(OverlayFlags::SHIFT),
                auto_size,
                fallback_placements: Vec::new(),
            };
            let vp_max_w = (vp_w - 2.0 * pad).max(0.0);
            let vp_max_h = (vp_h - 2.0 * pad).max(0.0);
            let mut effective_base_w = if size_match.matches_width() {
                ar.width
            } else if auto_size {
                base_rect.width.max(ar.width)
            } else {
                base_rect.width
            };
            let mut effective_base_h = if size_match.matches_height() {
                ar.height
            } else {
                base_rect.height
            };
            if pos_opts.shift || auto_size {
                effective_base_w = effective_base_w.min(vp_max_w);
                effective_base_h = effective_base_h.min(vp_max_h);
            }
            if size_match != AnchorSizeMatch::None {
                let kw = size_match.matches_width().then_some(effective_base_w);
                let kh = size_match.matches_height().then_some(effective_base_h);
                let w_diff = kw.is_some_and(|w| (w - base_rect.width).abs() > 1e-3);
                let h_diff = kh.is_some_and(|h| (h - base_rect.height).abs() > 1e-3);
                if (w_diff || h_diff)
                    && let Some((rw, rh)) = self.layout.relayout_overlay_with_size(
                        store,
                        NodeId::ROOT,
                        id,
                        (kw, kh),
                        self.viewport,
                        Some(&self.interaction),
                    )
                {
                    effective_base_w = rw;
                    effective_base_h = rh;
                    if pos_opts.shift || auto_size {
                        effective_base_w = effective_base_w.min(vp_max_w);
                        effective_base_h = effective_base_h.min(vp_max_h);
                    }
                }
            }
            let computed = compute_overlay_position(
                Rect::new(ar.x, ar.y, ar.width, ar.height),
                Size::new(effective_base_w, effective_base_h),
                OverlayViewport::new(vp_w, vp_h),
                &pos_opts,
            );
            let width = computed
                .max_width
                .map_or(effective_base_w, |mw| effective_base_w.min(mw));
            let height = computed
                .max_height
                .map_or(effective_base_h, |mh| effective_base_h.min(mh));
            return ResolvedOverlay {
                node: id,
                origin_x: computed.x,
                origin_y: computed.y,
                width,
                height,
                placement: computed.placement,
                layer,
                presentation,
                is_modal,
                has_backdrop_scrim,
                light_dismiss,
                close_on_escape,
                backdrop_color,
                anchor: aid,
                fallback: computed.fallback,
            };
        }

        // Unanchored overlay: center modals when no explicit inset overrides are set; resolve
        // explicit viewport insets (`inset_bottom: 0`, `inset_left: 0`, `inset_right: 0`, …)
        // directly against the viewport so bottom sheets & corner overlays dock identically to Web.
        let l = self.style_cascade().overlay_box_layout(store, id);
        let (cq_w, cq_h) = {
            let (cw, ch) = self.layout.committed_cq_basis(id);
            (
                if cw > 0.0 { cw } else { vp_w },
                if ch > 0.0 { ch } else { vp_h },
            )
        };
        let resolve_len = |len: nativeview_store::Length, ref_size: f32| -> Option<f32> {
            len.resolve_with_container(ref_size, cq_w, cq_h)
                .filter(|v| v.is_finite())
        };
        let (inset_top, inset_right, inset_bottom, inset_left) = (
            resolve_len(l.inset_top, vp_h),
            resolve_len(l.inset_right, vp_w),
            resolve_len(l.inset_bottom, vp_h),
            resolve_len(l.inset_left, vp_w),
        );
        let has_explicit_inset = inset_top.is_some()
            || inset_right.is_some()
            || inset_bottom.is_some()
            || inset_left.is_some();

        let mut w = (l.width.is_percent() || l.width.is_container_relative())
            .then(|| resolve_len(l.width, vp_w))
            .flatten()
            .map_or(base_rect.width, |pw| pw.max(0.0));
        let mut h = (l.height.is_percent() || l.height.is_container_relative())
            .then(|| resolve_len(l.height, vp_h))
            .flatten()
            .map_or(base_rect.height, |ph| ph.max(0.0));
        if has_explicit_inset {
            if let (Some(lv), Some(rv)) = (inset_left, inset_right)
                && l.width.is_auto()
            {
                w = (vp_w - lv - rv).max(0.0);
            }
            if let (Some(tv), Some(bv)) = (inset_top, inset_bottom)
                && l.height.is_auto()
            {
                h = (vp_h - tv - bv).max(0.0);
            }
        }
        if let Some(min_w) = resolve_len(l.min_width, vp_w) {
            w = w.max(min_w.max(0.0));
        }
        if let Some(max_w) = resolve_len(l.max_width, vp_w) {
            w = w.min(max_w.max(0.0));
        }
        if let Some(min_h) = resolve_len(l.min_height, vp_h) {
            h = h.max(min_h.max(0.0));
        }
        if let Some(max_h) = resolve_len(l.max_height, vp_h) {
            h = h.min(max_h.max(0.0));
        }
        if opts.contains(OverlayFlags::AUTO_SIZE)
            || opts.contains(OverlayFlags::SHIFT)
            || (is_modal && !has_explicit_inset)
        {
            w = w.min((vp_w - 2.0 * pad).max(0.0));
            h = h.min((vp_h - 2.0 * pad).max(0.0));
        }
        let (mut ox, mut oy) = if has_explicit_inset {
            let x = if let Some(lv) = inset_left {
                lv
            } else if let Some(rv) = inset_right {
                vp_w - rv - w
            } else {
                base_rect.x
            };
            let y = if let Some(tv) = inset_top {
                tv
            } else if let Some(bv) = inset_bottom {
                vp_h - bv - h
            } else {
                base_rect.y
            };
            (x, y)
        } else if is_modal {
            (((vp_w - w) * 0.5).max(pad), ((vp_h - h) * 0.5).max(pad))
        } else {
            (base_rect.x, base_rect.y)
        };
        if opts.contains(OverlayFlags::SHIFT) {
            let max_x = (vp_w - pad - w).max(pad);
            let max_y = (vp_h - pad - h).max(pad);
            ox = ox.clamp(pad, max_x);
            oy = oy.clamp(pad, max_y);
        }
        ResolvedOverlay {
            node: id,
            origin_x: ox,
            origin_y: oy,
            width: w,
            height: h,
            placement: ov.placement(),
            layer,
            presentation,
            is_modal,
            has_backdrop_scrim,
            light_dismiss,
            close_on_escape,
            backdrop_color,
            anchor: anchor.unwrap_or(NodeId::NULL),
            fallback: ResolvedAnchorFallback::new(
                AnchorFallbackKind::None,
                Some(ov.placement().side()),
            ),
        }
    }
}
