//! Scroll offset reconciliation across layout commits: removed/detached scroll pruning,
//! exact `Scroll::requested_scroll_seq` transitions, Layer-1 scroll anchor compensation, and
//! stale-snap suppression.

use nativeview_engine::semantics::SemanticStyleOracle;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::Scroll;

use crate::{LayoutRect, StoreLayoutEngine};

use super::super::LaidOutScene;
use super::{EMPTY_SEQ_SLOT, HeldRequest, ScrollReconcileEntry};

impl<L: StoreLayoutEngine> LaidOutScene<L> {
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
                // It does not scroll any more, so it is at its start.
                if self.scroll.offsets.remove(&id).is_some_and(|at| at != (0.0, 0.0)) && store.is_live(id) {
                    self.scroll.tell(id);
                }
                self.scroll.remove_snapped(id);
                self.scroll_physics.cancel_node(id);
                if let Some(slot) = self.scroll.last_requested_seq.get_mut(id.index())
                    && slot.node == id
                {
                    *slot = EMPTY_SEQ_SLOT;
                }
            }
            self.scroll.step_visual_scratch = drop_ids;
        }
        self.scroll.held.retain(|h| store.is_live(h.node));
        self.scroll.untold.retain(|&id| store.is_live(id));
        self.scroll_physics.prune_missing(store);
        self.scroll
            .step_snapped_scratch
            .retain(|&id| store.is_live(id) && store.has::<Scroll>(id));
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
            if entry.is_hidden {
                self.scroll.remove_snapped(entry.id);
                self.scroll_physics.cancel_node(entry.id);
                continue;
            }
            self.scroll.set_last_requested_seq(entry.id, entry.seq);
            if entry.explicit_seek || !self.scroll.held.is_empty() {
                self.scroll.held.retain(|h| h.node != entry.id);
            }
            if entry.held {
                let reached = (entry.x, entry.y);
                self.scroll.held.push(HeldRequest { node: entry.id, seq: entry.seq, reached });
            }
            let spacer = store
                .try_row::<Scroll>(entry.id)
                .and_then(|s| s.virtual_top_spacer())
                .filter(|v| v.is_finite() && *v > 0.0)
                .unwrap_or(0.0);
            self.scroll.set_last_top_spacer(entry.id, spacer);
            if entry.x != 0.0 || entry.y != 0.0 || self.scroll.contains(entry.id) {
                self.scroll.set_raw(entry.id, entry.x, entry.y);
            }
            if entry.explicit_seek {
                self.scroll.remove_snapped(entry.id);
            }
            let is_rtl = self.style_cascade().is_rtl(store, entry.id);
            self.scroll_physics.reconcile_node_with_rtl(
                entry.id,
                (entry.x, entry.y),
                (entry.max_x, entry.max_y),
                (entry.anchor_dx, entry.anchor_dy),
                entry.explicit_seek,
                is_rtl,
            );
            if entry.changed {
                self.scroll.changed_scratch.push(entry.id);
            }
            if entry.is_refused || (entry.changed && !entry.is_where_asked) {
                self.scroll.tell(entry.id);
            } else if !(entry.is_where_asked && self.scroll.answer(entry.id, (entry.x, entry.y))) && entry.changed {
                self.scroll.untold.retain(|&id| id != entry.id);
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
        let (prev_x, prev_y) = self.scroll.get(id);
        // Browsers keep the place of what is hidden, too. Its size would say that there is nowhere to go.
        if self.is_hidden_at(store, id, Some(rect)) {
            out.push(ScrollReconcileEntry {
                id,
                x: prev_x,
                y: prev_y,
                max_x: 0.0,
                max_y: 0.0,
                anchor_dx: 0.0,
                anchor_dy: 0.0,
                seq: 0,
                explicit_seek: false,
                is_where_asked: false,
                is_refused: false,
                held: false,
                changed: false,
                is_hidden: true,
            });
            return;
        }
        let (cw, ch) = self
            .scroll_content_size(store, id)
            .unwrap_or((rect.width, rect.height));
        let max_x = if allow_x { (cw - rect.width).max(0.0) } else { 0.0 };
        let max_y = if allow_y { (ch - rect.height).max(0.0) } else { 0.0 };

        let (mut sx, mut sy) = (prev_x, prev_y);
        let seq = scroll.as_ref().map_or(0, |s| s.requested_scroll_seq());
        let prev_seq = self.scroll.last_requested_seq(id);
        // Content that a held request waits for may have grown: ask again.
        let is_to_hold = scroll.as_ref().is_some_and(|s| s.requested_scroll_held_seq() == seq);
        let follows = is_to_hold
            && self.scroll.held.iter().any(|h| h.node == id && h.seq == seq && h.reached == (prev_x, prev_y));
        let is_new = seq != 0 && seq != prev_seq;
        let explicit_seek = is_new || (seq != 0 && follows);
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

        let is_rtl = self.style_cascade().is_rtl(store, id);
        let (lo_x, hi_x) = if is_rtl { (-max_x, 0.0) } else { (0.0, max_x) };
        let nx = sx.clamp(lo_x, hi_x);
        let ny = sy.clamp(0.0, max_y);
        // Content grows at its end. What lies before its start is never there.
        let is_beyond = |wanted: f32, end: f32| wanted > end + 0.5;
        let held = explicit_seek
            && is_to_hold
            && ((allow_x && is_beyond(if is_rtl { -sx } else { sx }, max_x)) || (allow_y && is_beyond(sy, max_y)));
        let (ox, oy) = self.scroll_physics.overscroll(id);
        let had_overscroll = ox.abs() > 1e-4 || oy.abs() > 1e-4;
        let changed = (nx - prev_x).abs() > 1e-4
            || (ny - prev_y).abs() > 1e-4
            || (explicit_seek && had_overscroll);
        let is_there = (nx - sx).abs() <= 1e-4 && (ny - sy).abs() <= 1e-4;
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
            // One that is held gets there some time later. Whoever asks for that hears how far it got, and when it is there.
            is_where_asked: is_new && is_there && !is_to_hold,
            is_refused: is_new && !is_there && !held,
            held,
            changed,
            is_hidden: false,
        });
    }

    /// Whether `id` has no place on the screen because it, or something around it, has `display: none`.
    pub fn is_hidden(&self, store: &NodeStore, id: NodeId) -> bool {
        self.is_hidden_at(store, id, self.layout.layout_of(id))
    }

    fn is_hidden_at(&self, store: &NodeStore, id: NodeId, rect: Option<LayoutRect>) -> bool {
        // What is hidden has no size, so most calls end here.
        rect.is_none_or(|rect| rect.width <= 0.0 && rect.height <= 0.0)
            && self.style_cascade().is_subtree_display_none(store, id)
    }
}
