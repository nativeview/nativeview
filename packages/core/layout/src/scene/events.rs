//! Per-node `LayoutEvent::Layout` and size-only `LayoutEvent::Resize` emission on [`LaidOutScene`].
//!
//! Backed by `nativeview_store::SurfaceEventTracker` for O(1) zero-listener early exit (skipping
//! tree walks even on `changed_rects() == None` fallback engines) and a dense per-`NodeId::index()`
//! scratch cache of last-emitted `(width, height)` so `LayoutEvent::Resize` suppresses pure
//! `(x, y)` translation shifts and sub-pixel jitter with zero steady-state allocations.

use nativeview_abi::{EventBatchBuf, EventSet, LayoutEvent, LayoutEventInput, NodeId, SurfaceId, TimestampUs};
use nativeview_engine::LayoutRect;
use nativeview_store::{ChangeSet, NodeStore, NvTable};
use nativeview_tables::tables::Layout as NvLayout;

use crate::StoreLayoutEngine;

use super::LaidOutScene;

/// Sub-pixel hysteresis threshold in CSS/logical pixels shared with Web `ResizeObserver`:
/// subsequent `LayoutEvent::Resize` observations with `|new_w - old_w| < 0.25 && |new_h - old_h| < 0.25`
/// are suppressed. The initial measurement for a newly subscribed node always emits.
pub const LAYOUT_HYSTERESIS_PX: f32 = 0.25;

/// Per-`NodeId::index()` `LayoutEvent::Resize` baseline and latest emitted size, keyed by
/// `layout_commit_epoch` so repeated listener scans within the same commit (e.g.
/// `HeadlessBackend::commit_with` followed by `scene.push_changed_layout_events`) stay idempotent.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ResizeTrackSlot {
    prev_w: f32,
    prev_h: f32,
    cur_w: f32,
    cur_h: f32,
    epoch: u64,
}

impl ResizeTrackSlot {
    pub(crate) const UNEMITTED: Self = Self {
        prev_w: f32::NAN,
        prev_h: f32::NAN,
        cur_w: f32::NAN,
        cur_h: f32::NAN,
        epoch: 0,
    };
}

#[inline]
fn layout_listener_set(store: &NodeStore, id: NodeId) -> EventSet<LayoutEvent> {
    EventSet::<LayoutEvent>::from_raw(store.node_events_mask(NvLayout::slot(), id))
}

#[inline]
fn check_resize_changed(
    last_resize_sizes: &mut Vec<ResizeTrackSlot>,
    cap: usize,
    commit_epoch: u64,
    id: NodeId,
    r: LayoutRect,
) -> bool {
    if !r.width.is_finite() || !r.height.is_finite() {
        return false;
    }
    let w = r.width.max(0.0);
    let h = r.height.max(0.0);
    let idx = id.index();
    let mut slot = last_resize_sizes
        .get(idx)
        .copied()
        .unwrap_or(ResizeTrackSlot::UNEMITTED);
    let (base_w, base_h) = if slot.epoch == commit_epoch {
        (slot.prev_w, slot.prev_h)
    } else {
        (slot.cur_w, slot.cur_h)
    };
    let changed = base_w.is_nan()
        || (w - base_w).abs() >= LAYOUT_HYSTERESIS_PX
        || (h - base_h).abs() >= LAYOUT_HYSTERESIS_PX;
    if changed {
        if last_resize_sizes.len() <= idx {
            last_resize_sizes.resize(cap.max(idx + 1), ResizeTrackSlot::UNEMITTED);
        }
        if slot.epoch != commit_epoch {
            slot.prev_w = slot.cur_w;
            slot.prev_h = slot.cur_h;
            slot.epoch = commit_epoch;
        }
        slot.cur_w = w;
        slot.cur_h = h;
        last_resize_sizes[idx] = slot;
    }
    changed
}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Incrementally syncs `NvLayout` event listener counts and invalidates cached `Resize`
    /// sizes on node removal, `Layout` table detach, or `LayoutEvent::Resize` attach/detach.
    pub(crate) fn sync_layout_listeners(&mut self, store: &NodeStore, changes: &ChangeSet) {
        let resize_bit = 1u32 << LayoutEvent::Resize.event_id().raw();
        let last_sizes = &mut self.last_resize_sizes;
        if !last_sizes.is_empty() {
            for &id in &changes.removed {
                let idx = id.index();
                if idx < last_sizes.len() {
                    last_sizes[idx] = ResizeTrackSlot::UNEMITTED;
                }
            }
        }
        self.layout_listeners
            .sync_table::<NvLayout>(store, changes, |id, old_mask, new_mask| {
                if ((old_mask ^ new_mask) & resize_bit) != 0 {
                    let idx = id.index();
                    if idx < last_sizes.len() {
                        last_sizes[idx] = ResizeTrackSlot::UNEMITTED;
                    }
                }
            });
    }

    /// Visits every live node carrying a `LayoutEvent::Layout` or `LayoutEvent::Resize` listener
    /// whose geometry changed during the latest layout pass (or whose [`NvLayout`] row changed in
    /// `changes`).
    ///
    /// Returns `0` in O(1) with zero tree walks when no live node subscribes to either event.
    /// `LayoutEvent::Resize` is included in the emitted [`EventSet`] only when `(width, height)`
    /// changed by at least [`LAYOUT_HYSTERESIS_PX`] (or on initial emit after subscribing),
    /// suppressing pure `(x, y)` translation shifts. Deduplicated in O(1) via generation-stamped
    /// marks and reusing internal scratch buffers (0 steady-state allocs).
    pub fn for_each_changed_layout_listener(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        mut f: impl FnMut(NodeId, LayoutRect, EventSet<LayoutEvent>),
    ) -> usize {
        if !self.layout_listeners.has_active_of::<NvLayout>(LayoutEvent::Layout)
            && !self.layout_listeners.has_active_of::<NvLayout>(LayoutEvent::Resize)
        {
            return 0;
        }
        let layout_changes = changes.table(NvLayout::slot());
        if !self.last_layout_ran && layout_changes.is_none() {
            return 0;
        }
        let cap = store.capacity();
        let commit_epoch = self.layout_commit_epoch;
        let mut emitted = 0usize;

        #[inline]
        fn emit_candidate(
            store: &NodeStore,
            layout_rect: Option<LayoutRect>,
            last_resize_sizes: &mut Vec<ResizeTrackSlot>,
            cap: usize,
            commit_epoch: u64,
            id: NodeId,
            f: &mut impl FnMut(NodeId, LayoutRect, EventSet<LayoutEvent>),
        ) -> usize {
            let listeners = layout_listener_set(store, id);
            if listeners.is_empty() {
                return 0;
            }
            let Some(r) = layout_rect else {
                return 0;
            };
            let mut emit = EventSet::<LayoutEvent>::EMPTY;
            if listeners.contains(LayoutEvent::Layout) {
                emit |= LayoutEvent::Layout;
            }
            if listeners.contains(LayoutEvent::Resize)
                && check_resize_changed(last_resize_sizes, cap, commit_epoch, id, r)
            {
                emit |= LayoutEvent::Resize;
            }
            if emit.is_empty() {
                return 0;
            }
            f(id, r, emit);
            emit.len() as usize
        }

        if self.last_layout_ran {
            let rects_opt: Option<&[NodeId]> = match self.commit_changed_override {
                None => self.layout.changed_rects(),
                Some(true) => Some(&self.commit_changed_rects),
                Some(false) => None,
            };
            match rects_opt {
                Some(rects) => {
                    if let Some(td) = layout_changes {
                        self.layout_emit_epoch = self.layout_emit_epoch.wrapping_add(1);
                        if self.layout_emit_epoch == 0 {
                            self.layout_emit_marks.fill(0);
                            self.layout_emit_epoch = 1;
                        }
                        let epoch = self.layout_emit_epoch;
                        let marks = &mut self.layout_emit_marks;
                        let last_sizes = &mut self.last_resize_sizes;
                        let layout = &self.layout;
                        for &id in rects.iter().chain(&td.nodes) {
                            if !store.is_live(id) || layout_listener_set(store, id).is_empty() {
                                continue;
                            }
                            let idx = id.index();
                            if marks.len() <= idx {
                                marks.resize(cap.max(idx + 1), 0);
                            }
                            if marks[idx] == epoch {
                                continue;
                            }
                            marks[idx] = epoch;
                            emitted += emit_candidate(
                                store,
                                layout.layout_of(id),
                                last_sizes,
                                cap,
                                commit_epoch,
                                id,
                                &mut f,
                            );
                        }
                    } else {
                        let last_sizes = &mut self.last_resize_sizes;
                        let layout = &self.layout;
                        for &id in rects {
                            if store.is_live(id) {
                                emitted += emit_candidate(
                                    store,
                                    layout.layout_of(id),
                                    last_sizes,
                                    cap,
                                    commit_epoch,
                                    id,
                                    &mut f,
                                );
                            }
                        }
                    }
                }
                None => {
                    if store.is_live(NodeId::ROOT) {
                        self.layout_dfs_scratch.clear();
                        self.layout_dfs_scratch.push(NodeId::ROOT);
                        while let Some(id) = self.layout_dfs_scratch.pop() {
                            if store.is_live(id) {
                                emitted += emit_candidate(
                                    store,
                                    self.layout.layout_of(id),
                                    &mut self.last_resize_sizes,
                                    cap,
                                    commit_epoch,
                                    id,
                                    &mut f,
                                );
                            }
                            for &cid in store.children(id).iter().rev() {
                                self.layout_dfs_scratch.push(cid);
                            }
                        }
                    }
                }
            }
        } else if let Some(td) = layout_changes {
            let last_sizes = &mut self.last_resize_sizes;
            let layout = &self.layout;
            for &id in &td.nodes {
                if store.is_live(id) {
                    emitted += emit_candidate(
                        store,
                        layout.layout_of(id),
                        last_sizes,
                        cap,
                        commit_epoch,
                        id,
                        &mut f,
                    );
                }
            }
        }
        emitted
    }

    /// Appends `LayoutEvent::Layout` (committed absolute pre-scroll rect) and/or size-only
    /// `LayoutEvent::Resize` (`(0.0, 0.0, width, height)`) events for subscribed nodes whose
    /// geometry changed on the latest layout pass or whose `Layout` row changed in `changes`.
    /// O(1) when zero listeners exist and zero steady-state allocations.
    pub fn push_changed_layout_events(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        surface: SurfaceId,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> usize {
        self.for_each_changed_layout_listener(store, changes, |id, r, events| {
            if events.contains(LayoutEvent::Layout) {
                out.push_layout(LayoutEventInput {
                    surface,
                    node: id,
                    timestamp,
                    x: r.x,
                    y: r.y,
                    width: r.width,
                    height: r.height,
                });
            }
            if events.contains(LayoutEvent::Resize) {
                out.push_resize(surface, id, timestamp, r.width.max(0.0), r.height.max(0.0));
            }
        })
    }
}
