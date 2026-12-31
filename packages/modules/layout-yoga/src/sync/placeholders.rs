//! Clipped inline placeholder reconciliation, rect collection, and post-layout state-inset
//! refresh for [`YogaLayoutEngine`].

use nativeview_engine::{InteractionTracker, LayoutRect};
use nativeview_layout::MAX_TREE_DEPTH;
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::Layout;

use crate::ffi::{
    nv_yg_config_set_point_scale_factor, nv_yg_node_calculate_layout, nv_yg_node_get_layout_rect,
};
use crate::measure::ActiveYogaMeasureScope;
use crate::real::YogaLayoutEngine;
use crate::responsive::display_env_of;

impl YogaLayoutEngine {
    pub(crate) fn collect_rects(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        viewport_w: f32,
        interaction: Option<&InteractionTracker>,
    ) {
        self.collect_rects_from(store, root, None, viewport_w, interaction);
    }

    pub(crate) fn collect_rects_from(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        root_rect_override: Option<LayoutRect>,
        viewport_w: f32,
        interaction: Option<&InteractionTracker>,
    ) {
        self.rect_stack.clear();
        let initial_hidden = root_rect_override.is_some()
            && self.nodes.get(&root).is_some_and(|e| e.committed_hidden || e.is_display_none);
        self.rect_stack.push((root, 0.0, 0.0, 0, initial_hidden));
        let mut places = core::mem::take(&mut self.ph_scratch.places);
        while let Some((id, origin_x, origin_y, depth, ancestor_hidden)) = self.rect_stack.pop() {
            if depth > MAX_TREE_DEPTH || store.is_inline(id) { continue; }
            let Some(entry) = self.nodes.get_mut(&id) else { continue };
            let hidden = ancestor_hidden || entry.is_display_none;
            entry.committed_hidden = hidden;
            let (rect, child_ox, child_oy) = if hidden {
                (LayoutRect::default(), origin_x, origin_y)
            } else if depth == 0 && let Some(ov) = root_rect_override {
                (ov, ov.x, ov.y)
            } else if entry.is_display_contents {
                (LayoutRect { x: origin_x, y: origin_y, width: 0.0, height: 0.0 }, origin_x, origin_y)
            } else {
                // SAFETY: `entry.yg_node` is a live owned Yoga node after `calculate_layout`.
                let raw = unsafe { nv_yg_node_get_layout_rect(entry.yg_node) };
                let rect = LayoutRect { x: origin_x + raw.x, y: origin_y + raw.y, width: raw.width, height: raw.height };
                (rect, rect.x, rect.y)
            };
            self.computed_rects.insert(id, rect);
            if depth < MAX_TREE_DEPTH && !store.is_inline_context_root(id) {
                if !hidden && root_rect_override.is_none() && id == root && !self.hoisted_overlays.is_empty() {
                    for &ov in self.hoisted_overlays.iter().rev() {
                        if store.is_live(ov) && !store.is_inline(ov) {
                            self.rect_stack.push((ov, child_ox, child_oy, depth + 1, false));
                        }
                    }
                }
                for &child in store.children(id).iter().rev() {
                    if !store.is_inline(child) && !self.nodes.get(&child).is_some_and(|e| e.is_hoisted_overlay) {
                        self.rect_stack.push((child, child_ox, child_oy, depth + 1, hidden));
                    }
                }
            } else if depth < MAX_TREE_DEPTH && self.paragraphs.has_placeholders(id) {
                if hidden {
                    store.for_each_box_child_rev(id, |wid| {
                        if store.is_live(wid) && !self.nodes.get(&wid).is_some_and(|e| e.is_hoisted_overlay) {
                            self.rect_stack.push((wid, child_ox, child_oy, depth + 1, true));
                        }
                    });
                    continue;
                }
                let cb_w = self.containing_block_width_laid_out(store, id, viewport_w, interaction);
                let (pb_l, pb_t, pb_r, pb_b) = {
                    let env = display_env_of(&self.resp, interaction);
                    nativeview_layout::StyleCascade { responsive: &env, interaction, inert: None }
                        .paragraph_content_insets(store, id, cb_w)
                };
                if let Some(e) = self.nodes.get_mut(&id) { e.content_insets = (pb_l, pb_t, pb_r, pb_b); }
                if let Some(view) = self.paragraphs.layout_paragraph_view(store, id) {
                    let content_w = (rect.width - pb_l - pb_r).max(0.0);
                    places.clear();
                    let _ = self.text_measurer.layout_paragraph_placeholders(&view, Some(content_w), &mut places);
                    for pl in &places {
                        let wid = pl.node_id;
                        if !store.is_live(wid) || self.nodes.get(&wid).is_some_and(|e| e.is_hoisted_overlay) { continue; }
                        let (ml, mr, mt, mb) = widget_margins_yoga(store, wid, content_w);
                        let w_rect = LayoutRect {
                            x: rect.x + pb_l + pl.x + ml, y: rect.y + pb_t + pl.y + mt,
                            width: (pl.width - ml - mr).max(0.0), height: (pl.height - mt - mb).max(0.0),
                        };
                        self.computed_rects.insert(wid, w_rect);
                        for &gc in store.children(wid).iter().rev() {
                            if !store.is_inline(gc) && !self.nodes.get(&gc).is_some_and(|e| e.is_hoisted_overlay) {
                                self.rect_stack.push((gc, w_rect.x, w_rect.y, depth + 2, false));
                            }
                        }
                    }
                }
            }
        }
        self.ph_scratch.places = places;
    }

    pub(crate) fn reconcile_clipped_placeholders_impl(&mut self, store: &NodeStore) {
        use nativeview_abi::{TextRunFlags, NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS};
        let mut ordered_spans = core::mem::take(&mut self.ph_scratch.ordered_spans);
        ordered_spans.clear();
        for (si, span) in self.paragraphs.spans().iter().enumerate() {
            if (span.flags & NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS) == 0 { continue; }
            let (mut depth, mut cur) = (0u16, store.parent(span.owner_node_id));
            while let Some(p) = cur {
                depth = depth.saturating_add(1);
                if depth as usize >= MAX_TREE_DEPTH { break; }
                cur = store.parent(p).filter(|&gp| gp != p);
            }
            ordered_spans.push((depth, si));
        }
        if ordered_spans.is_empty() {
            self.ph_scratch.ordered_spans = ordered_spans;
            return;
        }
        ordered_spans.sort_unstable_by_key(|&(d, _)| d);
        let mut stack = core::mem::take(&mut self.ph_scratch.trans_stack);
        let mut vis_ids = core::mem::take(&mut self.ph_scratch.vis_ids);
        let mut places = core::mem::take(&mut self.ph_scratch.places);
        let mut nested_places = core::mem::take(&mut self.ph_scratch.nested_places);
        let push_box_descendants = |parent: NodeId, out: &mut Vec<NodeId>, top_layer: &nativeview_layout::TopLayerIndex, nodes: &std::collections::HashMap<NodeId, crate::measure::YogaNodeEntry>| {
            if store.is_inline_context_root(parent) {
                store.for_each_box_child_rev(parent, |gc| {
                    if !top_layer.is_hoisted(gc) && !store.is_out_of_flow(gc) && !nodes.get(&gc).is_some_and(|e| e.is_hoisted_overlay) {
                        out.push(gc);
                    }
                });
            } else {
                for &gc in store.children(parent).iter().rev() {
                    if !store.is_inline(gc) && !top_layer.is_hoisted(gc) && !store.is_out_of_flow(gc) && !nodes.get(&gc).is_some_and(|e| e.is_hoisted_overlay) {
                        out.push(gc);
                    }
                }
            }
        };
        for &(_, si) in &ordered_spans {
            let pid = self.paragraphs.spans()[si].owner_node_id;
            let Some(&p_rect) = self.computed_rects.get(&pid) else { continue };
            let para_hidden = self.nodes.get(&pid).is_some_and(|e| e.committed_hidden || e.is_display_none);
            let visible = self.paragraphs.paragraph_runs_slice(pid);
            vis_ids.clear();
            if !para_hidden {
                for r in visible {
                    if r.run_flags.contains(TextRunFlags::PLACEHOLDER) { vis_ids.push(r.node_id); }
                }
                vis_ids.sort_unstable();
            }
            let (mut clipped_any, mut restored_any) = (false, false);
            stack.clear();
            store.for_each_box_child_rev(pid, |child| {
                if self.top_layer.is_hoisted(child) || store.is_out_of_flow(child)
                    || self.nodes.get(&child).is_some_and(|e| e.is_hoisted_overlay)
                { return; }
                let vis = !para_hidden && vis_ids.binary_search(&child).is_ok();
                if !vis { clipped_any = true; stack.push(child); }
                else if self.computed_rects.get(&child).is_none_or(|r| *r == LayoutRect::default()) { restored_any = true; }
            });
            if clipped_any {
                while let Some(nid) = stack.pop() {
                    self.computed_rects.insert(nid, LayoutRect::default());
                    push_box_descendants(nid, &mut stack, &self.top_layer, &self.nodes);
                }
            }
            let painted_view = self.paragraphs.paragraph_view(store, pid);
            let layout_view = self.paragraphs.layout_paragraph_view(store, pid);
            let truncated = matches!((&layout_view, &painted_view), (Some(lv), Some(pv)) if lv.runs != pv.runs || lv.run_count != pv.run_count);
            if restored_any || (!para_hidden && truncated) {
                let (pb_l, pb_t, content_w) = self.paragraphs.last_overflow_content_box(pid).unwrap_or_else(|| {
                    let (l, t, r) = self.nodes.get(&pid).map(|e| (e.content_insets.0, e.content_insets.1, e.content_insets.2)).unwrap_or_else(|| {
                        let cb_w = self.containing_block_width_laid_out(store, pid, self.last_pass.map_or(p_rect.width, |(_, vw, _, _)| vw), None);
                        let (l, t, r, _) = paragraph_content_insets_yoga(&self.resp, store, pid, cb_w, None);
                        (l, t, r)
                    });
                    (l, t, (p_rect.width - l - r).max(0.0))
                });
                if let Some(view) = painted_view.or(layout_view) {
                    places.clear();
                    let _ = self.text_measurer.layout_paragraph_placeholders(&view, Some(content_w), &mut places);
                    for pl in &places {
                        if vis_ids.binary_search(&pl.node_id).is_err() { continue; }
                        let (ml, mr, mt, mb) = widget_margins_yoga(store, pl.node_id, content_w);
                        let w_rect = LayoutRect {
                            x: p_rect.x + pb_l + pl.x + ml, y: p_rect.y + pb_t + pl.y + mt,
                            width: (pl.width - ml - mr).max(0.0), height: (pl.height - mt - mb).max(0.0),
                        };
                        let prev = self.computed_rects.insert(pl.node_id, w_rect);
                        if let Some(pr) = prev && pr != LayoutRect::default() {
                            let (dx, dy) = (w_rect.x - pr.x, w_rect.y - pr.y);
                            if dx != 0.0 || dy != 0.0 {
                                stack.clear();
                                push_box_descendants(pl.node_id, &mut stack, &self.top_layer, &self.nodes);
                                while let Some(nid) = stack.pop() {
                                    if let Some(r) = self.computed_rects.get_mut(&nid) && *r != LayoutRect::default() {
                                        r.x += dx; r.y += dy;
                                    }
                                    push_box_descendants(nid, &mut stack, &self.top_layer, &self.nodes);
                                }
                            }
                            continue;
                        }
                        self.rect_stack.clear();
                        stack.clear();
                        push_box_descendants(pl.node_id, &mut stack, &self.top_layer, &self.nodes);
                        for &gc in &stack { self.rect_stack.push((gc, w_rect.x, w_rect.y, 1, false)); }
                        while let Some((id, ox, oy, depth, ancestor_hidden)) = self.rect_stack.pop() {
                            if depth > MAX_TREE_DEPTH || store.is_inline(id) { continue; }
                            let Some(entry) = self.nodes.get(&id) else { continue };
                            let hidden = ancestor_hidden || entry.is_display_none;
                            let (r, cx, cy) = if hidden {
                                (LayoutRect::default(), ox, oy)
                            } else if entry.is_display_contents {
                                (LayoutRect { x: ox, y: oy, width: 0.0, height: 0.0 }, ox, oy)
                            } else {
                                // SAFETY: `entry.yg_node` is a live owned Yoga node.
                                let raw = unsafe { nv_yg_node_get_layout_rect(entry.yg_node) };
                                let rr = LayoutRect { x: ox + raw.x, y: oy + raw.y, width: raw.width, height: raw.height };
                                (rr, rr.x, rr.y)
                            };
                            self.computed_rects.insert(id, r);
                            if depth < MAX_TREE_DEPTH && !store.is_inline_context_root(id) {
                                for &gc in store.children(id).iter().rev() {
                                    if !store.is_inline(gc) && !self.top_layer.is_hoisted(gc)
                                        && !store.is_out_of_flow(gc) && !self.nodes.get(&gc).is_some_and(|e| e.is_hoisted_overlay)
                                    { self.rect_stack.push((gc, cx, cy, depth + 1, hidden)); }
                                }
                            } else if depth < MAX_TREE_DEPTH && !hidden && self.paragraphs.has_placeholders(id)
                                && let Some(nv) = self.paragraphs.paragraph_view(store, id).or_else(|| self.paragraphs.layout_paragraph_view(store, id))
                            {
                                let (npl, npt, ncw) = self.paragraphs.last_overflow_content_box(id).unwrap_or_else(|| {
                                    let (l, t, r_in) = self.nodes.get(&id).map(|e| (e.content_insets.0, e.content_insets.1, e.content_insets.2)).unwrap_or_else(|| {
                                        let cb_w = self.containing_block_width_laid_out(store, id, self.last_pass.map_or(r.width, |(_, vw, _, _)| vw), None);
                                        let (l, t, r_in, _) = paragraph_content_insets_yoga(&self.resp, store, id, cb_w, None);
                                        (l, t, r_in)
                                    });
                                    (l, t, (r.width - l - r_in).max(0.0))
                                });
                                nested_places.clear();
                                let _ = self.text_measurer.layout_paragraph_placeholders(&nv, Some(ncw), &mut nested_places);
                                for npl_item in &nested_places {
                                    let wid = npl_item.node_id;
                                    if !store.is_live(wid) || self.top_layer.is_hoisted(wid) || self.nodes.get(&wid).is_some_and(|e| e.is_hoisted_overlay) { continue; }
                                    let (nml, nmr, nmt, nmb) = widget_margins_yoga(store, wid, ncw);
                                    let nr = LayoutRect {
                                        x: r.x + npl + npl_item.x + nml, y: r.y + npt + npl_item.y + nmt,
                                        width: (npl_item.width - nml - nmr).max(0.0), height: (npl_item.height - nmt - nmb).max(0.0),
                                    };
                                    self.computed_rects.insert(wid, nr);
                                    stack.clear();
                                    push_box_descendants(wid, &mut stack, &self.top_layer, &self.nodes);
                                    for &gc in &stack { self.rect_stack.push((gc, nr.x, nr.y, depth + 2, false)); }
                                }
                            }
                        }
                    }
                }
            }
        }
        self.ph_scratch.ordered_spans = ordered_spans;
        self.ph_scratch.trans_stack = stack;
        self.ph_scratch.vis_ids = vis_ids;
        self.ph_scratch.places = places;
        self.ph_scratch.nested_places = nested_places;
    }

    /// Re-evaluates active state insets and base percentage padding against laid-out containing-block content widths.
    pub(crate) fn refresh_active_state_insets_after_layout(
        &mut self, store: &NodeStore, viewport_w: f32, interaction: Option<&InteractionTracker>,
    ) -> bool {
        let mut cands = core::mem::take(&mut self.ph_scratch.avail_chain);
        cands.clear();
        for (&id, entry) in &self.nodes {
            if !store.is_live(id) { continue; }
            let has_base_pct = entry.state_insets.is_none()
                && store.try_row::<Layout>(id).is_some_and(|l| {
                    l.padding_left().is_percent() || l.padding_right().is_percent()
                        || l.padding_top().is_percent() || l.padding_bottom().is_percent()
                });
            let has_resp_pct = entry.state_insets.is_none()
                && self.resp.active()
                && (entry.resolved_pct_insets.is_some()
                    || self.resolve_node_responsive(store, id, interaction).is_some_and(|r| {
                        let l = store.row_from_words::<Layout>(&r.layout_words);
                        l.padding_left().is_percent()
                            || l.padding_right().is_percent()
                            || l.padding_top().is_percent()
                            || l.padding_bottom().is_percent()
                    }));
            if (interaction.is_some() && entry.state_insets.is_some()) || has_base_pct || has_resp_pct {
                cands.push(id);
            }
        }
        if cands.is_empty() { self.ph_scratch.avail_chain = cands; return false; }
        let mut dirty = core::mem::take(&mut self.ph_scratch.wids);
        dirty.clear();
        for &id in &cands {
            let basis = self.containing_block_width_laid_out(store, id, viewport_w, interaction);
            let next = {
                let env = display_env_of(&self.resp, interaction);
                nativeview_layout::StyleCascade { responsive: &env, interaction, inert: None }
                    .paragraph_content_insets(store, id, basis)
            };
            if let Some(entry) = self.nodes.get_mut(&id) {
                if entry.state_insets.is_some() {
                    if entry.state_insets != Some(next) { entry.state_insets = Some(next); dirty.push(id); }
                } else if entry.resolved_pct_insets != Some(next) {
                    entry.resolved_pct_insets = Some(next);
                    entry.content_insets = next;
                    dirty.push(id);
                }
            }
        }
        let changed = !dirty.is_empty();
        for &id in &dirty {
            self.sync_node_props_with_interaction(store, id, 0, interaction);
            self.mark_paragraph_dirty(id);
        }
        (self.ph_scratch.avail_chain, self.ph_scratch.wids) = (cands, dirty);
        changed
    }

    pub(crate) fn prelayout_placeholder_widgets(
        &mut self,
        store: &NodeStore,
        root_avail_w: f32,
        scale: f32,
        use_laid_out_para_width: bool,
    ) -> bool {
        self.prelayout_placeholder_widgets_with_interaction(
            store, root_avail_w, scale, use_laid_out_para_width, None,
        )
    }

    pub(crate) fn prelayout_placeholder_widgets_with_interaction(
        &mut self,
        store: &NodeStore,
        root_avail_w: f32,
        scale: f32,
        use_laid_out_para_width: bool,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        use nativeview_abi::{NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS, TextRunFlags};
        let mut roots = core::mem::take(&mut self.ph_scratch.prelayout_roots);
        roots.clear();
        for s in self.paragraphs.spans() {
            if (s.flags & NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS) == 0 { continue; }
            let (mut d, mut cur) = (0usize, store.parent(s.owner_node_id));
            while let Some(p) = cur { d += 1; if d >= MAX_TREE_DEPTH { break; } cur = store.parent(p).filter(|&gp| gp != p); }
            roots.push((d, s.owner_node_id));
        }
        if roots.is_empty() { self.ph_scratch.prelayout_roots = roots; return false; }
        roots.sort_unstable_by_key(|a| std::cmp::Reverse(a.0));
        let (mut avail_chain, mut wids, mut sizes) = (
            core::mem::take(&mut self.ph_scratch.avail_chain),
            core::mem::take(&mut self.ph_scratch.wids),
            core::mem::take(&mut self.ph_scratch.sizes),
        );
        let mut any_changed = false;
        for &(_, pid) in &roots {
            let avail_w = if use_laid_out_para_width && let Some(p_yg) = self.nodes.get(&pid).map(|e| e.yg_node) {
                // SAFETY: `p_yg` is a live owned Yoga node already laid out in the initial pass.
                let pr = unsafe { nv_yg_node_get_layout_rect(p_yg) };
                if pr.width.is_finite() && pr.width > 0.0 {
                    let cb_w = self.containing_block_width_laid_out(store, pid, root_avail_w, interaction);
                    let (pl, _, pr_in, _) = paragraph_content_insets_yoga(&self.resp, store, pid, cb_w, interaction);
                    (pr.width - pl - pr_in).max(0.0)
                } else { paragraph_avail_width_yoga(&self.resp, store, pid, self.active_root, root_avail_w, interaction, &mut avail_chain) }
            } else { paragraph_avail_width_yoga(&self.resp, store, pid, self.active_root, root_avail_w, interaction, &mut avail_chain) };
            wids.clear();
            if let Some(v) = self.paragraphs.layout_paragraph_view(store, pid) {
                for r in nativeview_layout::paragraph_runs(&v) {
                    if r.run_flags.contains(TextRunFlags::PLACEHOLDER) { wids.push(r.node_id); }
                }
            }
            sizes.clear();
            {
                let _scope = ActiveYogaMeasureScope::enter(
                    store, &self.paragraphs, &*self.text_measurer,
                    &self.measure_hooks, &self.resolved_text, &self.resolved_rtl,
                    &self.indef_row_leaves, &self.top_layer, &self.resp, interaction,
                    self.active_root, self.root_width_is_fit_content, &self.measurer_panicked,
                );
                for &wid in &wids {
                    if !store.is_live(wid) { continue; }
                    let Some(&yg) = self.nodes.get(&wid).map(|e| &e.yg_node) else { continue };
                    // SAFETY: `self.config` and `yg` are live owned Yoga handles; `_scope` stays active.
                    let raw = unsafe {
                        nv_yg_config_set_point_scale_factor(self.config, scale);
                        nv_yg_node_calculate_layout(yg, avail_w, f32::NAN);
                        nv_yg_node_get_layout_rect(yg)
                    };
                    let (ml, mr, mt, mb) = widget_margins_yoga(store, wid, avail_w);
                    sizes.push((wid, (raw.width.max(0.0) + ml + mr).max(0.0), (raw.height.max(0.0) + mt + mb).max(0.0)));
                }
            }
            if self.paragraphs.update_placeholder_sizes(pid, &sizes) {
                self.mark_paragraph_dirty(pid);
                any_changed = true;
            }
        }
        (self.ph_scratch.prelayout_roots, self.ph_scratch.avail_chain, self.ph_scratch.wids, self.ph_scratch.sizes) = (roots, avail_chain, wids, sizes);
        any_changed
    }
}

#[inline]
fn yoga_len_px(len: nativeview_store::Length, basis: f32) -> f32 {
    if len.is_points() && len.value().is_finite() { len.value() }
    else if len.is_percent() && len.value().is_finite() && basis.is_finite() { len.value() * 0.01 * basis }
    else { 0.0 }
}

pub(crate) fn widget_margins_yoga(store: &NodeStore, wid: NodeId, basis: f32) -> (f32, f32, f32, f32) {
    store.try_row::<Layout>(wid).map_or((0.0, 0.0, 0.0, 0.0), |l| {
        (yoga_len_px(l.margin_left(), basis), yoga_len_px(l.margin_right(), basis),
         yoga_len_px(l.margin_top(), basis), yoga_len_px(l.margin_bottom(), basis))
    })
}

pub(crate) fn paragraph_content_insets_yoga(
    resp: &crate::responsive::YogaResponsiveState,
    store: &NodeStore,
    pid: NodeId,
    basis: f32,
    interaction: Option<&InteractionTracker>,
) -> (f32, f32, f32, f32) {
    let env = display_env_of(resp, interaction);
    nativeview_layout::StyleCascade { responsive: &env, interaction, inert: None }
        .paragraph_content_insets(store, pid, basis)
}

fn paragraph_avail_width_yoga(
    resp: &crate::responsive::YogaResponsiveState,
    store: &NodeStore,
    pid: NodeId,
    root: NodeId,
    root_w: f32,
    interaction: Option<&InteractionTracker>,
    chain: &mut Vec<NodeId>,
) -> f32 {
    chain.clear();
    let mut cur = Some(pid);
    for _ in 0..=MAX_TREE_DEPTH {
        let Some(n) = cur else { break };
        chain.push(n);
        if n == root { break; }
        cur = store.parent(n).filter(|&p| p != n);
    }
    let mut w = root_w;
    for &n in chain.iter().rev() {
        let cb_w = w;
        if let Some(l) = store.try_row::<Layout>(n) {
            let (lw, mw) = (yoga_len_px(l.width(), cb_w), yoga_len_px(l.max_width(), cb_w));
            if lw > 0.0 { w = if w.is_finite() { w.min(lw) } else { lw }; }
            if mw > 0.0 { w = if w.is_finite() { w.min(mw) } else { mw }; }
        }
        let (pl, _, pr, _) = paragraph_content_insets_yoga(resp, store, n, cb_w, interaction);
        if w.is_finite() { w = (w - pl - pr).max(0.0); }
    }
    w
}
