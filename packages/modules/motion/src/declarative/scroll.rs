//! Zero-allocation scroll-driven animation evaluation (`ScrollTimeline` / `ViewTimeline`) for
//! [`DeclarativeMotionTickHook`].

use nativeview_abi::{NodeId, NvLayoutRect, NvScrollOffset, NV_BOX_KIND_BOX, NV_BOX_KIND_CONTENTS};
use nativeview_engine::TickDemand;
use nativeview_store::NodeStore;
use nativeview_tables::tables::Scroll;

use crate::scroll_anim::{
    compute_scroll_container_content_extent, evaluate_scroll_animation_channels_for_axes,
    find_nearest_scroll_container, ScrollAnimations, ScrollContainerGeometry, ScrollDrivenValues,
    ScrollSubjectGeometry,
};
use crate::spring::MotionPreference;
use crate::table::Motion;

use super::source::MotionSource;
use super::DeclarativeMotionTickHook;

#[inline]
fn rect_to_subject(r: NvLayoutRect) -> Option<ScrollSubjectGeometry> {
    r.is_finite().then_some(ScrollSubjectGeometry {
        x: r.x,
        y: r.y,
        width: r.width.max(0.0),
        height: r.height.max(0.0),
    })
}

#[inline]
fn lookup_scroll_offset(offsets: &[NvScrollOffset], scroller: NodeId) -> (f32, f32) {
    let raw = scroller.raw();
    match offsets.binary_search_by_key(&raw, |s| s.node_id) {
        Ok(i) => (offsets[i].x, offsets[i].y),
        Err(_) => (0.0, 0.0),
    }
}

impl DeclarativeMotionTickHook {
    pub(super) fn mark_scroll_driven_slot(&mut self, idx: usize) {
        if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut)
            && !state.in_scroll_driven_list
        {
            state.in_scroll_driven_list = true;
            self.scroll_driven_slots.push(idx);
        }
    }

    pub(super) fn clear_scroll_driven_slot(&mut self, idx: usize) {
        if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut)
            && state.in_scroll_driven_list
        {
            state.in_scroll_driven_list = false;
            if let Some(pos) = self.scroll_driven_slots.iter().position(|&s| s == idx) {
                self.scroll_driven_slots.swap_remove(pos);
            }
        }
    }

    /// Synchronizes whether tracked slot `idx` carries `Motion::scroll_animations` on commit.
    pub(super) fn sync_scroll_metadata<S: MotionSource>(&mut self, src: &S, idx: usize) {
        let Some((id, was_scroll_anim)) = self
            .slots
            .get(idx)
            .and_then(Option::as_ref)
            .map(|s| (s.id, s.has_scroll_anim))
        else {
            return;
        };
        let has_scroll_anim = src.has_scroll_animations(id);
        if has_scroll_anim == was_scroll_anim {
            return;
        }
        let mut vis_settled = false;
        let mut tf_settled = false;
        if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
            state.has_scroll_anim = has_scroll_anim;
            state.scroll_scrollers_valid = false;
            if !has_scroll_anim {
                vis_settled = state.scroll_active.has_visual() && !state.has_visual_anim();
                tf_settled = state.scroll_active.has_transform() && state.transform.is_none();
                state.scroll_v_scroller = None;
                state.scroll_h_scroller = None;
                state.scroll_full = ScrollDrivenValues::default();
                state.scroll_reduced = ScrollDrivenValues::default();
                state.scroll_active = ScrollDrivenValues::default();
            }
        }
        if has_scroll_anim {
            self.mark_scroll_driven_slot(idx);
        } else {
            self.clear_scroll_driven_slot(idx);
            self.emit_settled(id, vis_settled, false, tf_settled, false);
        }
    }

    /// Caches post-layout rects/box_kinds and refreshes nearest scroll containers & content extents
    /// for all tracked scroll-driven nodes (zero steady-state allocations).
    pub(super) fn sync_scroll_layout(
        &mut self,
        store: &NodeStore,
        rects: &[NvLayoutRect],
        box_kinds: &[u8],
    ) {
        self.cached_rects.clear();
        self.cached_rects.extend_from_slice(rects);
        self.cached_box_kinds.clear();
        self.cached_box_kinds.extend_from_slice(box_kinds);
        if self.cached_scroller_extents.len() < rects.len() {
            self.cached_scroller_extents.resize(rects.len(), None);
        }
        for slot in &mut self.cached_scroller_extents {
            *slot = None;
        }
        let count = self.scroll_driven_slots.len();
        for i in 0..count {
            let idx = self.scroll_driven_slots[i];
            let Some(id) = self.slots.get(idx).and_then(Option::as_ref).map(|s| s.id) else {
                continue;
            };
            let v_sc = find_nearest_scroll_container(store, id, false);
            let h_sc = find_nearest_scroll_container(store, id, true);
            if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
                state.scroll_v_scroller = v_sc;
                state.scroll_h_scroller = h_sc;
                state.scroll_scrollers_valid = true;
            }
            if let Some(sc) = v_sc {
                self.ensure_scroller_extent(store, sc);
            }
            if let Some(sc) = h_sc {
                self.ensure_scroller_extent(store, sc);
            }
        }
    }

    #[inline]
    fn cached_visible_rect(&self, node: NodeId) -> Option<ScrollSubjectGeometry> {
        let idx = node.index();
        if self.cached_box_kinds.get(idx).copied() != Some(NV_BOX_KIND_BOX) {
            return None;
        }
        self.cached_rects.get(idx).copied().and_then(rect_to_subject)
    }

    fn ensure_scroller_extent(&mut self, store: &NodeStore, scroller: NodeId) -> Option<(f32, f32)> {
        let s_idx = scroller.index();
        if let Some(Some((cached_id, cw, ch))) = self.cached_scroller_extents.get(s_idx)
            && *cached_id == scroller
        {
            return Some((*cw, *ch));
        }
        let sc_rect = self.cached_visible_rect(scroller)?;
        let rects = &self.cached_rects;
        let kinds = &self.cached_box_kinds;
        let rect_of = |cid: NodeId| -> Option<ScrollSubjectGeometry> {
            let ci = cid.index();
            if kinds.get(ci).copied() != Some(NV_BOX_KIND_BOX) {
                return None;
            }
            rects.get(ci).copied().and_then(rect_to_subject)
        };
        let is_none = |cid: NodeId| -> bool {
            let k = kinds.get(cid.index()).copied().unwrap_or(0);
            k != NV_BOX_KIND_BOX && k != NV_BOX_KIND_CONTENTS
        };
        let is_contents =
            |cid: NodeId| -> bool { kinds.get(cid.index()).copied() == Some(NV_BOX_KIND_CONTENTS) };
        let (cw, ch) = compute_scroll_container_content_extent(
            store,
            scroller,
            sc_rect,
            &rect_of,
            &is_none,
            &is_contents,
        );
        if s_idx >= self.cached_scroller_extents.len() {
            self.cached_scroller_extents.resize(s_idx + 1, None);
        }
        self.cached_scroller_extents[s_idx] = Some((scroller, cw, ch));
        Some((cw, ch))
    }

    fn container_geometry(
        &mut self,
        store: &NodeStore,
        scroller: NodeId,
        scroll_offsets: &[NvScrollOffset],
    ) -> Option<ScrollContainerGeometry> {
        let vp = self.cached_visible_rect(scroller)?;
        let (cw, ch) = self.ensure_scroller_extent(store, scroller)?;
        let (sx, sy) = lookup_scroll_offset(scroll_offsets, scroller);
        let top_spacer = store
            .try_row::<Scroll>(scroller)
            .and_then(|s| s.virtual_top_spacer())
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(0.0);
        Some(ScrollContainerGeometry {
            scroll_x: sx,
            scroll_y: sy,
            viewport_x: vp.x,
            viewport_y: vp.y,
            viewport_width: vp.width,
            viewport_height: vp.height,
            content_width: cw,
            content_height: ch,
            virtual_top_spacer: top_spacer,
        })
    }

    /// Evaluates every tracked scroll-driven node against live `scroll_offsets` with zero heap
    /// allocations and without triggering layout.
    pub(super) fn sync_scroll_offsets(
        &mut self,
        store: &NodeStore,
        scroll_offsets: &[NvScrollOffset],
    ) -> TickDemand {
        if self.scroll_driven_slots.is_empty() {
            return TickDemand::Idle;
        }
        let pref = self.shared.preference();
        let count = self.scroll_driven_slots.len();
        for i in 0..count {
            let idx = self.scroll_driven_slots[i];
            let Some((id, scrollers_valid, mut v_sc, mut h_sc)) =
                self.slots.get(idx).and_then(Option::as_ref).map(|s| {
                    (
                        s.id,
                        s.scroll_scrollers_valid,
                        s.scroll_v_scroller,
                        s.scroll_h_scroller,
                    )
                })
            else {
                continue;
            };
            if !store.is_live(id) {
                continue;
            }
            if !scrollers_valid {
                v_sc = find_nearest_scroll_container(store, id, false);
                h_sc = find_nearest_scroll_container(store, id, true);
                if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
                    state.scroll_v_scroller = v_sc;
                    state.scroll_h_scroller = h_sc;
                    state.scroll_scrollers_valid = true;
                }
            }
            let (full, reduced) = if let Some(subject) = self.cached_visible_rect(id)
                && let Some(row) = store.try_row::<Motion>(id)
                && let Some(specs) = store.resource::<ScrollAnimations>(row.scroll_animations())
            {
                let v_geom = v_sc.and_then(|sc| self.container_geometry(store, sc, scroll_offsets));
                let h_geom = if h_sc == v_sc {
                    v_geom
                } else {
                    h_sc.and_then(|sc| self.container_geometry(store, sc, scroll_offsets))
                };
                let f = evaluate_scroll_animation_channels_for_axes(
                    specs,
                    v_geom.as_ref(),
                    h_geom.as_ref(),
                    subject,
                    MotionPreference::Full,
                );
                let r = evaluate_scroll_animation_channels_for_axes(
                    specs,
                    v_geom.as_ref(),
                    h_geom.as_ref(),
                    subject,
                    MotionPreference::Reduce,
                );
                (f, r)
            } else {
                (ScrollDrivenValues::default(), ScrollDrivenValues::default())
            };
            let next_active = if pref.is_reduced() { reduced } else { full };
            let mut vis_settled = false;
            let mut tf_settled = false;
            let mut changed = false;
            if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
                let prev = state.scroll_active;
                changed = prev.compositor_differs(&next_active) || prev.paint_differs(&next_active);
                vis_settled =
                    prev.has_visual() && !next_active.has_visual() && !state.has_visual_anim();
                tf_settled =
                    prev.has_transform() && !next_active.has_transform() && state.transform.is_none();
                state.scroll_full = full;
                state.scroll_reduced = reduced;
                state.scroll_active = next_active;
            }
            if changed {
                self.publish_dirty = true;
            }
            if vis_settled || tf_settled {
                self.emit_settled(id, vis_settled, false, tf_settled, false);
            }
        }
        TickDemand::Idle
    }

    /// Switches cached scroll-driven overrides immediately when `prefers-reduced-motion` toggles.
    pub(super) fn sync_scroll_reduced_motion(&mut self, reduced: bool) {
        let count = self.scroll_driven_slots.len();
        for i in 0..count {
            let idx = self.scroll_driven_slots[i];
            let mut id_opt = None;
            let mut vis_settled = false;
            let mut tf_settled = false;
            let mut changed = false;
            if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
                let next = if reduced {
                    state.scroll_reduced
                } else {
                    state.scroll_full
                };
                let prev = state.scroll_active;
                changed = prev.compositor_differs(&next) || prev.paint_differs(&next);
                vis_settled = prev.has_visual() && !next.has_visual() && !state.has_visual_anim();
                tf_settled =
                    prev.has_transform() && !next.has_transform() && state.transform.is_none();
                state.scroll_active = next;
                id_opt = Some(state.id);
            }
            if changed {
                self.publish_dirty = true;
            }
            if let Some(id) = id_opt
                && (vis_settled || tf_settled)
            {
                self.emit_settled(id, vis_settled, false, tf_settled, false);
            }
        }
    }
}
