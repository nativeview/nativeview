//! Zero-allocation scroll-driven animation evaluation (`ScrollTimeline` / `ViewTimeline`) for
//! [`DeclarativeMotionTickHook`], shared identically between in-process Rust and C-ABI hosts.

use nativeview_abi::{NodeId, NvLayoutRect, NvScrollContainer, NvScrollOffset, NV_BOX_KIND_BOX};
use nativeview_engine::TickDemand;

use crate::scroll_anim::{
    evaluate_scroll_animation_channels_for_axes, ScrollAnimationsView, ScrollContainerGeometry,
    ScrollDrivenValues, ScrollSubjectGeometry, ScrollTimelineSource,
};
use crate::engine::SettledGroups;
use crate::spring::MotionPreference;

use super::source::MotionSource;
use super::state::Scrollers;
use super::DeclarativeMotionTickHook;

#[inline]
fn lookup_scroll_offset(offsets: &[NvScrollOffset], scroller: NodeId) -> (f32, f32) {
    match offsets.binary_search_by_key(&scroller, |s| s.node_id) {
        Ok(i) => (offsets[i].x, offsets[i].y),
        Err(_) => (0.0, 0.0),
    }
}

#[inline]
fn lookup_container(
    containers: &[NvScrollContainer],
    scroller: NodeId,
) -> Option<&NvScrollContainer> {
    let raw = scroller.raw();
    containers
        .binary_search_by_key(&raw, |c| c.node_id.raw())
        .ok()
        .map(|i| &containers[i])
}

#[inline]
fn find_nearest_in_containers(
    node: NodeId,
    horizontal: bool,
    containers: &[NvScrollContainer],
    parent_of: &impl Fn(NodeId) -> Option<NodeId>,
) -> Option<NodeId> {
    if containers.is_empty() {
        return None;
    }
    let mut cur = parent_of(node);
    for _ in 0..256 {
        let id = cur?;
        if let Some(c) = lookup_container(containers, id) {
            let allows = if horizontal { c.allow_x() } else { c.allow_y() };
            if allows {
                return Some(id);
            }
        }
        cur = parent_of(id);
    }
    None
}

#[inline]
fn offset_changed(prev: &[NvScrollOffset], next: &[NvScrollOffset], scroller: NodeId) -> bool {
    let (px, py) = lookup_scroll_offset(prev, scroller);
    let (nx, ny) = lookup_scroll_offset(next, scroller);
    (px - nx).abs() > 1e-4 || (py - ny).abs() > 1e-4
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

    /// Notes the `name` of `id` as a scroll container, 0 for none. Whoever follows a name looks for its container anew.
    pub(super) fn sync_scroll_name(&mut self, id: NodeId, name: u64) {
        let known = self.scroll_names.iter().position(|&(_, node)| node == id);
        if known.map_or(0, |at| self.scroll_names[at].0) == name {
            return;
        }
        if let Some(at) = known {
            self.scroll_names.remove(at);
        }
        if name != 0 {
            self.scroll_names.push((name, id));
        }
        for &idx in &self.scroll_driven_slots {
            if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
                state.scroll_scrollers_valid = false;
            }
        }
        self.scroll_specs_dirty = true;
    }

    /// The container that the tracks of slot `idx` name.
    fn named_scroller(&self, idx: usize) -> Option<NodeId> {
        let words = &self.slots.get(idx)?.as_ref()?.scroll_spec_words;
        let name = ScrollAnimationsView::from_words(words)?.iter().find_map(|spec| match spec.timeline() {
            ScrollTimelineSource::Named { name, .. } => Some(name.0),
            _ => None,
        })?;
        self.scroll_names.iter().rev().find(|&&(key, _)| key == name).map(|&(_, node)| node)
    }

    /// Synchronizes whether tracked slot `idx` carries `Motion::scroll_animations` and refreshes
    /// its cached flat words on commit. Returns `(had_comp, had_paint)` when an active scroll
    /// animation was removed from the node.
    pub(crate) fn sync_scroll_metadata<S: MotionSource>(&mut self, src: &S, idx: usize) -> (bool, bool) {
        let Some((id, was_scroll_anim)) = self
            .slots
            .get(idx)
            .and_then(Option::as_ref)
            .map(|s| (s.id, s.has_scroll_anim))
        else {
            return (false, false);
        };
        self.sync_scroll_name(id, src.scroll_name(id));
        let has_scroll_anim = src.has_scroll_animations(id);
        if has_scroll_anim {
            let mut words_changed = !was_scroll_anim;
            if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
                state.has_scroll_anim = true;
                if !was_scroll_anim {
                    state.scroll_scrollers_valid = false;
                }
                words_changed |= src.read_scroll_animations_into(id, &mut state.scroll_spec_words);
                // Other tracks can name another container.
                state.scroll_scrollers_valid &= !words_changed;
            }
            if !was_scroll_anim {
                self.mark_scroll_driven_slot(idx);
            }
            if words_changed {
                self.scroll_specs_dirty = true;
            }
            return (false, false);
        }
        if !was_scroll_anim {
            return (false, false);
        }
        let mut vis_settled = false;
        let mut tf_settled = false;
        let mut prev_comp = false;
        let mut prev_paint = false;
        if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
            state.has_scroll_anim = false;
            state.scroll_scrollers_valid = false;
            prev_comp = state.scroll_active.opacity.is_some() || state.scroll_active.has_transform();
            prev_paint = state.scroll_active.border_radius.is_some();
            vis_settled = state.scroll_active.has_visual() && !state.channels.has_visual();
            tf_settled = state.scroll_active.has_transform() && state.channels.transform.is_none();
            state.scrollers = Scrollers::default();
            state.scroll_spec_words.clear();
            state.scroll_active = ScrollDrivenValues::default();
        }
        self.clear_scroll_driven_slot(idx);
        self.emit_settled(
            id,
            SettledGroups { visual: vis_settled, text: false, transform: tf_settled },
            false,
        );
        (prev_comp, prev_paint)
    }

    /// Refreshes cached `ScrollAnimations` flat words for all scroll-driven slots (catches
    /// in-place `Op::DefineResources` updates where the node row itself was not touched).
    pub(crate) fn refresh_all_scroll_specs<S: MotionSource>(&mut self, src: &S) {
        let count = self.scroll_driven_slots.len();
        for i in 0..count {
            let idx = self.scroll_driven_slots[i];
            if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut)
                && src.read_scroll_animations_into(state.id, &mut state.scroll_spec_words)
            {
                state.scroll_scrollers_valid = false;
                self.scroll_specs_dirty = true;
            }
        }
    }

    /// Caches post-layout rects and effective laid-out `box_kinds` (shared by Rust and C-ABI).
    pub(super) fn cache_scroll_layout(&mut self, rects: &[NvLayoutRect], box_kinds: &[u8]) {
        self.cached_rects.clear();
        self.cached_rects.extend_from_slice(rects);
        self.cached_box_kinds.clear();
        self.cached_box_kinds.extend_from_slice(box_kinds);
        self.layout_epoch = self.layout_epoch.wrapping_add(1).max(1);
        for &idx in &self.scroll_driven_slots {
            if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
                state.scroll_scrollers_valid = false;
            }
        }
        // Percent keyframe translations follow the new box sizes on the next publish.
        if self.keyframes_use_box_size() {
            if self.compositor_anim_caps != 0 {
                for &idx in &self.keyframe_slots {
                    if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
                        state.keyframes.bump_percent_generations();
                    }
                }
            }
            self.publish_dirty = true;
        }
    }

    /// Resets cached scroll-driven layout and offset snapshots on scene epoch reset.
    pub(super) fn reset_scroll_state(&mut self) {
        self.scroll_driven_slots.clear();
        self.scroll_names.clear();
        self.cached_rects.clear();
        self.cached_box_kinds.clear();
        self.cached_parents.clear();
        self.cached_scroll_containers.clear();
        self.cached_scroll_offsets.clear();
        self.layout_epoch = self.layout_epoch.wrapping_add(1).max(1);
        self.scroll_eval_layout_epoch = 0;
        self.scroll_specs_dirty = false;
    }

    #[inline]
    fn cached_visible_rect(&self, node: NodeId) -> Option<ScrollSubjectGeometry> {
        let idx = node.index();
        if self.cached_box_kinds.get(idx).copied() != Some(NV_BOX_KIND_BOX) {
            return None;
        }
        self.cached_rects
            .get(idx)
            .copied()
            .and_then(|r| ScrollSubjectGeometry::from_finite_rect(r.x, r.y, r.width, r.height))
    }

    #[inline]
    fn container_geometry(
        &self,
        scroller: NodeId,
        scroll_offsets: &[NvScrollOffset],
        containers: &[NvScrollContainer],
    ) -> Option<ScrollContainerGeometry> {
        let vp = self.cached_visible_rect(scroller)?;
        let info = lookup_container(containers, scroller)?;
        let offset = lookup_scroll_offset(scroll_offsets, scroller);
        Some(ScrollContainerGeometry::from_abi(vp, info, offset))
    }

    /// Applies any off-tick `DeclarativeMotionHandle::set_reduced_motion` update to scroll-driven
    /// animations (runs inside `tick()` even when `active_slots` is empty).
    pub(super) fn sync_pending_reduced_motion(&mut self) {
        let cur_reduced = self.shared.preference().is_reduced();
        if cur_reduced != self.last_applied_reduced {
            self.last_applied_reduced = cur_reduced;
            self.sync_scroll_reduced_motion(cur_reduced);
            self.sync_keyframe_preference(MotionPreference::from_reduced_motion(cur_reduced));
            self.projection_preference(MotionPreference::from_reduced_motion(cur_reduced));
        }
    }

    /// Evaluates scroll-driven nodes using `self.cached_parents` (C-ABI `on_scroll_view` path).
    pub(super) fn sync_scroll_offsets_cached_parents(
        &mut self,
        scroll_offsets: &[NvScrollOffset],
        scroll_containers: &[NvScrollContainer],
    ) -> TickDemand {
        let parents = core::mem::take(&mut self.cached_parents);
        let demand = self.sync_scroll_offsets(scroll_offsets, scroll_containers, |id| {
            parents.get(id.index()).copied().filter(|p| !p.is_null())
        });
        self.cached_parents = parents;
        demand
    }

    /// Evaluates tracked scroll-driven nodes against live `scroll_offsets` and cascaded
    /// `scroll_containers` in a single active-preference pass with zero heap allocations.
    pub(super) fn sync_scroll_offsets(
        &mut self,
        scroll_offsets: &[NvScrollOffset],
        scroll_containers: &[NvScrollContainer],
        parent_of: impl Fn(NodeId) -> Option<NodeId>,
    ) -> TickDemand {
        if self.scroll_driven_slots.is_empty() {
            self.cached_scroll_offsets.clear();
            self.cached_scroll_offsets.extend_from_slice(scroll_offsets);
            self.cached_scroll_containers.clear();
            self.cached_scroll_containers.extend_from_slice(scroll_containers);
            return TickDemand::Idle;
        }
        let pref = self.shared.preference();
        let reduced_changed = pref.is_reduced() != self.last_applied_reduced;
        let layout_changed = self.layout_epoch != self.scroll_eval_layout_epoch;
        let containers_changed =
            layout_changed || self.cached_scroll_containers.as_slice() != scroll_containers;
        let offsets_changed = self.cached_scroll_offsets.as_slice() != scroll_offsets;
        if !reduced_changed && !containers_changed && !offsets_changed && !self.scroll_specs_dirty {
            return TickDemand::Idle;
        }
        let force_all = reduced_changed || containers_changed || self.scroll_specs_dirty;
        let prev_offsets = core::mem::take(&mut self.cached_scroll_offsets);
        self.last_applied_reduced = pref.is_reduced();
        self.scroll_eval_layout_epoch = self.layout_epoch;
        self.scroll_specs_dirty = false;
        self.cached_scroll_containers.clear();
        self.cached_scroll_containers.extend_from_slice(scroll_containers);

        let count = self.scroll_driven_slots.len();
        for i in 0..count {
            let idx = self.scroll_driven_slots[i];
            let Some((id, scrollers_valid, mut scrollers)) = self
                .slots
                .get(idx)
                .and_then(Option::as_ref)
                .map(|s| (s.id, s.scroll_scrollers_valid, s.scrollers))
            else {
                continue;
            };
            if containers_changed || !scrollers_valid {
                scrollers = Scrollers {
                    vertical: find_nearest_in_containers(id, false, scroll_containers, &parent_of),
                    horizontal: find_nearest_in_containers(id, true, scroll_containers, &parent_of),
                    named: self.named_scroller(idx),
                };
                if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
                    state.scrollers = scrollers;
                    state.scroll_scrollers_valid = true;
                }
            }
            if !force_all && !scrollers.iter().any(|scroller| offset_changed(&prev_offsets, scroll_offsets, scroller)) {
                continue;
            }
            self.eval_scroll_slot(idx, scrollers, scroll_offsets, scroll_containers, pref);
        }

        self.cached_scroll_offsets = prev_offsets;
        self.cached_scroll_offsets.clear();
        self.cached_scroll_offsets.extend_from_slice(scroll_offsets);
        TickDemand::Idle
    }

    pub(super) fn eval_scroll_slot(
        &mut self,
        idx: usize,
        scrollers: Scrollers,
        scroll_offsets: &[NvScrollOffset],
        scroll_containers: &[NvScrollContainer],
        pref: MotionPreference,
    ) -> (bool, bool) {
        let Some(id) = self.slots.get(idx).and_then(Option::as_ref).map(|s| s.id) else {
            return (false, false);
        };
        let next_active = if let Some(subject) = self.cached_visible_rect(id)
            && let Some(state) = self.slots.get(idx).and_then(Option::as_ref)
            && let Some(specs) = ScrollAnimationsView::from_words(&state.scroll_spec_words)
        {
            let geometry = |scroller: Option<NodeId>| {
                scroller.and_then(|scroller| self.container_geometry(scroller, scroll_offsets, scroll_containers))
            };
            let v_geom = geometry(scrollers.vertical);
            let h_geom = if scrollers.horizontal == scrollers.vertical { v_geom } else { geometry(scrollers.horizontal) };
            evaluate_scroll_animation_channels_for_axes(
                specs,
                v_geom.as_ref(),
                h_geom.as_ref(),
                Some(&geometry(scrollers.named).unwrap_or_default()),
                subject,
                pref,
            )
        } else {
            ScrollDrivenValues::default()
        };
        let mut vis_settled = false;
        let mut tf_settled = false;
        let mut comp_changed = false;
        let mut paint_changed = false;
        if let Some(state) = self.slots.get_mut(idx).and_then(Option::as_mut) {
            let prev = state.scroll_active;
            comp_changed = prev.compositor_differs(&next_active);
            paint_changed = prev.paint_differs(&next_active);
            vis_settled =
                prev.has_visual() && !next_active.has_visual() && !state.channels.has_visual();
            tf_settled =
                prev.has_transform() && !next_active.has_transform() && state.channels.transform.is_none();
            state.scroll_active = next_active;
        }
        if comp_changed || paint_changed {
            self.publish_dirty = true;
        }
        if vis_settled || tf_settled {
            self.emit_settled(
                id,
                SettledGroups { visual: vis_settled, text: false, transform: tf_settled },
                false,
            );
        }
        (comp_changed, paint_changed)
    }

    /// Evaluates every scroll-driven slot whose scrollers match `pred` against the
    /// cached scroller geometry under `pref`, calling `on_change(id, comp_changed, paint_changed)`.
    fn eval_cached_scroll_slots(
        &mut self,
        pref: MotionPreference,
        pred: impl Fn(Scrollers) -> bool,
        mut on_change: impl FnMut(NodeId, bool, bool),
    ) -> bool {
        if self.scroll_driven_slots.is_empty() {
            return false;
        }
        let offsets = core::mem::take(&mut self.cached_scroll_offsets);
        let containers = core::mem::take(&mut self.cached_scroll_containers);
        let mut any_changed = false;
        for i in 0..self.scroll_driven_slots.len() {
            let idx = self.scroll_driven_slots[i];
            let Some((id, scrollers)) = self.slots.get(idx).and_then(Option::as_ref).map(|s| (s.id, s.scrollers)) else {
                continue;
            };
            if !pred(scrollers) {
                continue;
            }
            let (comp, paint) = self.eval_scroll_slot(idx, scrollers, &offsets, &containers, pref);
            if comp || paint {
                any_changed = true;
                on_change(id, comp, paint);
            }
        }
        self.cached_scroll_offsets = offsets;
        self.cached_scroll_containers = containers;
        any_changed
    }

    /// Re-evaluates all scroll-driven nodes immediately when `prefers-reduced-motion` toggles
    /// (zero heap allocations).
    pub(super) fn sync_scroll_reduced_motion(&mut self, reduced: bool) {
        let _ = self.sync_scroll_reduced_motion_with(reduced, |_, _, _| {});
    }

    /// Re-evaluates all scroll-driven nodes under `reduced`, notifying `on_change(id, comp, paint)`
    /// for every node whose scroll-driven channels changed.
    pub(super) fn sync_scroll_reduced_motion_with(
        &mut self,
        reduced: bool,
        on_change: impl FnMut(NodeId, bool, bool),
    ) -> bool {
        self.eval_cached_scroll_slots(MotionPreference::from_reduced_motion(reduced), |_| true, on_change)
    }

    /// Refreshes a scroll-driven slot's cached `Transform` origin from `store` on commit (so
    /// `Transform`-only edits without a layout pass update `scroll_origin` immediately).
    #[cfg(feature = "compositor")]
    pub(crate) fn sync_scroll_origin_direct(&mut self, store: &nativeview_store::NodeStore, idx: usize) {
        if let Some(slot) = self.slots.get_mut(idx).and_then(Option::as_mut)
            && slot.has_scroll_anim
        {
            slot.scroll_origin = store
                .try_row::<nativeview_tables::tables::Transform>(slot.id)
                .map_or((0.5, 0.5), |t| (t.origin_x(), t.origin_y()));
        }
    }

    /// Refreshes subject rects, nearest cascaded scrollers, live scroll offsets, and scroll-driven
    /// poses after layout for direct compositor hosts, pushing changed nodes into `composite_dirty`
    /// and `paint_dirty`.
    #[cfg(feature = "compositor")]
    pub(crate) fn sync_scroll_layout_direct(
        &mut self,
        store: &nativeview_store::NodeStore,
        layout_of: &dyn Fn(NodeId) -> Option<nativeview_engine::LayoutRect>,
        scroll_of: &dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) {
        self.cached_scroll_containers.clear();
        self.cached_scroll_offsets.clear();
        if self.scroll_driven_slots.is_empty() {
            return;
        }
        for i in 0..self.scroll_driven_slots.len() {
            let idx = self.scroll_driven_slots[i];
            let Some(id) = self.slots.get(idx).and_then(Option::as_ref).map(|s| s.id) else {
                continue;
            };
            self.set_cached_rect(idx, layout_of(id));
            let scrollers = Scrollers {
                vertical: find_nearest_cascaded(store, id, false, scroll_of),
                horizontal: find_nearest_cascaded(store, id, true, scroll_of),
                named: self.named_scroller(idx),
            };
            let origin = store
                .try_row::<nativeview_tables::tables::Transform>(id)
                .map_or((0.5, 0.5), |t| (t.origin_x(), t.origin_y()));
            if let Some(slot) = self.slots.get_mut(idx).and_then(Option::as_mut) {
                slot.scrollers = scrollers;
                slot.scroll_origin = origin;
                slot.scroll_scrollers_valid = true;
            }
            for sc in scrollers.iter() {
                let raw = sc.raw();
                if let Err(pos) = self
                    .cached_scroll_containers
                    .binary_search_by_key(&raw, |c| c.node_id.raw())
                    && let Some((info, (sx, sy))) = scroll_of(sc)
                {
                    self.cached_scroll_containers.insert(pos, info);
                    self.cached_scroll_offsets
                        .insert(pos, NvScrollOffset { node_id: sc, x: sx, y: sy });
                    self.set_cached_rect(sc.index(), layout_of(sc));
                }
            }
        }
        let pref = self.shared.preference();
        let (c0, p0) = (composite_dirty.len(), paint_dirty.len());
        self.eval_cached_scroll_slots(pref, |_| true, |id, comp, paint| {
            if comp && !composite_dirty[..c0].contains(&id) { composite_dirty.push(id); }
            if paint && !paint_dirty[..p0].contains(&id) { paint_dirty.push(id); }
        });
    }

    /// Updates a single scroller's cached offset and re-evaluates bound scroll-driven nodes with
    /// zero heap allocations.
    #[cfg(feature = "compositor")]
    pub(crate) fn on_scroll_direct(
        &mut self,
        scroll_id: NodeId,
        scroll_x: f32,
        scroll_y: f32,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) {
        if self.scroll_driven_slots.is_empty() {
            return;
        }
        let Ok(pos) = self
            .cached_scroll_offsets
            .binary_search_by_key(&scroll_id, |o| o.node_id)
        else {
            return;
        };
        let o = &mut self.cached_scroll_offsets[pos];
        if (o.x - scroll_x).abs() <= 1e-4 && (o.y - scroll_y).abs() <= 1e-4 {
            return;
        }
        o.x = scroll_x;
        o.y = scroll_y;
        let pref = self.shared.preference();
        let (c0, p0) = (composite_dirty.len(), paint_dirty.len());
        self.eval_cached_scroll_slots(
            pref,
            |scrollers| scrollers.iter().any(|scroller| scroller == scroll_id),
            |id, comp, paint| {
                if comp && !composite_dirty[..c0].contains(&id) { composite_dirty.push(id); }
                if paint && !paint_dirty[..p0].contains(&id) { paint_dirty.push(id); }
            },
        );
    }
}

#[cfg(feature = "compositor")]
#[inline]
fn find_nearest_cascaded(
    store: &nativeview_store::NodeStore,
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
