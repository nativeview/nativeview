//! Post-layout in-tree element anchoring (`Responsive::anchor_target` + `anchor-scope: all` +
//! `anchor-fill`) and `Overlay::size_match` localized subtree relayout for [`YogaLayoutEngine`].

use nativeview_engine::{InteractionTracker, LayoutRect, Viewport};
use nativeview_layout::overlay::{
    PositionOptions, Rect, Size, Viewport as OverlayViewport, compute_overlay_position,
};
use nativeview_layout::{
    MAX_TREE_DEPTH, is_ancestor_of, is_scroll_container, round_to_pixel_grid,
    sanitize_scale_factor,
};
use nativeview_store::{NodeId, NodeStore, NvTable, TableStorage};
use nativeview_tables::tables::{
    AnchorFlags, Display, Layout as NvLayout, Position as NvPosition, Responsive, TopLayerState,
};

use crate::ffi::{
    NvYogaLayoutProps, nv_yg_config_set_point_scale_factor, nv_yg_node_apply_layout,
    nv_yg_node_calculate_layout, nv_yg_node_get_layout_rect,
};
use crate::measure::ActiveYogaMeasureScope;
use crate::real::YogaLayoutEngine;

const MAX_ANCHOR_CHAIN_DEPTH: usize = 8;

/// Target geometry and viewport parameters for localized Yoga subtree relayout.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SubtreeRelayoutRequest {
    pub(crate) id: NodeId,
    pub(crate) origin_x: f32,
    pub(crate) origin_y: f32,
    pub(crate) known_w: Option<f32>,
    pub(crate) known_h: Option<f32>,
    pub(crate) viewport: Viewport,
}

impl YogaLayoutEngine {
    #[inline]
    pub(crate) fn has_live_in_tree_anchors(&self, store: &NodeStore) -> bool {
        let Some(TableStorage {
            owners, row_count, ..
        }) = store.table_storage(Responsive::slot())
        else {
            return false;
        };
        owners.iter().take(row_count).any(|&nid| {
            !nid.is_null()
                && store.is_connected(nid)
                && store
                    .try_row::<Responsive>(nid)
                    .is_some_and(|r| r.has_anchor_target())
        })
    }

    fn is_eligible_in_tree_anchor(&self, store: &NodeStore, nid: NodeId) -> bool {
        if nid.is_null()
            || !store.is_connected(nid)
            || store.is_inline(nid)
            || self.top_layer.is_hoisted(nid)
            || !self.computed_rects.contains_key(&nid)
        {
            return false;
        }
        if !store
            .try_row::<Responsive>(nid)
            .is_some_and(|r| r.has_anchor_target())
        {
            return false;
        }
        let layout = store.try_row::<NvLayout>(nid);
        let pos = layout.as_ref().map_or(NvPosition::Static, |l| l.position());
        let disp = layout.as_ref().map_or(Display::Flex, |l| l.display());
        matches!(pos, NvPosition::Absolute | NvPosition::Fixed)
            && !matches!(disp, Display::None | Display::Contents)
    }

    fn is_anchor_visible(&self, store: &NodeStore, anchor_id: NodeId) -> bool {
        if !self.computed_rects.contains_key(&anchor_id) {
            return false;
        }
        let mut cur = Some(anchor_id);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(nid) = cur else { break };
            if self.top_layer.state(nid) == TopLayerState::Hidden
                || store
                    .try_row::<NvLayout>(nid)
                    .is_some_and(|l| l.display() == Display::None)
            {
                return false;
            }
            cur = store.parent(nid).filter(|&p| p != nid);
        }
        true
    }

    /// Re-lays out a single Yoga subtree `req.id` with optional matched `(known_w, known_h)` while
    /// preserving its origin `(origin_x, origin_y)`, then restores author Yoga props.
    pub(crate) fn relayout_subtree_with_size(
        &mut self,
        store: &NodeStore,
        req: SubtreeRelayoutRequest,
    ) -> Option<(f32, f32)> {
        let SubtreeRelayoutRequest {
            id,
            origin_x,
            origin_y,
            known_w,
            known_h,
            viewport,
        } = req;
        let yg = self.nodes.get(&id)?.yg_node;
        let layout = store.try_row::<NvLayout>(id);
        let mut props = layout.as_ref().map_or(
            NvYogaLayoutProps {
                flex_shrink: 1.0,
                ..Default::default()
            },
            NvYogaLayoutProps::from_store_layout,
        );
        if let Some(w) = known_w {
            props.width_tag = 1;
            props.width_val = w;
        }
        if let Some(h) = known_h {
            props.height_tag = 1;
            props.height_val = h;
        }
        let avail_w = known_w.unwrap_or(viewport.width);
        let avail_h = known_h.unwrap_or(viewport.height);
        {
            let _scope = ActiveYogaMeasureScope::enter(
                store,
                &self.paragraphs,
                &*self.text_measurer,
                &self.measure_hooks,
                &self.resolved_text,
                &self.measurer_panicked,
            );
            let scale = sanitize_scale_factor(viewport.scale_factor);
            // SAFETY: `self.config` and `yg` are live owned Yoga handles; `_scope` stays live
            // across `nv_yg_node_calculate_layout`.
            unsafe {
                nv_yg_config_set_point_scale_factor(self.config, scale);
                nv_yg_node_apply_layout(yg, &props);
                nv_yg_node_calculate_layout(yg, avail_w, avail_h);
            }
        }
        // SAFETY: `yg` is a live owned Yoga node after `calculate_layout`.
        let raw = unsafe { nv_yg_node_get_layout_rect(yg) };
        let (out_w, out_h) = (raw.width, raw.height);
        self.collect_subtree_rects_at(store, id, origin_x, origin_y, out_w, out_h);
        // Restore author layout props so subsequent full passes do not keep matched overrides.
        self.sync_node_props(store, id, 0);
        Some((out_w, out_h))
    }

    fn collect_subtree_rects_at(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        origin_x: f32,
        origin_y: f32,
        root_w: f32,
        root_h: f32,
    ) {
        self.computed_rects.insert(
            root,
            LayoutRect {
                x: origin_x,
                y: origin_y,
                width: root_w,
                height: root_h,
            },
        );
        if store.is_inline_context_root(root) {
            return;
        }
        self.rect_stack.clear();
        for &child in store.children(root).iter().rev() {
            if !store.is_inline(child)
                && !self.nodes.get(&child).is_some_and(|e| e.is_hoisted_overlay)
            {
                self.rect_stack.push((child, origin_x, origin_y, 1));
            }
        }
        while let Some((id, ox, oy, depth)) = self.rect_stack.pop() {
            if depth > MAX_TREE_DEPTH || store.is_inline(id) {
                continue;
            }
            let Some(entry) = self.nodes.get(&id) else {
                continue;
            };
            let (rect, cox, coy) = if entry.is_display_contents {
                (LayoutRect { x: ox, y: oy, width: 0.0, height: 0.0 }, ox, oy)
            } else {
                // SAFETY: `entry.yg_node` is a live owned Yoga node.
                let raw = unsafe { nv_yg_node_get_layout_rect(entry.yg_node) };
                let r = LayoutRect {
                    x: ox + raw.x,
                    y: oy + raw.y,
                    width: raw.width,
                    height: raw.height,
                };
                (r, r.x, r.y)
            };
            self.computed_rects.insert(id, rect);
            if depth < MAX_TREE_DEPTH && !store.is_inline_context_root(id) {
                for &child in store.children(id).iter().rev() {
                    if !store.is_inline(child)
                        && !self.nodes.get(&child).is_some_and(|e| e.is_hoisted_overlay)
                    {
                        self.rect_stack.push((child, cox, coy, depth + 1));
                    }
                }
            }
        }
    }

    fn translate_subtree_rects(&mut self, store: &NodeStore, root: NodeId, dx: f32, dy: f32) {
        let mut stack = Vec::new();
        stack.extend_from_slice(store.children(root));
        while let Some(nid) = stack.pop() {
            if !store.is_live(nid)
                || store.is_inline(nid)
                || self.top_layer.is_hoisted(nid)
                || self.is_eligible_in_tree_anchor(store, nid)
            {
                continue;
            }
            if let Some(r) = self.computed_rects.get_mut(&nid) {
                r.x += dx;
                r.y += dy;
            }
            if !store.is_inline_context_root(nid) {
                stack.extend_from_slice(store.children(nid));
            }
        }
    }

    /// Resolves in-tree anchored elements (`Responsive::anchor_target`) post-layout in Yoga.
    pub(crate) fn resolve_in_tree_anchors_with_scene(
        &mut self,
        store: &NodeStore,
        viewport: Viewport,
        _interaction: Option<&InteractionTracker>,
        scroll_offset: &dyn Fn(NodeId) -> (f32, f32),
        fixed_visual_rects: &[(NodeId, LayoutRect)],
    ) -> bool {
        if !self.has_live_in_tree_anchors(store) {
            self.has_in_tree_anchors = false;
            return false;
        }
        self.has_in_tree_anchors = true;
        let mut list = Vec::new();
        if let Some(TableStorage {
            owners, row_count, ..
        }) = store.table_storage(Responsive::slot())
        {
            for &nid in owners.iter().take(row_count) {
                if self.is_eligible_in_tree_anchor(store, nid) {
                    list.push(nid);
                }
            }
        }
        if list.is_empty() {
            return false;
        }
        let mut index = core::mem::take(&mut self.anchor_index);
        index.rebuild_named(store);
        let mut marks = vec![0u8; store.capacity()];
        let mut any_updated = false;
        for &id in &list {
            any_updated |= self.resolve_one_yoga_anchor(
                store,
                viewport,
                scroll_offset,
                fixed_visual_rects,
                &mut index,
                &mut marks,
                id,
                0,
            );
        }
        self.anchor_index = index;
        any_updated
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_one_yoga_anchor(
        &mut self,
        store: &NodeStore,
        viewport: Viewport,
        scroll_offset: &dyn Fn(NodeId) -> (f32, f32),
        fixed_visual_rects: &[(NodeId, LayoutRect)],
        index: &mut nativeview_layout::AnchorIndex,
        marks: &mut [u8],
        id: NodeId,
        depth: usize,
    ) -> bool {
        let idx = id.index();
        if idx >= marks.len()
            || marks[idx] != 0
            || depth >= MAX_ANCHOR_CHAIN_DEPTH
            || !self.is_eligible_in_tree_anchor(store, id)
        {
            return false;
        }
        marks[idx] = 1; // visiting
        let Some(resp) = store.try_row::<Responsive>(id) else {
            marks[idx] = 2;
            return false;
        };
        let Some(anchor_id) = index.lookup_scoped(store, id, resp.anchor_target(), true) else {
            marks[idx] = 2;
            return false;
        };
        if anchor_id == id || is_ancestor_of(store, id, anchor_id) {
            marks[idx] = 2;
            return false;
        }
        let mut updated = false;
        if self.is_eligible_in_tree_anchor(store, anchor_id) {
            updated |= self.resolve_one_yoga_anchor(
                store,
                viewport,
                scroll_offset,
                fixed_visual_rects,
                index,
                marks,
                anchor_id,
                depth + 1,
            );
        }
        if !self.is_anchor_visible(store, anchor_id) {
            marks[idx] = 2;
            return updated;
        }
        let is_fixed = store
            .try_row::<NvLayout>(id)
            .is_some_and(|l| l.position() == NvPosition::Fixed);
        let ar = if is_fixed {
            fixed_visual_rects
                .iter()
                .find(|&&(nid, _)| nid == anchor_id)
                .map_or(self.computed_rects[&anchor_id], |&(_, r)| r)
        } else {
            self.computed_rects[&anchor_id]
        };
        let cur = self.computed_rects[&id];
        let size_match = resp.anchor_size_match();
        let kw = size_match.matches_width().then_some(ar.width);
        let kh = size_match.matches_height().then_some(ar.height);
        let size_changed = kw.is_some_and(|w| (w - cur.width).abs() > 1e-3)
            || kh.is_some_and(|h| (h - cur.height).abs() > 1e-3);
        let has_children = !store.is_inline_context_root(id) && !store.children(id).is_empty();
        let is_text = store.is_inline_context_root(id);
        let mut did_relayout = false;
        let (final_w, final_h) = if size_changed
            && (has_children || is_text || (kw.is_some() != kh.is_some()))
            && let Some(sz) = self.relayout_subtree_with_size(
                store,
                SubtreeRelayoutRequest {
                    id,
                    origin_x: cur.x,
                    origin_y: cur.y,
                    known_w: kw,
                    known_h: kh,
                    viewport,
                },
            )
        {
            did_relayout = true;
            sz
        } else {
            (kw.unwrap_or(cur.width), kh.unwrap_or(cur.height))
        };

        let (clip_x, clip_y, clip_w, clip_h) = if is_fixed {
            (0.0, 0.0, viewport.width, viewport.height)
        } else {
            let mut cur_anc = store.parent(id).filter(|&p| p != id);
            let mut bounds = (0.0, 0.0, viewport.width, viewport.height);
            for _ in 0..MAX_TREE_DEPTH {
                let Some(anc) = cur_anc else { break };
                if is_scroll_container(store, anc)
                    && let Some(&sr) = self.computed_rects.get(&anc)
                {
                    let (sx, sy) = scroll_offset(anc);
                    bounds = (sr.x + sx, sr.y + sy, sr.width, sr.height);
                    break;
                }
                cur_anc = store.parent(anc).filter(|&p| p != anc);
            }
            bounds
        };

        let (new_x, new_y) = match resp.anchor_placement().adjacent() {
            None => (ar.x, ar.y),
            Some(ov_pl) => {
                let flags = resp.anchor_flags();
                let opts = PositionOptions {
                    placement: ov_pl,
                    offset: if resp.anchor_offset_px().is_finite() {
                        resp.anchor_offset_px()
                    } else {
                        0.0
                    },
                    viewport_padding: 0.0,
                    flip: flags.contains(AnchorFlags::FLIP),
                    shift: flags.contains(AnchorFlags::SHIFT),
                    auto_size: false,
                    fallback_placements: Vec::new(),
                };
                let computed = compute_overlay_position(
                    Rect::new(ar.x - clip_x, ar.y - clip_y, ar.width, ar.height),
                    Size::new(final_w, final_h),
                    OverlayViewport::new(clip_w, clip_h),
                    &opts,
                );
                let scale = sanitize_scale_factor(viewport.scale_factor);
                (
                    round_to_pixel_grid(computed.x + clip_x, scale),
                    round_to_pixel_grid(computed.y + clip_y, scale),
                )
            }
        };
        let dx = new_x - cur.x;
        let dy = new_y - cur.y;
        let rect_changed = dx.abs() > 1e-3
            || dy.abs() > 1e-3
            || (final_w - cur.width).abs() > 1e-3
            || (final_h - cur.height).abs() > 1e-3
            || did_relayout;
        self.computed_rects.insert(
            id,
            LayoutRect {
                x: new_x,
                y: new_y,
                width: final_w,
                height: final_h,
            },
        );
        if (dx.abs() > 1e-3 || dy.abs() > 1e-3) && has_children {
            self.translate_subtree_rects(store, id, dx, dy);
        } else if did_relayout && has_children {
            // Subtree rects already placed at `(cur.x, cur.y)`; if origin didn't move, done.
        }
        marks[idx] = 2;
        updated || rect_changed
    }
}
