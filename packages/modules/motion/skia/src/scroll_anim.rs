//! Zero-allocation scroll-driven animation state (`ScrollAnimStore`) for [`crate::MotionDriver`],
//! reusing `nativeview_motion`'s shared evaluator with zero duplicate evaluation math.

use nativeview_abi::hash::HashSet;
use nativeview_engine::LayoutRect;
use nativeview_motion::{
    compute_scroll_container_content_extent, evaluate_scroll_animation_channels_for_axes,
    find_nearest_scroll_container, Motion, MotionPreference, ScrollAnimations,
    ScrollContainerGeometry, ScrollDrivenValues, ScrollSubjectGeometry,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::snapshots::VisualSnapshot;
use nativeview_tables::tables::{Display, Layout, Scroll, Transform};
use nativeview_tables::transform::Transform2D;

#[derive(Debug, Clone, Copy)]
struct ScrollerCacheEntry {
    id: NodeId,
    geom: ScrollContainerGeometry,
}

#[derive(Debug, Clone, Copy)]
struct ScrollNodeEntry {
    id: NodeId,
    subject: Option<ScrollSubjectGeometry>,
    base_origin: (f32, f32),
    v_scroller: Option<NodeId>,
    h_scroller: Option<NodeId>,
    full: ScrollDrivenValues,
    reduced: ScrollDrivenValues,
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

/// Dense slot-indexed store of active scroll-driven animations inside [`crate::MotionDriver`].
#[derive(Debug, Clone, Default)]
pub(crate) struct ScrollAnimStore {
    entries: Vec<Option<ScrollNodeEntry>>,
    active_slots: Vec<usize>,
    scrollers: Vec<Option<ScrollerCacheEntry>>,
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
            && slot.is_some_and(|e| e.id == id)
        {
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
            full: ScrollDrivenValues::default(),
            reduced: ScrollDrivenValues::default(),
            active: ScrollDrivenValues::default(),
        });
        idx
    }

    fn refresh_scroller(
        &mut self,
        store: &NodeStore,
        scroller: NodeId,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
    ) {
        let Some(vp) = layout_of(scroller).and_then(to_subject) else {
            return;
        };
        let rect_of = |cid: NodeId| layout_of(cid).and_then(to_subject);
        let is_none = |cid: NodeId| {
            store
                .try_row::<Layout>(cid)
                .is_some_and(|l| l.display() == Display::None)
        };
        let is_contents = |cid: NodeId| {
            store
                .try_row::<Layout>(cid)
                .is_some_and(|l| l.display() == Display::Contents)
        };
        let (cw, ch) = compute_scroll_container_content_extent(
            store,
            scroller,
            vp,
            &rect_of,
            &is_none,
            &is_contents,
        );
        let top_spacer = store
            .try_row::<Scroll>(scroller)
            .and_then(|s| s.virtual_top_spacer())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(0.0);
        let s_idx = scroller.index();
        if self.scrollers.len() <= s_idx {
            self.scrollers.resize(s_idx + 1, None);
        }
        let (scroll_x, scroll_y) = self.scrollers[s_idx]
            .filter(|c| c.id == scroller)
            .map_or((0.0, 0.0), |c| (c.geom.scroll_x, c.geom.scroll_y));
        self.scrollers[s_idx] = Some(ScrollerCacheEntry {
            id: scroller,
            geom: ScrollContainerGeometry {
                scroll_x,
                scroll_y,
                viewport_x: vp.x,
                viewport_y: vp.y,
                viewport_width: vp.width,
                viewport_height: vp.height,
                content_width: cw,
                content_height: ch,
                virtual_top_spacer: top_spacer,
                border_width: 0.0,
                is_rtl: false,
            },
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
        let (full, reduced) = if let Some(subject) = entry.subject
            && let Some(row) = store.try_row::<Motion>(entry.id)
            && let Some(specs) = store.resource::<ScrollAnimations>(row.scroll_animations())
        {
            let v_geom = self.scroller_geom(entry.v_scroller);
            let h_geom = self.scroller_geom(entry.h_scroller);
            (
                evaluate_scroll_animation_channels_for_axes(
                    specs,
                    v_geom,
                    h_geom,
                    subject,
                    MotionPreference::Full,
                ),
                evaluate_scroll_animation_channels_for_axes(
                    specs,
                    v_geom,
                    h_geom,
                    subject,
                    MotionPreference::Reduce,
                ),
            )
        } else {
            (ScrollDrivenValues::default(), ScrollDrivenValues::default())
        };
        let next = if pref.is_reduced() { reduced } else { full };
        let comp_changed = entry.active.compositor_differs(&next);
        let paint_changed = entry.active.paint_differs(&next);
        if let Some(slot) = self.entries[idx].as_mut() {
            slot.full = full;
            slot.reduced = reduced;
            slot.active = next;
        }
        (comp_changed, paint_changed)
    }

    /// Reconciles scroll-driven specs after a store commit without requiring layout.
    pub(crate) fn sync_commit(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        pref: MotionPreference,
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
        let v_sc = find_nearest_scroll_container(store, id, false);
        let h_sc = find_nearest_scroll_container(store, id, true);
        if let Some(slot) = self.entries[idx].as_mut() {
            slot.base_origin = origin;
            slot.v_scroller = v_sc;
            slot.h_scroller = h_sc;
        }
        let _ = self.eval_entry(store, idx, pref);
    }

    /// Refreshes subject rects, nearest scrollers, content extents, and initial poses after layout.
    pub(crate) fn sync_layout(
        &mut self,
        store: &NodeStore,
        tracked: &HashSet<NodeId>,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        pref: MotionPreference,
    ) {
        self.retain_live(store);
        for &id in tracked {
            let has_sa = store
                .try_row::<Motion>(id)
                .is_some_and(|m| !m.scroll_animations().is_none());
            if !has_sa {
                self.untrack(id);
                continue;
            }
            let idx = self.ensure_entry(id);
            let subject = layout_of(id).and_then(to_subject);
            let origin = read_transform_origin(store, id);
            let v_sc = find_nearest_scroll_container(store, id, false);
            let h_sc = find_nearest_scroll_container(store, id, true);
            if let Some(slot) = self.entries[idx].as_mut() {
                slot.subject = subject;
                slot.base_origin = origin;
                slot.v_scroller = v_sc;
                slot.h_scroller = h_sc;
            }
            if let Some(sc) = v_sc {
                self.refresh_scroller(store, sc, layout_of);
            }
            if let Some(sc) = h_sc
                && h_sc != v_sc
            {
                self.refresh_scroller(store, sc, layout_of);
            }
            let _ = self.eval_entry(store, idx, pref);
        }
    }

    /// Updates cached scroll offset for `scroll_id` and re-evaluates bound scroll-driven nodes
    /// with zero heap allocations and without running layout.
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
            sc.geom.scroll_x = scroll_x;
            sc.geom.scroll_y = scroll_y;
        } else {
            return;
        }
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
            if comp_changed && !composite_dirty.contains(&entry.id) {
                composite_dirty.push(entry.id);
            }
            if paint_changed && !paint_dirty.contains(&entry.id) {
                paint_dirty.push(entry.id);
            }
        }
    }

    /// Switches cached scroll-driven poses immediately when `prefers-reduced-motion` toggles.
    pub(crate) fn set_preference(
        &mut self,
        pref: MotionPreference,
        mut composite_dirty: Option<&mut Vec<NodeId>>,
        mut paint_dirty: Option<&mut Vec<NodeId>>,
    ) -> bool {
        let mut any_changed = false;
        let count = self.active_slots.len();
        for i in 0..count {
            let idx = self.active_slots[i];
            let Some(slot) = self.entries[idx].as_mut() else {
                continue;
            };
            let next = if pref.is_reduced() {
                slot.reduced
            } else {
                slot.full
            };
            let comp_changed = slot.active.compositor_differs(&next);
            let paint_changed = slot.active.paint_differs(&next);
            slot.active = next;
            if comp_changed {
                any_changed = true;
                if let Some(ref mut out) = composite_dirty
                    && !out.contains(&slot.id)
                {
                    out.push(slot.id);
                }
            }
            if paint_changed {
                any_changed = true;
                if let Some(ref mut out) = paint_dirty
                    && !out.contains(&slot.id)
                {
                    out.push(slot.id);
                }
            }
        }
        any_changed
    }
}
