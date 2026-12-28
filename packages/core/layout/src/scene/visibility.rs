//! Per-node viewport visibility observation (`LayoutEvent::Visibility`) on [`LaidOutScene`].
//!
//! Tracks subscribed nodes in a compact `visibility_nodes` list (O(M) per pass where M is the
//! number of `on_visible` subscribers — O(1) early exit when M == 0) with a dense per-node-index
//! state table so steady-state layout and scroll passes make zero heap allocations.
//!
//! Reuses [`LaidOutScene::visual_rect_of_with_overrides`] and [`StyleCascade::stacking_style`] so
//! transforms (`Transform2D`), virtualized `virtual_top_spacer`, rubber-band overscroll
//! (`compositor_scroll_shift`), sticky offsets, top-layer overlays, inherited `Visibility`,
//! `opacity`, `Display::None`, and live compositor [`HitOverrides`] match hit-testing and painting
//! 1:1.

use nativeview_abi::{
    compute_viewport_intersection, EventBatchBuf, LayoutEvent, NodeId, SurfaceId, TimestampUs,
    VisibilityEventInput, VisibilityOptions,
};
use nativeview_engine::{read_visibility_options, LayoutRect};
use nativeview_store::{ChangeSet, NodeStore, NvTable};
use nativeview_tables::tables::{Display, Layout as NvLayout, Overflow, Scroll, Visibility};

use crate::{StoreLayoutEngine, MAX_TREE_DEPTH};

use super::hit::HitOverrides;
use nativeview_tables::transform::affine_map_aabb;
use super::style_cascade::StyleCascade;
use super::LaidOutScene;

/// Per-`NodeId::index()` visibility tracking state (generation-safe against slot reuse), keyed by
/// `layout_commit_epoch` so repeated commit-time scans (`HeadlessBackend::commit_with` followed by
/// `SkiaBackend::push_changed_layout_events`) remain idempotent like [`super::events::ResizeTrackSlot`].
#[derive(Clone, Copy, Debug)]
pub(crate) struct VisibilityTrackSlot {
    pub(crate) node: NodeId,
    pub(crate) prev_visible: Option<bool>,
    pub(crate) prev_fired_once: bool,
    pub(crate) cur_visible: Option<bool>,
    pub(crate) cur_fired_once: bool,
    pub(crate) commit_epoch: u64,
}

impl VisibilityTrackSlot {
    pub(crate) const UNEMITTED: Self = Self {
        node: NodeId::NULL, prev_visible: None, prev_fired_once: false,
        cur_visible: None, cur_fired_once: false, commit_epoch: 0,
    };
}

pub(crate) fn prune_visibility_slot(
    vis_states: &mut [VisibilityTrackSlot],
    vis_nodes: &mut Vec<NodeId>,
    id: NodeId,
) {
    let idx = id.index();
    if idx < vis_states.len() && vis_states[idx].node != id {
        vis_states[idx] = VisibilityTrackSlot::UNEMITTED;
    }
    let mut i = 0;
    while i < vis_nodes.len() {
        let existing = vis_nodes[i];
        if existing.index() == idx && existing != id {
            vis_nodes.swap_remove(i);
        } else {
            i += 1;
        }
    }
}

pub(crate) fn on_visibility_node_created(
    vis_states: &mut [VisibilityTrackSlot],
    vis_nodes: &mut Vec<NodeId>,
    store: &NodeStore,
    id: NodeId,
) {
    prune_visibility_slot(vis_states, vis_nodes, id);
    let vis_bit = 1u32 << LayoutEvent::Visibility.event_id().raw();
    if store.is_live(id)
        && (store.node_events_mask(NvLayout::slot(), id) & vis_bit) != 0
        && !vis_nodes.contains(&id)
    {
        vis_nodes.push(id);
    }
}

pub(crate) fn on_visibility_listener_mask_changed(
    vis_states: &mut [VisibilityTrackSlot],
    vis_nodes: &mut Vec<NodeId>,
    id: NodeId,
    old_mask: u32,
    new_mask: u32,
) {
    let vis_bit = 1u32 << LayoutEvent::Visibility.event_id().raw();
    let idx = id.index();
    prune_visibility_slot(vis_states, vis_nodes, id);
    let bit_changed = ((old_mask ^ new_mask) & vis_bit) != 0;
    if bit_changed && idx < vis_states.len() {
        vis_states[idx] = VisibilityTrackSlot::UNEMITTED;
    }
    if (new_mask & vis_bit) != 0 {
        if !vis_nodes.contains(&id) {
            vis_nodes.push(id);
        }
    } else if bit_changed {
        if let Some(pos) = vis_nodes.iter().position(|&n| n == id) {
            vis_nodes.swap_remove(pos);
        }
    }
}

pub(crate) struct NoVisibilityOverrides;

impl HitOverrides for NoVisibilityOverrides {}

impl<L: StoreLayoutEngine> LaidOutScene<L> {
    /// Seeds `visibility_nodes` and resets `visibility_states` when adopting a store or resetting.
    pub(crate) fn seed_visibility_listeners(&mut self, store: &NodeStore) {
        self.visibility_nodes.clear();
        self.visibility_states.fill(VisibilityTrackSlot::UNEMITTED);
        let vis_bit = 1u32 << LayoutEvent::Visibility.event_id().raw();
        let slot = NvLayout::slot();
        for id in store.live_nodes() {
            if (store.node_events_mask(slot, id) & vis_bit) != 0 {
                self.visibility_nodes.push(id);
            }
        }
    }

    /// Invalidates cached visibility state for nodes whose visibility observer options changed.
    pub(crate) fn sync_visibility_observer_changes(&mut self, changes: &ChangeSet) {
        if self.visibility_states.is_empty() {
            return;
        }
        for &id in &changes.visibility_observer_dirty {
            let idx = id.index();
            if idx < self.visibility_states.len() {
                self.visibility_states[idx] = VisibilityTrackSlot::UNEMITTED;
            }
        }
    }

    /// Maps `local_clip` (in `node_id`'s own local border-box space, per
    /// [`HitOverrides::resolve_clip_rect`]) into surface coordinates using `node_id`'s border-box
    /// origin, sticky offset, live transform override, and ancestor scroll/overlay/transform chain.
    fn local_clip_to_surface_with_overrides(
        &self,
        store: &NodeStore,
        node_id: NodeId,
        local_clip: LayoutRect,
        ov: &impl HitOverrides,
    ) -> Option<LayoutRect> {
        if !local_clip.is_finite() {
            return None;
        }
        let cw = local_clip.width.max(0.0);
        let ch = local_clip.height.max(0.0);
        let (mut x0, mut y0, mut x1, mut y1);
        if let Some(p) = ov.promoted_rect(node_id) {
            (x0, y0, x1, y1) = (p.x + local_clip.x, p.y + local_clip.y, p.x + local_clip.x + cw, p.y + local_clip.y + ch);
            if let Some(tf) = ov.resolve_transform(node_id, self.effective_transform(store, node_id)) && !tf.is_identity() {
                (x0, y0, x1, y1) = affine_map_aabb(&tf.to_surface_matrix_2d(p.x, p.y, p.width, p.height), x0, y0, x1, y1);
            }
            return Some(LayoutRect { x: x0, y: y0, width: (x1 - x0).max(0.0), height: (y1 - y0).max(0.0) });
        }
        if let Some(ro) = self.overlays.get(node_id) {
            (x0, y0, x1, y1) = (ro.origin_x + local_clip.x, ro.origin_y + local_clip.y, ro.origin_x + local_clip.x + cw, ro.origin_y + local_clip.y + ch);
            if let Some(tf) = ov.resolve_transform(node_id, self.effective_transform(store, node_id)) && !tf.is_identity() {
                (x0, y0, x1, y1) = affine_map_aabb(&tf.to_surface_matrix_2d(ro.origin_x, ro.origin_y, ro.width, ro.height), x0, y0, x1, y1);
            }
            return Some(LayoutRect { x: x0, y: y0, width: (x1 - x0).max(0.0), height: (y1 - y0).max(0.0) });
        }
        let base_rect = ov.resolve_rect(node_id, self.layout.layout_of(node_id))?;
        let (own_sx, own_sy) = self.compute_sticky_delta(store, node_id);
        let (ox, oy) = (base_rect.x + own_sx, base_rect.y + own_sy);
        (x0, y0, x1, y1) = (ox + local_clip.x, oy + local_clip.y, ox + local_clip.x + cw, oy + local_clip.y + ch);
        if let Some(tf) = ov.resolve_transform(node_id, self.effective_transform(store, node_id)) && !tf.is_identity() {
            (x0, y0, x1, y1) = affine_map_aabb(&tf.to_surface_matrix_2d(ox, oy, base_rect.width, base_rect.height), x0, y0, x1, y1);
        }
        let mut ancestor = store.parent(node_id);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(pid) = ancestor else { break };
            let (sx, sy) = self.compositor_scroll_shift(store, pid);
            x0 -= sx; x1 -= sx; y0 -= sy; y1 -= sy;
            if let Some(ro) = self.overlays.get(pid) {
                if let Some(base) = ov.resolve_rect(pid, self.layout.layout_of(pid)) {
                    let (dx, dy) = (ro.origin_x - base.x, ro.origin_y - base.y);
                    x0 += dx; x1 += dx; y0 += dy; y1 += dy;
                }
                if let Some(tf) = ov.resolve_transform(pid, self.effective_transform(store, pid)) && !tf.is_identity() {
                    (x0, y0, x1, y1) = affine_map_aabb(&tf.to_surface_matrix_2d(ro.origin_x, ro.origin_y, ro.width, ro.height), x0, y0, x1, y1);
                }
                break;
            }
            let (stx, sty) = self.compute_sticky_delta(store, pid);
            x0 += stx; x1 += stx; y0 += sty; y1 += sty;
            if let Some(tf) = ov.resolve_transform(pid, self.effective_transform(store, pid)) && !tf.is_identity()
                && let Some(pr) = ov.resolve_rect(pid, self.layout.layout_of(pid))
            {
                (x0, y0, x1, y1) = affine_map_aabb(&tf.to_surface_matrix_2d(pr.x + stx, pr.y + sty, pr.width, pr.height), x0, y0, x1, y1);
            }
            ancestor = store.parent(pid).filter(|&p| p != pid);
        }
        Some(LayoutRect { x: x0, y: y0, width: (x1 - x0).max(0.0), height: (y1 - y0).max(0.0) })
    }

    /// Evaluates viewport intersection for `id` using effective cascaded style (`Display`,
    /// inherited `Visibility`, `opacity`, `Overflow`), full transformed + scrolled + sticky +
    /// overlay visual bounds (`visual_rect_of_with_overrides`), ancestor clipping containers,
    /// live [`HitOverrides`], and viewport expansion via `root_margin`.
    fn eval_node_visibility_with_overrides(
        &self,
        store: &NodeStore,
        id: NodeId,
        ov: &impl HitOverrides,
    ) -> (bool, f32, f32, f32) {
        if !store.is_live(id) || !store.is_connected(id) {
            return (false, 0.0, 0.0, 0.0);
        }
        let cascade = StyleCascade {
            responsive: &self.layout,
            interaction: Some(&self.interaction),
            inert: Some(&self.overlays),
        };
        let own_style = cascade.stacking_style(store, id);
        if own_style.display == Display::None || own_style.opacity <= 0.0 {
            return (false, 0.0, 0.0, 0.0);
        }
        // CSS `visibility` inherits: first explicit (non-`Inherit`) value along `id` -> ancestors wins.
        let mut resolved_vis = own_style.visibility.unwrap_or(Visibility::Inherit);
        if resolved_vis == Visibility::Hidden {
            return (false, 0.0, 0.0, 0.0);
        }

        let Some(full) = ov.promoted_rect(id).or_else(|| {
            self.visual_rect_of_with_overrides(
                store,
                id,
                |n, base| ov.resolve_transform(n, base),
                |n, base| ov.resolve_rect(n, base),
            )
        }) else {
            return (false, 0.0, 0.0, 0.0);
        };
        if !full.is_finite() {
            return (false, 0.0, 0.0, 0.0);
        }

        let full_w = full.width.max(0.0);
        let full_h = full.height.max(0.0);
        let mut vis_x0 = full.x;
        let mut vis_y0 = full.y;
        let mut vis_x1 = full.x + full_w;
        let mut vis_y1 = full.y + full_h;

        // Apply optional own live clip override (mapped from `id`'s local border-box space to surface space).
        if let Some((local_clip, _)) = ov.resolve_clip_rect(id)
            && let Some(clip) = self.local_clip_to_surface_with_overrides(store, id, local_clip, ov)
            && clip.is_finite()
        {
            vis_x0 = vis_x0.max(clip.x);
            vis_y0 = vis_y0.max(clip.y);
            vis_x1 = vis_x1.min(clip.x + clip.width.max(0.0));
            vis_y1 = vis_y1.min(clip.y + clip.height.max(0.0));
            if vis_x1 < vis_x0 || vis_y1 < vis_y0 {
                return (false, 0.0, 0.0, 0.0);
            }
        }

        // Walk ancestors up to root (or enclosing open top-layer overlay) to check `Display::None`,
        // `opacity <= 0`, inherited `Visibility`, overflow clipping, and live clip overrides.
        if self.overlays.get(id).is_none() && ov.promoted_rect(id).is_none() {
            let mut cur = store.parent(id).filter(|&p| p != id);
            for _ in 0..MAX_TREE_DEPTH {
                let Some(p) = cur else {
                    break;
                };
                if !store.is_live(p) {
                    return (false, 0.0, 0.0, 0.0);
                }
                let ps = cascade.stacking_style(store, p);
                if ps.display == Display::None || ps.opacity <= 0.0 {
                    return (false, 0.0, 0.0, 0.0);
                }
                if resolved_vis == Visibility::Inherit
                    && let Some(pv) = ps.visibility
                    && pv != Visibility::Inherit
                {
                    resolved_vis = pv;
                    if resolved_vis == Visibility::Hidden {
                        return (false, 0.0, 0.0, 0.0);
                    }
                }
                let has_scroll = store.has::<Scroll>(p);
                let clip_x = has_scroll
                    || ps.overflow_x.is_some_and(|o| o != Overflow::Visible)
                    || ps.has_clip_path;
                let clip_y = has_scroll
                    || ps.overflow_y.is_some_and(|o| o != Overflow::Visible)
                    || ps.has_clip_path;
                if (clip_x || clip_y)
                    && let Some(pr) = self.visual_rect_of_with_overrides(
                        store,
                        p,
                        |n, base| ov.resolve_transform(n, base),
                        |n, base| ov.resolve_rect(n, base),
                    )
                    && pr.is_finite()
                {
                    if clip_x {
                        vis_x0 = vis_x0.max(pr.x);
                        vis_x1 = vis_x1.min(pr.x + pr.width.max(0.0));
                    }
                    if clip_y {
                        vis_y0 = vis_y0.max(pr.y);
                        vis_y1 = vis_y1.min(pr.y + pr.height.max(0.0));
                    }
                    if vis_x1 < vis_x0 || vis_y1 < vis_y0 {
                        return (false, 0.0, 0.0, 0.0);
                    }
                }
                if let Some((local_clip, _)) = ov.resolve_clip_rect(p)
                    && let Some(clip) = self.local_clip_to_surface_with_overrides(store, p, local_clip, ov)
                    && clip.is_finite()
                {
                    vis_x0 = vis_x0.max(clip.x);
                    vis_y0 = vis_y0.max(clip.y);
                    vis_x1 = vis_x1.min(clip.x + clip.width.max(0.0));
                    vis_y1 = vis_y1.min(clip.y + clip.height.max(0.0));
                    if vis_x1 < vis_x0 || vis_y1 < vis_y0 {
                        return (false, 0.0, 0.0, 0.0);
                    }
                }
                if self.overlays.get(p).is_some() {
                    break;
                }
                cur = store.parent(p).filter(|&next| next != p);
            }
        }

        let opts = read_visibility_options(store, id);
        let vp = [0.0, 0.0, self.viewport.width.max(0.0), self.viewport.height.max(0.0)];
        let full_area = full_w * full_h;
        if full_area <= 0.0 {
            return compute_viewport_intersection(
                [vis_x0, vis_y0, (vis_x1 - vis_x0).max(0.0), (vis_y1 - vis_y0).max(0.0)],
                vp,
                opts.root_margin,
                opts.threshold,
            );
        }
        let clipped_w = vis_x1 - vis_x0;
        let clipped_h = vis_y1 - vis_y0;
        if clipped_w <= 0.0 || clipped_h <= 0.0 {
            return (false, 0.0, 0.0, 0.0);
        }
        let (vis_in_vp, _, iw, ih) = compute_viewport_intersection(
            [vis_x0, vis_y0, clipped_w, clipped_h],
            vp,
            opts.root_margin,
            0.0,
        );
        if !vis_in_vp || iw <= 0.0 || ih <= 0.0 {
            return (false, 0.0, 0.0, 0.0);
        }
        let ratio = ((iw * ih) / full_area).clamp(0.0, 1.0);
        let visible = VisibilityOptions::classify_intersection(
            true,
            full_w,
            full_h,
            iw,
            ih,
            ratio,
            opts.threshold,
        );
        (visible, ratio, iw, ih)
    }

    fn push_visibility_events_inner(
        &mut self, store: &NodeStore, surface: SurfaceId, timestamp: TimestampUs,
        ov: &impl HitOverrides, idempotent_for_commit: bool, out: &mut EventBatchBuf,
    ) -> usize {
        if !self.layout_listeners.has_active_of::<NvLayout>(LayoutEvent::Visibility) || self.visibility_nodes.is_empty() {
            return 0;
        }
        let cap = store.capacity();
        if self.visibility_states.len() < cap {
            self.visibility_states.resize(cap, VisibilityTrackSlot::UNEMITTED);
        }
        let commit_epoch = self.layout_commit_epoch;
        let stored_epoch = if idempotent_for_commit { commit_epoch } else { 0 };
        let (mut emitted, mut i) = (0usize, 0usize);
        while i < self.visibility_nodes.len() {
            let id = self.visibility_nodes[i];
            let idx = id.index();
            if !store.is_live(id) {
                self.visibility_nodes.swap_remove(i);
                if idx < self.visibility_states.len() && self.visibility_states[idx].node == id {
                    self.visibility_states[idx] = VisibilityTrackSlot::UNEMITTED;
                }
                continue;
            }
            i += 1;
            if idx >= self.visibility_states.len() {
                self.visibility_states.resize(idx + 1, VisibilityTrackSlot::UNEMITTED);
            }
            let slot = self.visibility_states[idx];
            let same_node = slot.node == id;
            let same_commit = idempotent_for_commit && same_node && commit_epoch != 0 && slot.commit_epoch == commit_epoch;
            let (base_visible, base_fired_once) = if !same_node { (None, false) }
                else if same_commit { (slot.prev_visible, slot.prev_fired_once) }
                else { (slot.cur_visible, slot.cur_fired_once) };
            let opts = read_visibility_options(store, id);
            if opts.once && base_fired_once { continue; }
            let (visible, ratio, vw, vh) = self.eval_node_visibility_with_overrides(store, id, ov);
            let initial = base_visible.is_none();
            if base_visible == Some(visible) {
                if same_commit {
                    self.visibility_states[idx].cur_visible = Some(visible);
                    self.visibility_states[idx].cur_fired_once = base_fired_once;
                }
                continue;
            }
            let fired_once = base_fired_once || (opts.once && visible);
            self.visibility_states[idx] = VisibilityTrackSlot {
                node: id, prev_visible: base_visible, prev_fired_once: base_fired_once,
                cur_visible: Some(visible), cur_fired_once: fired_once, commit_epoch: stored_epoch,
            };
            if opts.once && !visible { continue; }
            out.push_visibility(VisibilityEventInput {
                surface, node: id, timestamp, visible, ratio, visible_width: vw, visible_height: vh, initial,
            });
            emitted += 1;
        }
        emitted
    }

    /// Commit-time visibility scan idempotent within the current `layout_commit_epoch` (with overrides).
    #[inline]
    pub(crate) fn push_commit_visibility_events_with_overrides(
        &mut self, store: &NodeStore, surface: SurfaceId, timestamp: TimestampUs,
        ov: &impl HitOverrides, out: &mut EventBatchBuf,
    ) -> usize {
        self.push_visibility_events_inner(store, surface, timestamp, ov, true, out)
    }

    /// Commit-time visibility scan idempotent within the current `layout_commit_epoch`.
    #[inline]
    pub fn push_commit_visibility_events(
        &mut self, store: &NodeStore, surface: SurfaceId, timestamp: TimestampUs, out: &mut EventBatchBuf,
    ) -> usize {
        self.push_visibility_events_inner(store, surface, timestamp, &NoVisibilityOverrides, true, out)
    }

    /// Evaluates every live node subscribed to [`LayoutEvent::Visibility`] using live compositor
    /// [`HitOverrides`], appending events strictly on initial observation or visibility transitions.
    #[inline]
    pub fn push_visibility_events_with_overrides(
        &mut self, store: &NodeStore, surface: SurfaceId, timestamp: TimestampUs,
        ov: &impl HitOverrides, out: &mut EventBatchBuf,
    ) -> usize {
        self.push_visibility_events_inner(store, surface, timestamp, ov, false, out)
    }

    /// Evaluates every live node subscribed to [`LayoutEvent::Visibility`] and appends events
    /// strictly on initial observation or visibility enter/exit transitions (O(1) when unused).
    #[inline]
    pub fn push_visibility_events(
        &mut self, store: &NodeStore, surface: SurfaceId, timestamp: TimestampUs, out: &mut EventBatchBuf,
    ) -> usize {
        self.push_visibility_events_inner(store, surface, timestamp, &NoVisibilityOverrides, false, out)
    }
}

#[cfg(all(test, feature = "taffy"))]
#[path = "visibility_tests.rs"]
mod tests;
