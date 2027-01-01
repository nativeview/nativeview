//! Per-surface scroll offsets, content bounds, per-axis `Scroll::axes` clamping, Layer-1 scroll
//! anchoring integration, exact sequence-driven controlled scroll reconciliation, and the
//! pluggable [`ScrollPhysicsEngine`] seam.

use std::collections::HashMap;

use nativeview_store::{NodeId, NodeStore};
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
mod reconcile;
pub mod snap;

pub use maintain::{
    MaintainAnchorParams, ScrollAnchorBox, store_find_maintain_anchor,
    store_maintain_container_affected, store_resolve_maintain_list_parent,
};
pub use snap::{ResolvedSnapTarget, resolve_scene_active_snap_index, resolve_scene_axis_snap};

use super::LaidOutScene;
use anchor::CapturedScrollAnchor;
use engine::ScrollPhysicsEngine;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SeqSlot {
    pub(super) node: NodeId,
    pub(super) seq: u32,
}

pub(super) const EMPTY_SEQ_SLOT: SeqSlot = SeqSlot {
    node: NodeId::NULL,
    seq: 0,
};

/// A request that waits for its content to grow, and the offset it could be given so far. Any
/// other offset means that the user scrolled.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct HeldRequest {
    pub(super) node: NodeId,
    pub(super) seq: u32,
    pub(super) reached: (f32, f32),
}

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

/// Where `on_scroll` says that containers are. The app gets its events in a batch, and what it asks for while it handles them
/// is carried out by the next commit. So any of them can tell of a place that the container has left by then.
#[derive(Debug, Default, Clone)]
struct ToldScrolls {
    heard: Vec<(NodeId, (f32, f32))>,
    /// Containers whose next event answers a request. If nothing else is in the batch, it leads to no other answer.
    answers: Vec<NodeId>,
}

/// Per-surface scroll offset map plus generation-safe dense `requested_scroll_seq` deduplication
/// and reusable Layer-1 scroll anchor / scratch buffers (0-alloc steady state).
#[derive(Debug, Default, Clone)]
pub struct ScrollOffsets {
    pub(super) offsets: HashMap<NodeId, (f32, f32)>,
    pub(super) last_requested_seq: Vec<SeqSlot>,
    pub(super) reconcile_scratch: Vec<ScrollReconcileEntry>,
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
    /// Requests the content is still too small for (`Scroll::requested_scroll_held_seq`).
    pub(super) held: Vec<HeldRequest>,
    /// Containers that a commit left at a place that nobody asked for just then. Whoever listens to them has not heard of
    /// it yet.
    pub(super) untold: Vec<NodeId>,
    told: std::cell::RefCell<ToldScrolls>,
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
    pub(super) fn set_last_requested_seq(&mut self, id: NodeId, seq: u32) {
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

    /// Notes that a commit has left `id` at a place that whoever listens to it does not know.
    pub(crate) fn tell(&mut self, id: NodeId) {
        push_unique_node(&mut self.untold, id);
    }

    /// Notes that an event says that `id` is at `at`.
    pub(crate) fn note_told(&self, id: NodeId, at: (f32, f32)) {
        let mut told = self.told.borrow_mut();
        told.heard.retain(|heard| heard.0 != id);
        told.heard.push((id, at));
    }

    /// The container is at `at`, where the app asked for. The app knows that, unless the last event said something else.
    pub(super) fn answer(&mut self, id: NodeId, at: (f32, f32)) -> bool {
        let told = self.told.get_mut();
        let is_elsewhere = |heard: &(NodeId, (f32, f32))| {
            heard.0 == id && ((heard.1.0 - at.0).abs() > 1e-3 || (heard.1.1 - at.1).abs() > 1e-3)
        };
        let is_out_of_date = told.heard.iter().any(is_elsewhere);
        if is_out_of_date {
            push_unique_node(&mut told.answers, id);
            self.tell(id);
        }
        is_out_of_date
    }

    /// The commit that answers what the app heard is done. What it has to say itself comes next.
    pub(crate) fn begin_telling(&self) {
        self.told.borrow_mut().heard.clear();
    }

    /// Ends what [`Self::begin_telling`] began. Nothing else is in the batch if there are only as many `events` as answers.
    pub(crate) fn end_telling(&self, events: usize) {
        let ToldScrolls { heard, answers } = &mut *self.told.borrow_mut();
        if events <= answers.len() {
            heard.retain(|told| !answers.contains(&told.0));
        }
        answers.clear();
    }

    /// Forgets the request that `id` waits for content with: it was scrolled.
    pub(super) fn let_go(&mut self, id: NodeId) {
        self.held.retain(|h| h.node != id);
    }

    /// Whether `id` still waits for the content that it needs to reach a requested offset.
    pub(crate) fn is_held(&self, id: NodeId) -> bool {
        self.held.iter().any(|h| h.node == id)
    }

    /// Removes `id` from any pending undrained snap settlement queue.
    #[inline]
    pub(crate) fn remove_snapped(&mut self, id: NodeId) {
        self.step_snapped_scratch.retain(|&n| n != id);
    }

    /// Removes any tracked scroll offset, pending snap, and sequence state for `id`.
    #[inline]
    pub fn remove(&mut self, id: NodeId) {
        self.offsets.remove(&id);
        self.let_go(id);
        self.untold.retain(|&n| n != id);
        self.remove_snapped(id);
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
        self.held.clear();
        self.untold.clear();
        *self.told.get_mut() = ToldScrolls::default();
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
pub(super) struct ScrollReconcileEntry {
    pub(super) id: NodeId,
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) max_x: f32,
    pub(super) max_y: f32,
    pub(super) anchor_dx: f32,
    pub(super) anchor_dy: f32,
    pub(super) seq: u32,
    pub(super) explicit_seek: bool,
    /// Whoever asked for this place just now knows that it is there.
    pub(super) is_where_asked: bool,
    /// The container cannot go where it was asked to just now, and waits for nothing. Whoever asked does not know that.
    pub(super) is_refused: bool,
    /// The request was not reached and is kept.
    pub(super) held: bool,
    pub(super) changed: bool,
    /// It has no box, as in a page that is hidden. It stays where it was scrolled to, and a request waits.
    pub(super) is_hidden: bool,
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

    /// Replaces this surface's active [`ScrollPhysicsEngine`], clearing any pending undrained
    /// snap settlements from the previous engine.
    #[inline]
    pub fn set_scroll_physics(&mut self, engine: Box<dyn ScrollPhysicsEngine>) {
        self.scroll_physics = engine;
        self.scroll.step_snapped_scratch.clear();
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
        self.scroll.remove_snapped(node_id);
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
        self.set_scroll_offset_clamped_max(store, node_id, x, y, max_x, max_y)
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
        self.set_scroll_offset_clamped_max(store, node_id, x, y, max_x, max_y)
    }

    /// What [is hidden](Self::is_hidden) stays where it is, as in a browser.
    #[inline]
    fn set_scroll_offset_clamped_max(
        &mut self,
        store: &NodeStore,
        node_id: NodeId,
        x: f32,
        y: f32,
        max_x: f32,
        max_y: f32,
    ) -> (f32, f32, bool) {
        if self.is_hidden(store, node_id) {
            let (x, y) = self.scroll.get(node_id);
            return (x, y, false);
        }
        let is_rtl = self.style_cascade().is_rtl(store, node_id);
        let (lo_x, hi_x) = if is_rtl { (-max_x, 0.0) } else { (0.0, max_x) };
        let clamped_x = if x.is_finite() { x.clamp(lo_x, hi_x) } else { 0.0 };
        let clamped_y = if y.is_finite() { y.clamp(0.0, max_y) } else { 0.0 };
        let had_overscroll = self.cancel_scroll_physics(node_id);
        let prev = self.scroll.get(node_id);
        self.scroll.set_raw(node_id, clamped_x, clamped_y);
        let changed = had_overscroll
            || (prev.0 - clamped_x).abs() > 1e-4
            || (prev.1 - clamped_y).abs() > 1e-4;
        if changed {
            self.scroll.let_go(node_id);
        }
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

    /// Resolves the item-level scroll-snap target for `node_id` along `axis` using the current
    /// laid-out box geometry (zero heap allocations).
    pub fn resolve_scroll_snap(
        &self,
        store: &NodeStore,
        node_id: NodeId,
        axis: engine::ScrollAxis,
        current_offset: f32,
        projected_offset: f32,
        velocity: f32,
    ) -> Option<ResolvedSnapTarget> {
        let (_, _, max_x, max_y) = self.scroll_bounds(store, node_id)?;
        let cascade = self.style_cascade();
        let is_rtl = cascade.is_rtl(store, node_id);
        let max_scroll = match axis {
            engine::ScrollAxis::X => max_x,
            engine::ScrollAxis::Y => max_y,
        };
        resolve_scene_axis_snap(
            store,
            |n| self.layout.layout_of(n),
            cascade,
            is_rtl,
            node_id,
            axis,
            current_offset,
            projected_offset,
            velocity,
            max_scroll,
        )
    }

    /// Resolves the 0-based active snapped child item index at `node_id`'s current scroll offset.
    pub fn active_scroll_snap_index(&self, store: &NodeStore, node_id: NodeId) -> Option<u32> {
        let (_, _, max_x, max_y) = self.scroll_bounds(store, node_id)?;
        let (ox, oy) = self.scroll.get(node_id);
        let cascade = self.style_cascade();
        let is_rtl = cascade.is_rtl(store, node_id);
        resolve_scene_active_snap_index(
            store,
            |n| self.layout.layout_of(n),
            cascade,
            is_rtl,
            node_id,
            ox,
            oy,
            max_x,
            max_y,
        )
    }
}
