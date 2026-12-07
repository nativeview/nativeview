//! Per-surface scroll offsets, content bounds, per-axis `Scroll::axes` clamping, Layer-1 scroll
//! anchoring integration, exact sequence-driven controlled scroll reconciliation, and the
//! pluggable [`ScrollPhysicsEngine`] seam.

use std::collections::HashMap;

use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::Scroll;

use crate::StoreLayoutEngine;

mod anchor;
pub(crate) mod bounds_cache;
mod chain;
pub use extent::{AxisAnchorTarget, axis_anchor_is_partial, compute_axis_anchor_target};
pub use chain::push_unique_node;
pub(crate) mod engine;
pub(crate) mod extent;
mod into_view;
mod maintain;

pub use maintain::{
    store_find_maintain_anchor, store_is_rtl, store_maintain_container_affected,
    store_resolve_maintain_list_parent,
};

use super::LaidOutScene;
use anchor::CapturedScrollAnchor;
use engine::ScrollPhysicsEngine;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SeqSlot {
    node: NodeId,
    seq: u32,
}

const EMPTY_SEQ_SLOT: SeqSlot = SeqSlot {
    node: NodeId::NULL,
    seq: 0,
};

/// Summary outcome of [`LaidOutScene::apply_scroll_chain`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScrollChainOutcome {
    /// `true` if any container in the scroll chain consumed horizontal delta.
    pub consumed_x: bool,
    /// `true` if any container in the scroll chain consumed vertical delta.
    pub consumed_y: bool,
    /// `true` if any container's visual offset or overscroll changed.
    pub any_visual_changed: bool,
    /// `true` if any container's clamped scroll offset changed.
    pub any_clamped_changed: bool,
    /// `true` if the installed scroll physics engine still has active animations.
    pub active_physics: bool,
}

/// Per-surface scroll offset map plus generation-safe dense `requested_scroll_seq` deduplication
/// and reusable Layer-1 scroll anchor / scratch buffers (0-alloc steady state).
#[derive(Debug, Default, Clone)]
pub struct ScrollOffsets {
    offsets: HashMap<NodeId, (f32, f32)>,
    last_requested_seq: Vec<SeqSlot>,
    reconcile_scratch: Vec<ScrollReconcileEntry>,
    pub(crate) changed_scratch: Vec<NodeId>,
    /// `changed_scratch` of a commit's first scroll pass, unioned back after its second pass.
    pub(crate) commit_changed: Vec<NodeId>,
    pub(crate) captured_anchors: Vec<CapturedScrollAnchor>,
    pub(crate) maintain_nodes: Vec<NodeId>,
    pub(crate) last_top_spacers: Vec<(NodeId, f32)>,
    pub(crate) maintain_nodes_dirty: bool,
    pub(crate) chain_changed_scratch: Vec<NodeId>,
    pub(crate) chain_clamped_scratch: Vec<NodeId>,
    pub(crate) step_visual_scratch: Vec<NodeId>,
    pub(crate) step_clamped_scratch: Vec<NodeId>,
    pub(crate) step_snapped_scratch: Vec<NodeId>,
    /// Set whenever an offset moves; consumed by the next overlay reconcile, so anchored
    /// top-layer geometry follows scrolling exactly once per frame.
    moved: bool,
}

impl ScrollOffsets {
    /// Returns and clears whether any offset moved since the last call.
    #[inline]
    pub(crate) fn take_moved(&mut self) -> bool {
        core::mem::take(&mut self.moved)
    }

    /// Returns the stored clamped scroll offset `(x, y)` for `id` (`(0.0, 0.0)` if untracked).
    #[inline]
    pub fn get(&self, id: NodeId) -> (f32, f32) {
        self.offsets.get(&id).copied().unwrap_or((0.0, 0.0))
    }

    /// Every tracked `(node, (x, y))` offset, in unspecified order.
    #[inline]
    pub fn iter(&self) -> impl Iterator<Item = (NodeId, (f32, f32))> + '_ {
        self.offsets.iter().map(|(&id, &xy)| (id, xy))
    }

    /// Returns `true` if `id` currently has a tracked scroll offset entry.
    #[inline]
    pub fn contains(&self, id: NodeId) -> bool {
        self.offsets.contains_key(&id)
    }

    #[inline]
    pub(crate) fn offsets_is_empty(&self) -> bool {
        self.offsets.is_empty()
    }

    /// Returns the last applied `Scroll::requested_scroll_seq` for `id` (`0` if none).
    #[inline]
    pub fn last_requested_seq(&self, id: NodeId) -> u32 {
        self.last_requested_seq
            .get(id.index())
            .copied()
            .filter(|slot| slot.node == id)
            .map_or(0, |slot| slot.seq)
    }

    #[inline]
    fn set_last_requested_seq(&mut self, id: NodeId, seq: u32) {
        let idx = id.index();
        if seq == 0 {
            if let Some(slot) = self.last_requested_seq.get_mut(idx)
                && slot.node == id
            {
                *slot = EMPTY_SEQ_SLOT;
            }
            return;
        }
        if idx >= self.last_requested_seq.len() {
            self.last_requested_seq.resize(idx + 1, EMPTY_SEQ_SLOT);
        }
        self.last_requested_seq[idx] = SeqSlot { node: id, seq };
    }

    /// Nodes whose effective scroll offset changed during the most recent reconciliation pass.
    #[inline]
    pub fn last_changed(&self) -> &[NodeId] {
        &self.changed_scratch
    }

    /// Directly sets the raw scroll offset `(x, y)` for `id`, marking scroll state as moved if changed.
    #[inline]
    pub fn set_raw(&mut self, id: NodeId, x: f32, y: f32) {
        if self.offsets.insert(id, (x, y)) != Some((x, y)) {
            self.moved = true;
        }
    }

    /// Removes any tracked scroll offset and sequence state for `id`.
    #[inline]
    pub fn remove(&mut self, id: NodeId) {
        self.offsets.remove(&id);
        self.remove_maintain_node(id);
        if let Some(slot) = self.last_requested_seq.get_mut(id.index())
            && slot.node == id
        {
            *slot = EMPTY_SEQ_SLOT;
        }
    }

    /// Clears all tracked scroll offsets, sequence numbers, and reusable scratch buffers.
    #[inline]
    pub fn clear(&mut self) {
        self.offsets.clear();
        self.last_requested_seq.fill(EMPTY_SEQ_SLOT);
        self.reconcile_scratch.clear();
        self.changed_scratch.clear();
        self.captured_anchors.clear();
        self.maintain_nodes.clear();
        self.last_top_spacers.clear();
        self.maintain_nodes_dirty = true;
        self.chain_changed_scratch.clear();
        self.chain_clamped_scratch.clear();
        self.step_visual_scratch.clear();
        self.step_clamped_scratch.clear();
        self.step_snapped_scratch.clear();
    }

    /// Clamped visual child shift for `id`, subtracting any virtualized `Scroll::virtual_top_spacer`.
    /// Pure clamped (zero synthetic overscroll) so OS-native scroll hosts never receive rubber-band
    /// offsets through `NvScrollOffset`.
    #[inline]
    pub fn visual_shift(&self, store: &NodeStore, id: NodeId) -> (f32, f32) {
        let (sx, sy) = self.get(id);
        Self::visual_shift_with(store, id, sx, sy)
    }

    /// [`Self::visual_shift`] for an offset `(sx, sy)` already read (e.g. from [`Self::iter`]).
    #[inline]
    pub fn visual_shift_with(store: &NodeStore, id: NodeId, sx: f32, sy: f32) -> (f32, f32) {
        match store
            .try_row::<Scroll>(id)
            .and_then(|scroll| scroll.virtual_top_spacer())
            .filter(|&v| v.is_finite() && v > 0.0)
        {
            Some(top_spacer) => (sx, (sy - top_spacer).max(0.0)),
            None => (sx, sy),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct ScrollReconcileEntry {
    id: NodeId,
    x: f32,
    y: f32,
    max_x: f32,
    max_y: f32,
    anchor_dx: f32,
    anchor_dy: f32,
    seq: u32,
    explicit_seek: bool,
    changed: bool,
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Returns a shared reference to the scene's [`ScrollOffsets`] state.
    #[inline]
    pub fn scroll_offsets(&self) -> &ScrollOffsets {
        &self.scroll
    }

    /// Nodes whose scroll offsets changed during the most recent commit reconciliation pass.
    #[inline]
    pub fn last_reconciled_scroll_nodes(&self) -> &[NodeId] {
        self.scroll.last_changed()
    }

    /// Nodes whose visual scroll or overscroll changed during the most recent scroll chain call.
    #[inline]
    pub fn last_scroll_chain_changed(&self) -> &[NodeId] {
        &self.scroll.chain_changed_scratch
    }

    /// Nodes whose clamped scroll offset changed during the most recent scroll chain call.
    #[inline]
    pub fn last_scroll_chain_clamped_changed(&self) -> &[NodeId] {
        &self.scroll.chain_clamped_scratch
    }

    /// Nodes whose visual scroll or overscroll changed during the most recent physics step.
    #[inline]
    pub fn last_physics_visual_changed(&self) -> &[NodeId] {
        &self.scroll.step_visual_scratch
    }

    /// Nodes whose clamped scroll offset changed during the most recent physics step.
    #[inline]
    pub fn last_physics_clamped_changed(&self) -> &[NodeId] {
        &self.scroll.step_clamped_scratch
    }

    /// Sets the raw scroll offset `(dx, dy)` for container `id` without clamping.
    #[inline]
    pub fn set_scroll_offset_raw(&mut self, id: NodeId, dx: f32, dy: f32) {
        self.scroll.set_raw(id, dx, dy);
    }

    /// Returns the clamped scroll offset `(x, y)` for container `id`.
    #[inline]
    pub fn scroll_offset(&self, id: NodeId) -> (f32, f32) {
        self.scroll.get(id)
    }

    /// Returns the active rubber-band overscroll `(ox, oy)` for container `id`.
    #[inline]
    pub fn scroll_overscroll(&self, id: NodeId) -> (f32, f32) {
        self.scroll_physics.overscroll(id)
    }

    /// Clamped visual scroll shift (without synthetic overscroll).
    #[inline]
    pub fn visual_scroll_shift(&self, store: &NodeStore, id: NodeId) -> (f32, f32) {
        self.scroll.visual_shift(store, id)
    }

    /// Compositor scroll shift including active rubber-band `(overscroll_x, overscroll_y)` for
    /// custom-drawn surfaces (`SkiaBackend`), hit-testing, and sticky header tracking.
    #[inline]
    pub fn compositor_scroll_shift(&self, store: &NodeStore, id: NodeId) -> (f32, f32) {
        let (vx, vy) = self.scroll.visual_shift(store, id);
        let (ox, oy) = self.scroll_physics.overscroll(id);
        (vx + ox, vy + oy)
    }

    /// Raw scroll offset plus active rubber-band overscroll (used by sticky positioning).
    #[inline]
    pub(crate) fn compositor_scroll_offset(&self, id: NodeId) -> (f32, f32) {
        let (sx, sy) = self.scroll.get(id);
        let (ox, oy) = self.scroll_physics.overscroll(id);
        (sx + ox, sy + oy)
    }

    /// Replaces this surface's active [`ScrollPhysicsEngine`].
    #[inline]
    pub fn set_scroll_physics(&mut self, engine: Box<dyn ScrollPhysicsEngine>) {
        self.scroll_physics = engine;
    }

    /// Returns a shared reference to the installed [`ScrollPhysicsEngine`].
    #[inline]
    pub fn scroll_physics(&self) -> &dyn ScrollPhysicsEngine {
        self.scroll_physics.as_ref()
    }

    /// Returns a mutable reference to the installed [`ScrollPhysicsEngine`].
    #[inline]
    pub fn scroll_physics_mut(&mut self) -> &mut dyn ScrollPhysicsEngine {
        self.scroll_physics.as_mut()
    }

    /// Logical pixels per discrete mouse-wheel line detent reported by the installed engine.
    #[inline]
    pub fn scroll_px_per_line(&self) -> f32 {
        self.scroll_physics.px_per_line()
    }

    /// Updates the reduced-motion preference on the installed [`ScrollPhysicsEngine`].
    /// Returns `true` if any active smooth-wheel animations snapped immediately to their target.
    pub fn set_scroll_reduced_motion(&mut self, reduced: bool) -> bool {
        self.scroll.step_visual_scratch.clear();
        self.scroll.step_clamped_scratch.clear();
        self.scroll.step_snapped_scratch.clear();
        let mut out_visual = std::mem::take(&mut self.scroll.step_visual_scratch);
        let mut out_clamped = std::mem::take(&mut self.scroll.step_clamped_scratch);
        let snapped = self.scroll_physics.set_reduced_motion(
            reduced, &mut self.scroll, &mut out_visual, &mut out_clamped,
        );
        self.scroll.step_visual_scratch = out_visual;
        self.scroll.step_clamped_scratch = out_clamped;
        self.scroll_physics.take_snapped_nodes(&mut self.scroll.step_snapped_scratch);
        snapped
    }

    /// Enables or disables synthetic momentum fling on phased touch/trackpad releases.
    #[inline]
    pub fn set_scroll_synthetic_momentum(&mut self, enabled: bool) {
        self.scroll_physics.set_synthetic_momentum(enabled);
    }

    /// Returns `true` if any scroll container currently has an active physics animation.
    #[inline]
    pub fn has_active_scroll_physics(&self) -> bool {
        self.scroll_physics.has_active()
    }

    /// Computes the scrollable content extent `(width, height)` inside container `node_id`.
    /// Implementation lives in [`bounds_cache`].
    #[inline]
    pub fn scroll_content_size(&self, store: &NodeStore, node_id: NodeId) -> Option<(f32, f32)> {
        self.scroll_content_size_cached(store, node_id)
    }

    #[inline]
    pub(crate) fn scroll_bounds(
        &self,
        store: &NodeStore,
        id: NodeId,
    ) -> Option<(f32, f32, f32, f32)> {
        let rect = self.layout.layout_of(id)?;
        let (cw, ch) = self
            .scroll_content_size(store, id)
            .unwrap_or((rect.width, rect.height));
        let (allow_x, allow_y) = self.scroll_axes_allow(store, id);
        let max_x = if allow_x { (cw - rect.width).max(0.0) } else { 0.0 };
        let max_y = if allow_y { (ch - rect.height).max(0.0) } else { 0.0 };
        Some((rect.width.max(1.0), rect.height.max(1.0), max_x, max_y))
    }

    /// Cancels any active scroll physics/overscroll on `node_id`. Returns `true` if the node had
    /// non-zero rubber-band overscroll so callers can clear visual overscroll state immediately.
    #[inline]
    pub fn cancel_scroll_physics(&mut self, node_id: NodeId) -> bool {
        let (ox, oy) = self.scroll_physics.overscroll(node_id);
        self.scroll_physics.cancel_node(node_id);
        ox.abs() > 1e-4 || oy.abs() > 1e-4
    }

    /// Sets `node_id`'s scroll offset clamped to `[0..=content - viewport]` per `Scroll::axes`,
    /// cancelling any active scroll physics on `node_id`. Returns `(clamped_x, clamped_y, changed)`.
    pub fn set_scroll_offset_clamped(
        &mut self,
        store: &NodeStore,
        node_id: NodeId,
        x: f32,
        y: f32,
    ) -> (f32, f32, bool) {
        let Some((_, _, max_x, max_y)) = self.scroll_bounds(store, node_id) else {
            return (0.0, 0.0, false);
        };
        let is_rtl = self.style_cascade().is_rtl(store, node_id);
        self.set_scroll_offset_clamped_max(node_id, x, y, max_x, max_y, is_rtl)
    }

    /// [`Self::set_scroll_offset_clamped`] using pre-cached `(viewport_w, viewport_h, content_w,
    /// content_h)` bounds so retained hosts avoid recomputing content extents on 120 Hz scrolls.
    #[allow(clippy::too_many_arguments)]
    pub fn set_scroll_offset_clamped_with_bounds(
        &mut self,
        store: &NodeStore,
        node_id: NodeId,
        x: f32,
        y: f32,
        vw: f32,
        vh: f32,
        cw: f32,
        ch: f32,
    ) -> (f32, f32, bool) {
        let (allow_x, allow_y) = self.scroll_axes_allow(store, node_id);
        let max_x = if allow_x { (cw - vw).max(0.0) } else { 0.0 };
        let max_y = if allow_y { (ch - vh).max(0.0) } else { 0.0 };
        let is_rtl = self.style_cascade().is_rtl(store, node_id);
        self.set_scroll_offset_clamped_max(node_id, x, y, max_x, max_y, is_rtl)
    }

    #[inline]
    fn set_scroll_offset_clamped_max(
        &mut self,
        node_id: NodeId,
        x: f32,
        y: f32,
        max_x: f32,
        max_y: f32,
        is_rtl: bool,
    ) -> (f32, f32, bool) {
        let (lo_x, hi_x) = if is_rtl { (-max_x, 0.0) } else { (0.0, max_x) };
        let clamped_x = if x.is_finite() { x.clamp(lo_x, hi_x) } else { 0.0 };
        let clamped_y = if y.is_finite() { y.clamp(0.0, max_y) } else { 0.0 };
        let had_overscroll = self.cancel_scroll_physics(node_id);
        let prev = self.scroll.get(node_id);
        self.scroll.set_raw(node_id, clamped_x, clamped_y);
        let changed = had_overscroll
            || (prev.0 - clamped_x).abs() > 1e-4
            || (prev.1 - clamped_y).abs() > 1e-4;
        (clamped_x, clamped_y, changed)
    }

    /// Applies an incremental scroll delta `(dx, dy)` clamped against content bounds & `Scroll::axes`.
    /// Returns `(clamped_x, clamped_y, changed)`.
    pub fn apply_scroll_delta(
        &mut self,
        store: &NodeStore,
        node_id: NodeId,
        dx: f32,
        dy: f32,
    ) -> (f32, f32, bool) {
        let (cur_x, cur_y) = self.scroll.get(node_id);
        let nx = cur_x + if dx.is_finite() { dx } else { 0.0 };
        let ny = cur_y + if dy.is_finite() { dy } else { 0.0 };
        self.set_scroll_offset_clamped(store, node_id, nx, ny)
    }

    /// Fast-path guard around [`Self::reconcile_scroll_offsets`]: skips all work in `O(1)` when
    /// layout did not run, no `Scroll` table row changed, and no nodes were removed.
    #[inline]
    pub(crate) fn reconcile_scroll_offsets_if_needed(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        laid_out: bool,
    ) -> &[NodeId] {
        self.scroll.changed_scratch.clear();
        if let Some(tc) = changes.table(Scroll::slot()) {
            for &id in &tc.detached {
                self.scroll.remove(id);
                self.scroll_physics.cancel_node(id);
            }
        }
        if !laid_out && changes.removed.is_empty() && changes.table(Scroll::slot()).is_none() {
            self.scroll.captured_anchors.clear();
            return &self.scroll.changed_scratch;
        }
        self.reconcile_scroll_offsets(store)
    }

    /// Prunes removed/detached scroll nodes, honors exact `Scroll::requested_scroll_seq`
    /// transitions (`seq != 0 && seq != prev_seq`), applies Layer-1 scroll anchor compensation,
    /// reconciles active physics entries across mid-fling commits, and re-clamps offsets per
    /// `Scroll::axes` in `O(scroll_containers)` time with zero steady-state allocations.
    pub fn reconcile_scroll_offsets(&mut self, store: &NodeStore) -> &[NodeId] {
        self.scroll.changed_scratch.clear();
        let mut updates = std::mem::take(&mut self.scroll.reconcile_scratch);
        updates.clear();

        if !self.scroll.offsets.is_empty() {
            let mut drop_ids = std::mem::take(&mut self.scroll.step_visual_scratch);
            drop_ids.clear();
            for &id in self.scroll.offsets.keys() {
                let (ax, ay) = if store.is_live(id) {
                    self.scroll_axes_allow(store, id)
                } else {
                    (false, false)
                };
                if !ax && !ay {
                    drop_ids.push(id);
                } else if !store.has::<Scroll>(id) {
                    self.collect_scroll_node(store, id, &mut updates);
                }
            }
            for &id in &drop_ids {
                self.scroll.offsets.remove(&id);
                self.scroll_physics.cancel_node(id);
                if let Some(slot) = self.scroll.last_requested_seq.get_mut(id.index())
                    && slot.node == id
                {
                    *slot = EMPTY_SEQ_SLOT;
                }
            }
            self.scroll.step_visual_scratch = drop_ids;
        }
        self.scroll_physics.prune_missing(store);
        self.scroll.ensure_maintain_nodes(store);
        if !self.scroll.maintain_nodes.is_empty() {
            self.scroll.prune_maintain_nodes(store);
        }

        if let Some(nativeview_store::TableStorage {
            owners, row_count, ..
        }) = store.table_storage(Scroll::slot())
            && row_count > 0
        {
            if !owners.is_empty() {
                for &id in &owners[..row_count.min(owners.len())] {
                    self.collect_scroll_node(store, id, &mut updates);
                }
            } else {
                for idx in 1..store.capacity() {
                    if let Some(id) = store.id_at(idx) {
                        self.collect_scroll_node(store, id, &mut updates);
                    }
                }
            }
        }
        for entry in updates.drain(..) {
            self.scroll.set_last_requested_seq(entry.id, entry.seq);
            let spacer = store
                .try_row::<Scroll>(entry.id)
                .and_then(|s| s.virtual_top_spacer())
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(0.0);
            self.scroll.set_last_top_spacer(entry.id, spacer);
            if entry.x != 0.0 || entry.y != 0.0 || self.scroll.contains(entry.id) {
                self.scroll.set_raw(entry.id, entry.x, entry.y);
            }
            self.scroll_physics.reconcile_node(
                entry.id,
                (entry.x, entry.y),
                (entry.max_x, entry.max_y),
                (entry.anchor_dx, entry.anchor_dy),
                entry.explicit_seek,
            );
            if entry.changed {
                self.scroll.changed_scratch.push(entry.id);
            }
        }
        self.scroll.reconcile_scratch = updates;
        self.scroll.captured_anchors.clear();
        &self.scroll.changed_scratch
    }

    fn collect_scroll_node(
        &self,
        store: &NodeStore,
        id: NodeId,
        out: &mut Vec<ScrollReconcileEntry>,
    ) {
        if !store.is_live(id) {
            return;
        }
        let scroll = store.try_row::<Scroll>(id);
        let (allow_x, allow_y) = self.scroll_axes_allow(store, id);
        if scroll.is_none() && !allow_x && !allow_y {
            return;
        }
        let Some(rect) = self.layout.layout_of(id) else {
            return;
        };
        let (cw, ch) = self
            .scroll_content_size(store, id)
            .unwrap_or((rect.width, rect.height));
        let max_x = if allow_x { (cw - rect.width).max(0.0) } else { 0.0 };
        let max_y = if allow_y { (ch - rect.height).max(0.0) } else { 0.0 };

        let (prev_x, prev_y) = self.scroll.get(id);
        let (mut sx, mut sy) = (prev_x, prev_y);
        let seq = scroll.as_ref().map_or(0, |s| s.requested_scroll_seq());
        let prev_seq = self.scroll.last_requested_seq(id);
        let explicit_seek = seq != 0 && seq != prev_seq;
        let mut anchor_dx = 0.0f32;
        let mut anchor_dy = 0.0f32;

        if explicit_seek {
            if let Some(s) = scroll.as_ref() {
                if let Some(req_x) = s.requested_scroll_x().filter(|v| v.is_finite()) {
                    sx = req_x;
                }
                if let Some(req_y) = s.requested_scroll_y().filter(|v| v.is_finite()) {
                    sy = req_y;
                }
            }
        } else if !self.scroll.captured_anchors.is_empty() {
            let adj = self.scroll_anchor_adjustment(store, id, rect, allow_x, allow_y);
            if adj.snap_to_start_x {
                anchor_dx = -sx;
                sx = 0.0;
            } else if adj.dx != 0.0 {
                sx += adj.dx;
                anchor_dx = adj.dx;
            }
            if adj.snap_to_start_y {
                anchor_dy = -sy;
                sy = 0.0;
            } else if adj.dy != 0.0 {
                sy += adj.dy;
                anchor_dy = adj.dy;
            }
        }

        let (lo_x, hi_x) = if self.style_cascade().is_rtl(store, id) { (-max_x, 0.0) } else { (0.0, max_x) };
        let nx = sx.clamp(lo_x, hi_x);
        let ny = sy.clamp(0.0, max_y);
        let (ox, oy) = self.scroll_physics.overscroll(id);
        let had_overscroll = ox.abs() > 1e-4 || oy.abs() > 1e-4;
        let changed = (nx - prev_x).abs() > 1e-4
            || (ny - prev_y).abs() > 1e-4
            || (explicit_seek && had_overscroll);
        out.push(ScrollReconcileEntry {
            id,
            x: nx,
            y: ny,
            max_x,
            max_y,
            anchor_dx,
            anchor_dy,
            seq,
            explicit_seek,
            changed,
        });
    }
}
