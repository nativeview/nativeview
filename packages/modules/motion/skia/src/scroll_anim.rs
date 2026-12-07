//! Zero-allocation scroll-driven animation state (`ScrollAnimStore`) for [`crate::MotionDriver`],
//! reusing `nativeview_motion`'s shared evaluator with O(1) epoch-marked dirty deduplication,
//! per-layout-epoch scroller caching, single-preference evaluation, and cascaded scroll geometry.

use nativeview_abi::hash::HashSet;
use nativeview_abi::NvScrollContainer;
use nativeview_engine::LayoutRect;
use nativeview_motion::{
    evaluate_scroll_animation_channels_for_axes, Motion, MotionPreference, ScrollAnimations,
    ScrollContainerGeometry, ScrollDrivenValues, ScrollSubjectGeometry,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::snapshots::VisualSnapshot;
use nativeview_tables::tables::Transform;
use nativeview_tables::transform::Transform2D;

#[derive(Debug, Clone, Copy)]
struct ScrollerCacheEntry {
    id: NodeId,
    epoch: u64,
    geom: ScrollContainerGeometry,
}

#[derive(Debug, Clone, Copy)]
struct ScrollNodeEntry {
    id: NodeId,
    subject: Option<ScrollSubjectGeometry>,
    base_origin: (f32, f32),
    v_scroller: Option<NodeId>,
    h_scroller: Option<NodeId>,
    active: ScrollDrivenValues,
}

#[inline]
fn read_transform_origin(store: &NodeStore, id: NodeId) -> (f32, f32) {
    store
        .try_row::<Transform>(id)
        .map_or((0.5, 0.5), |t| (t.origin_x(), t.origin_y()))
}

#[inline]
fn to_subject(r: LayoutRect) -> Option<ScrollSubjectGeometry> {
    r.is_finite().then_some(ScrollSubjectGeometry {
        x: r.x,
        y: r.y,
        width: r.width.max(0.0),
        height: r.height.max(0.0),
    })
}

#[inline]
fn push_unique_epoch(
    marks: &mut Vec<u64>,
    epoch: u64,
    id: NodeId,
    out: &mut Vec<NodeId>,
) {
    let idx = id.index();
    if idx >= marks.len() {
        marks.resize(idx + 1, 0);
    }
    if marks[idx] != epoch {
        marks[idx] = epoch;
        out.push(id);
    }
}

/// Dense slot-indexed store of active scroll-driven animations inside [`crate::MotionDriver`].
#[derive(Debug, Clone, Default)]
pub(crate) struct ScrollAnimStore {
    entries: Vec<Option<ScrollNodeEntry>>,
    active_slots: Vec<usize>,
    scrollers: Vec<Option<ScrollerCacheEntry>>,
    layout_epoch: u64,
    comp_marks: Vec<u64>,
    comp_epoch: u64,
    paint_marks: Vec<u64>,
    paint_epoch: u64,
    pending_comp: Vec<NodeId>,
    pending_paint: Vec<NodeId>,
}

impl ScrollAnimStore {
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.active_slots.is_empty()
    }

    #[inline]
    pub(crate) fn apply_visual(&self, node: NodeId, style: &mut VisualSnapshot) {
        if let Some(Some(entry)) = self.entries.get(node.index())
            && entry.id == node
        {
            if let Some(op) = entry.active.opacity {
                style.opacity = op;
            }
            if let Some(br) = entry.active.border_radius {
                style.border_radius = br;
            }
        }
    }

    #[inline]
    pub(crate) fn resolve_transform(
        &self,
        node: NodeId,
        target: Option<Transform2D>,
    ) -> Option<Transform2D> {
        if let Some(Some(entry)) = self.entries.get(node.index())
            && entry.id == node
            && entry.active.has_transform()
        {
            let base = target.unwrap_or(Transform2D {
                origin_x: entry.base_origin.0,
                origin_y: entry.base_origin.1,
                ..Transform2D::IDENTITY
            });
            return Some(entry.active.apply_to_transform(base));
        }
        target
    }

    pub(crate) fn untrack(&mut self, id: NodeId) {
        let idx = id.index();
        if let Some(slot) = self.entries.get_mut(idx)
            && let Some(prev) = *slot
            && prev.id == id
        {
            if prev.active.opacity.is_some() || prev.active.has_transform() {
                self.pending_comp.push(id);
            }
            if prev.active.border_radius.is_some() {
                self.pending_paint.push(id);
            }
            *slot = None;
            if let Some(pos) = self.active_slots.iter().position(|&s| s == idx) {
                self.active_slots.swap_remove(pos);
            }
        }
    }

    pub(crate) fn retain_live(&mut self, store: &NodeStore) {
        let mut i = 0usize;
        while i < self.active_slots.len() {
            let idx = self.active_slots[i];
            let live = self.entries[idx].is_some_and(|e| store.is_live(e.id));
            if !live {
                self.entries[idx] = None;
                self.active_slots.swap_remove(i);
            } else {
                i += 1;
            }
        }
        for slot in &mut self.scrollers {
            if slot.is_some_and(|s| !store.is_live(s.id)) {
                *slot = None;
            }
        }
    }

    fn ensure_entry(&mut self, id: NodeId) -> usize {
        let idx = id.index();
        if self.entries.len() <= idx {
            self.entries.resize(idx + 1, None);
        }
        if self.entries[idx].is_some_and(|e| e.id == id) {
            return idx;
        }
        if self.entries[idx].is_none() {
            self.active_slots.push(idx);
        }
        self.entries[idx] = Some(ScrollNodeEntry {
            id,
            subject: None,
            base_origin: (0.5, 0.5),
            v_scroller: None,
            h_scroller: None,
            active: ScrollDrivenValues::default(),
        });
        idx
    }

    #[inline]
    fn find_nearest_cascaded(
        store: &NodeStore,
        node: NodeId,
        horizontal: bool,
        scroll_of: &dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>,
    ) -> Option<NodeId> {
        let mut cur = store.parent(node);
        for _ in 0..256 {
            let id = cur?;
            if let Some((info, _)) = scroll_of(id) {
                let allows = if horizontal { info.allow_x() } else { info.allow_y() };
                if allows {
                    return Some(id);
                }
            }
            cur = store.parent(id);
        }
        None
    }

    fn refresh_scroller(
        &mut self,
        scroller: NodeId,
        epoch: u64,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        scroll_of: &dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>,
    ) {
        let s_idx = scroller.index();
        if let Some(Some(cached)) = self.scrollers.get(s_idx)
            && cached.id == scroller
            && cached.epoch == epoch
        {
            return;
        }
        if self.scrollers.len() <= s_idx {
            self.scrollers.resize(s_idx + 1, None);
        }
        let Some(vp) = layout_of(scroller).and_then(to_subject) else {
            self.scrollers[s_idx] = None;
            return;
        };
        let Some((info, offset)) = scroll_of(scroller) else {
            self.scrollers[s_idx] = None;
            return;
        };
        self.scrollers[s_idx] = Some(ScrollerCacheEntry {
            id: scroller,
            epoch,
            geom: ScrollContainerGeometry::from_abi(vp, &info, offset),
        });
    }

    #[inline]
    fn scroller_geom(&self, scroller: Option<NodeId>) -> Option<&ScrollContainerGeometry> {
        let sc = scroller?;
        self.scrollers
            .get(sc.index())
            .and_then(Option::as_ref)
            .filter(|c| c.id == sc)
            .map(|c| &c.geom)
    }

    fn eval_entry(&mut self, store: &NodeStore, idx: usize, pref: MotionPreference) -> (bool, bool) {
        let Some(entry) = self.entries.get(idx).and_then(|e| *e) else {
            return (false, false);
        };
        let next = if let Some(subject) = entry.subject
            && let Some(row) = store.try_row::<Motion>(entry.id)
            && let Some(specs) = store.resource::<ScrollAnimations>(row.scroll_animations())
        {
            let v_geom = self.scroller_geom(entry.v_scroller);
            let h_geom = self.scroller_geom(entry.h_scroller);
            evaluate_scroll_animation_channels_for_axes(specs, v_geom, h_geom, subject, pref)
        } else {
            ScrollDrivenValues::default()
        };
        let comp_changed = entry.active.compositor_differs(&next);
        let paint_changed = entry.active.paint_differs(&next);
        if let Some(slot) = self.entries[idx].as_mut() {
            slot.active = next;
        }
        (comp_changed, paint_changed)
    }

    /// Reconciles scroll-driven slot membership after a store commit; pose diffing & scene dirty
    /// emission happen in [`Self::sync_layout`] immediately after layout/commit so `CompositorScene`
    /// receives every compositor/paint delta cleanly.
    pub(crate) fn sync_commit(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        _pref: MotionPreference,
    ) {
        let has_sa = store
            .try_row::<Motion>(id)
            .is_some_and(|m| !m.scroll_animations().is_none());
        if !has_sa {
            self.untrack(id);
            return;
        }
        let idx = self.ensure_entry(id);
        let origin = read_transform_origin(store, id);
        if let Some(slot) = self.entries[idx].as_mut() {
            slot.base_origin = origin;
        }
    }

    /// Refreshes subject rects, nearest cascaded scrollers (once per layout epoch), live scroll
    /// offsets, and poses after layout, pushing changed nodes into `composite_dirty` /
    /// `paint_dirty` with O(1) epoch deduplication.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync_layout(
        &mut self,
        store: &NodeStore,
        tracked: &HashSet<NodeId>,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        scroll_of: &dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>,
        pref: MotionPreference,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) {
        self.retain_live(store);
        self.layout_epoch = self.layout_epoch.wrapping_add(1).max(1);
        let epoch = self.layout_epoch;
        self.comp_epoch = self.comp_epoch.wrapping_add(1).max(1);
        self.paint_epoch = self.paint_epoch.wrapping_add(1).max(1);
        let c_epoch = self.comp_epoch;
        let p_epoch = self.paint_epoch;

        for id in self.pending_comp.drain(..) {
            if store.is_live(id) {
                push_unique_epoch(&mut self.comp_marks, c_epoch, id, composite_dirty);
            }
        }
        for id in self.pending_paint.drain(..) {
            if store.is_live(id) {
                push_unique_epoch(&mut self.paint_marks, p_epoch, id, paint_dirty);
            }
        }

        // Prune scrollers that became hidden or ceased to be scroll containers.
        for slot in &mut self.scrollers {
            if let Some(sc) = *slot
                && (layout_of(sc.id).is_none() || scroll_of(sc.id).is_none())
            {
                *slot = None;
            }
        }

        for &id in tracked {
            let has_sa = store
                .try_row::<Motion>(id)
                .is_some_and(|m| !m.scroll_animations().is_none());
            if !has_sa {
                if let Some(Some(prev)) = self.entries.get(id.index())
                    && prev.id == id
                {
                    let had_comp = prev.active.opacity.is_some() || prev.active.has_transform();
                    let had_paint = prev.active.border_radius.is_some();
                    self.untrack(id);
                    if had_comp {
                        push_unique_epoch(&mut self.comp_marks, c_epoch, id, composite_dirty);
                    }
                    if had_paint {
                        push_unique_epoch(&mut self.paint_marks, p_epoch, id, paint_dirty);
                    }
                }
                continue;
            }
            let idx = self.ensure_entry(id);
            let subject = layout_of(id).and_then(to_subject);
            let origin = read_transform_origin(store, id);
            let v_sc = Self::find_nearest_cascaded(store, id, false, scroll_of);
            let h_sc = Self::find_nearest_cascaded(store, id, true, scroll_of);
            if let Some(slot) = self.entries[idx].as_mut() {
                slot.subject = subject;
                slot.base_origin = origin;
                slot.v_scroller = v_sc;
                slot.h_scroller = h_sc;
            }
            if let Some(sc) = v_sc {
                self.refresh_scroller(sc, epoch, layout_of, scroll_of);
            }
            if let Some(sc) = h_sc
                && h_sc != v_sc
            {
                self.refresh_scroller(sc, epoch, layout_of, scroll_of);
            }
            let (comp_changed, paint_changed) = self.eval_entry(store, idx, pref);
            if comp_changed {
                push_unique_epoch(&mut self.comp_marks, c_epoch, id, composite_dirty);
            }
            if paint_changed {
                push_unique_epoch(&mut self.paint_marks, p_epoch, id, paint_dirty);
            }
        }
    }

    /// Updates cached scroll offset for `scroll_id` and re-evaluates bound scroll-driven nodes
    /// with zero heap allocations, O(1) dirty deduplication, and zero layout passes.
    pub(crate) fn on_scroll(
        &mut self,
        store: &NodeStore,
        scroll_id: NodeId,
        (scroll_x, scroll_y): (f32, f32),
        pref: MotionPreference,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) {
        if self.active_slots.is_empty() {
            return;
        }
        let s_idx = scroll_id.index();
        if let Some(Some(sc)) = self.scrollers.get_mut(s_idx)
            && sc.id == scroll_id
        {
            if (sc.geom.scroll_x - scroll_x).abs() <= 1e-4
                && (sc.geom.scroll_y - scroll_y).abs() <= 1e-4
            {
                return;
            }
            sc.geom.scroll_x = scroll_x;
            sc.geom.scroll_y = scroll_y;
        } else {
            return;
        }
        self.comp_epoch = self.comp_epoch.wrapping_add(1).max(1);
        self.paint_epoch = self.paint_epoch.wrapping_add(1).max(1);
        let c_epoch = self.comp_epoch;
        let p_epoch = self.paint_epoch;
        let count = self.active_slots.len();
        for i in 0..count {
            let idx = self.active_slots[i];
            let Some(entry) = self.entries[idx] else {
                continue;
            };
            if entry.v_scroller != Some(scroll_id) && entry.h_scroller != Some(scroll_id) {
                continue;
            }
            let (comp_changed, paint_changed) = self.eval_entry(store, idx, pref);
            if comp_changed {
                push_unique_epoch(&mut self.comp_marks, c_epoch, entry.id, composite_dirty);
            }
            if paint_changed {
                push_unique_epoch(&mut self.paint_marks, p_epoch, entry.id, paint_dirty);
            }
        }
    }

    /// Re-evaluates all scroll-driven poses immediately when `prefers-reduced-motion` toggles
    /// (zero heap allocations, single active-preference pass).
    pub(crate) fn set_preference(
        &mut self,
        store: Option<&NodeStore>,
        pref: MotionPreference,
        mut composite_dirty: Option<&mut Vec<NodeId>>,
        mut paint_dirty: Option<&mut Vec<NodeId>>,
    ) -> bool {
        if self.active_slots.is_empty() {
            return false;
        }
        let mut any_changed = false;
        self.comp_epoch = self.comp_epoch.wrapping_add(1).max(1);
        self.paint_epoch = self.paint_epoch.wrapping_add(1).max(1);
        let c_epoch = self.comp_epoch;
        let p_epoch = self.paint_epoch;
        let count = self.active_slots.len();
        for i in 0..count {
            let idx = self.active_slots[i];
            let Some(id) = self.entries[idx].map(|e| e.id) else {
                continue;
            };
            let (comp_changed, paint_changed) = if let Some(st) = store {
                self.eval_entry(st, idx, pref)
            } else if pref.is_reduced() {
                if let Some(slot) = self.entries[idx].as_mut() {
                    let next = ScrollDrivenValues::default();
                    let cc = slot.active.compositor_differs(&next);
                    let pc = slot.active.paint_differs(&next);
                    slot.active = next;
                    (cc, pc)
                } else {
                    (false, false)
                }
            } else {
                (false, false)
            };
            if comp_changed {
                any_changed = true;
                if let Some(ref mut out) = composite_dirty {
                    push_unique_epoch(&mut self.comp_marks, c_epoch, id, out);
                }
            }
            if paint_changed {
                any_changed = true;
                if let Some(ref mut out) = paint_dirty {
                    push_unique_epoch(&mut self.paint_marks, p_epoch, id, out);
                }
            }
        }
        any_changed
    }
}
