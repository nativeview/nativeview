//! Query-container machinery of [`LayoutView`]: the active container frame, CSS Containment 3
//! size containment, O(1) responsive cache keys, and per-container scope records.

use std::cell::Ref;

use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::tables::{ContainerType, Display as NvDisplay};
use taffy::geometry::Size;
use taffy::style::{AvailableSpace, Contain};
use taffy::tree::{LayoutInput, LayoutOutput, RequestedAxis, RunMode, SizingMode};
use taffy::util::{MaybeResolve, ResolveOrZero};
use taffy::{
    CoreStyle, LayoutContainingBlock, LayoutPartialTree, TraversePartialTree,
    compute_cached_layout, compute_grid_layout, compute_hidden_layout,
    compute_leaf_layout, compute_oof_layout,
};

use super::super::boundary::BoundaryLayoutInfo;
use super::intrinsic::{
    compute_column_with_settled_width, dispatch_flexbox_with_style, needs_settled_width_pass,
};
use super::scope::{
    ActiveContainer, ContainerRecord, ContainerScope, PaddingBorder, container_name_key_of,
    scope_with_anchors,
};
use super::super::view::{LayoutView, ix};
use super::super::responsive::{
    ResolvedResponsiveStyle, env_hash, is_scroll_container_overflow, mix64,
    resolve_responsive_style,
};
use super::super::responsive::sync::{NodeStyleFlags, SUBTREE_CQ_UNIT, SUBTREE_VP_UNIT};

impl<'s> LayoutView<'s> {
    /// Container-query length basis `(cq_w, cq_h)` for `id`, falling back to viewport axes.
    #[inline(always)]
    pub(crate) fn cq_basis_of(&self, id: NodeId, is_root: bool) -> (f32, f32) {
        if is_root {
            return self.viewport;
        }
        let env = self.scope_for(id).env;
        (
            env.inline_pt.unwrap_or(self.viewport.0),
            env.size_pt.map_or(self.viewport.1, |(_, h)| h),
        )
    }

    /// `id`'s responsive overlay under its active scope, resolved once per scope and pass and
    /// returned as a shared `Ref` borrow from `id`'s dedicated `RefCell<RespMemo>` slot.
    pub(crate) fn resolved_responsive(&self, id: NodeId) -> Option<Ref<'s, ResolvedResponsiveStyle>> {
        let scope = self.scope_for(id);
        let slot = self.resp_memo_slot.get(id.index()).and_then(|s| s.index())?;
        let cell = self.resp_memo.get(slot)?;
        let key = env_hash(self.media_signature, mix64(self.resp_pass_gen, scope.chain));
        // Fast path: repeated reads of the same node under the same scope take only a shared borrow.
        {
            let r = cell.borrow();
            if r.0 == key {
                return Ref::filter_map(r, |m| m.1.as_ref()).ok();
            }
        }
        let resolved = resolve_responsive_style(
            self.store,
            id,
            &self.media_env,
            scope,
            Some(self.container_records),
            self.interaction,
        );
        *cell.borrow_mut() = (key, resolved);
        Ref::filter_map(cell.borrow(), |m| m.1.as_ref()).ok()
    }

    /// The container scope `id` resolves `@container` rules against right now: the active frame
    /// for boxes laid out under their flat-tree parent, the flat-tree ancestor's record for boxes
    /// a containing block or the top layer lays out (whichever algorithm reads their style).
    #[inline]
    pub(crate) fn scope_for(&self, id: NodeId) -> ContainerScope {
        if self.container_node_count == 0 && !self.has_anchor_fallbacks {
            return ContainerScope::default();
        }
        if self.active_container.owner != id && self.is_out_of_flow_candidate(id) {
            return scope_with_anchors(
                self.store,
                self.container_records,
                self.anchor_fallbacks,
                id,
            );
        }
        self.active_container.scope_for(id)
    }

    /// Whether Taffy may lay `id` out outside its flat-tree parent's layout: hoisted to the top
    /// layer, or `position: absolute | fixed` from its row or any `@media` / `@container` /
    /// state rule (precomputed [`NodeStyleFlags::OUT_OF_FLOW`]). O(1).
    #[inline]
    pub(crate) fn is_out_of_flow_candidate(&self, id: NodeId) -> bool {
        self.top_layer.is_hoisted(id)
            || self
                .style_flags
                .get(id.index())
                .is_some_and(|f| f.contains(NodeStyleFlags::OUT_OF_FLOW))
    }

    /// The scope `id`'s `@container` rules resolve against while `id` is an ancestor of the node
    /// being measured: its nearest container ancestor recorded its scope when it was entered in
    /// this very descent (O(depth), no stack scan).
    pub(crate) fn scope_seen_by(&self, id: NodeId) -> ContainerScope {
        if self.container_node_count == 0 && !self.has_anchor_fallbacks {
            return ContainerScope::default();
        }
        scope_with_anchors(
            self.store,
            self.container_records,
            self.anchor_fallbacks,
            id,
        )
    }

    /// O(1) cache key of a responsive subtree rooted at `id`: media signature + container chain
    /// (plus viewport/dvh/svh/lvh/env bits when viewport/calc units or uncontained CQ units are present).
    #[inline]
    pub(crate) fn responsive_cache_key(&self, id: NodeId) -> u64 {
        let scope = self.scope_for(id);
        let mut chain = scope.chain;
        let subtree_bits = self.subtree_has_responsive.get(id.index()).copied().unwrap_or(0);
        let has_vp = (subtree_bits & SUBTREE_VP_UNIT) != 0;
        let need_vp = has_vp
            || ((subtree_bits & SUBTREE_CQ_UNIT) != 0
                && (scope.env.inline_pt.is_none() || scope.env.size_pt.is_none()));
        if need_vp {
            let vw = u64::from(self.viewport.0.to_bits());
            let vh = u64::from(self.viewport.1.to_bits());
            chain = mix64(chain, vw | (vh << 32));
            if has_vp {
                let dvh = u64::from(self.calc_ctx.dvh.to_bits());
                let svh = u64::from(self.calc_ctx.svh.to_bits());
                let lvh = u64::from(self.calc_ctx.lvh.to_bits());
                let st = u64::from(self.calc_ctx.safe_top.to_bits());
                let sr = u64::from(self.calc_ctx.safe_right.to_bits());
                let sb = u64::from(self.calc_ctx.safe_bottom.to_bits());
                let sl = u64::from(self.calc_ctx.safe_left.to_bits());
                let kb = u64::from(self.calc_ctx.kb_bottom.to_bits());
                chain = mix64(chain, dvh | (svh << 32));
                chain = mix64(chain, lvh | (kb << 32));
                chain = mix64(chain, st | (sr << 32));
                chain = mix64(chain, sb | (sl << 32));
            }
        }
        env_hash(self.media_signature, chain)
    }

    /// Lays out an out-of-flow box under its flat-tree ancestor container's full scope (env and
    /// chain), never under its containing block's.
    pub(crate) fn compute_out_of_flow_child(
        &mut self,
        n: taffy::NodeId,
        inputs: LayoutInput,
    ) -> LayoutOutput {
        let scope = scope_with_anchors(
            self.store,
            self.container_records,
            self.anchor_fallbacks,
            self.id_of(n),
        );
        let saved = std::mem::replace(&mut self.active_container, ActiveContainer::detached(scope));
        let out = self.compute_child_layout_inner(n, inputs);
        self.active_container = saved;
        out
    }

    pub(crate) fn compute_child_layout_inner(
        &mut self,
        n: taffy::NodeId,
        inputs: LayoutInput,
    ) -> LayoutOutput {
        compute_cached_layout(self, n, inputs, |tree, n, mut inputs| {
            let id = tree.id_of(n);
            let original_inputs = inputs;
            let p_style = tree.style(n);
            if p_style.is_hidden() {
                if inputs.run_mode == RunMode::PerformLayout {
                    tree.container_records.clear_slot(id.index());
                }
                tree.clear_hoisted_children(n);
                return compute_hidden_layout(tree, n);
            }
            let display = p_style.effective_display();
            let p_ct = p_style.effective_container_type();
            let is_contents = ix(n) as u32 != tree.root_index && display == NvDisplay::Contents;
            let raw_has_children = !tree.box_children(n).is_empty();
            let leaf_hook_hidden_only = raw_has_children
                && !tree.measure_hooks.is_empty()
                && (tree.store.node_tables(id).raw() & tree.measure_hooks.registered_mask()) != 0
                && !nativeview_tables::tables::has_visual_children(tree.store, id);
            let has_children = raw_has_children && !leaf_hook_hidden_only;
            let boundary_definite = if !is_contents
                && ix(n) as u32 != tree.root_index
                && inputs.run_mode == RunMode::PerformLayout
                && !tree.dry_run
            {
                let sz = p_style.size();
                if p_ct == ContainerType::Size
                    && !sz.width.is_auto()
                    && !sz.height.is_auto()
                    && p_style.contain().contains(Contain::LAYOUT)
                {
                    true
                } else {
                    let (ox, oy) = p_style.effective_overflow();
                    let calc = |val, basis| tree.resolve_calc_value(val, basis);
                    is_scroll_container_overflow(ox)
                        && is_scroll_container_overflow(oy)
                        && !sz.width.is_auto()
                        && !sz.height.is_auto()
                        && sz
                            .width
                            .maybe_resolve(original_inputs.parent_size.width, calc)
                            .is_some()
                        && sz
                            .height
                            .maybe_resolve(original_inputs.parent_size.height, calc)
                            .is_some()
                }
            } else {
                false
            };

            let mut saved_active = None;
            let mut saved_record: Option<Option<ContainerRecord>> = None;
            if p_ct != ContainerType::Normal && !is_contents {
                let calc = |val, basis| tree.resolve_calc_value(val, basis);
                let contained =
                    compute_leaf_layout(inputs, &p_style, calc, |_, _| Size::ZERO);
                if inputs.run_mode == RunMode::ComputeSize
                    && (p_ct == ContainerType::Size
                        || (p_ct == ContainerType::InlineSize
                            && inputs.axis == RequestedAxis::Horizontal))
                {
                    return contained;
                }
                let pb = (p_style
                    .padding()
                    .resolve_or_zero(inputs.parent_size.width, calc)
                    + p_style
                        .border()
                        .resolve_or_zero(inputs.parent_size.width, calc))
                .sum_axes();
                let padding_border = PaddingBorder {
                    x: pb.width,
                    y: pb.height,
                };
                let enclosing = tree.scope_for(id);
                let name_key = container_name_key_of(tree.store, id);
                let cw = (contained.size.width - padding_border.x).max(0.0);
                let ch = if p_ct == ContainerType::Size {
                    (contained.size.height - padding_border.y).max(0.0)
                } else {
                    0.0
                };
                let mut inner = enclosing.nested(
                    id,
                    p_ct,
                    contained.size.width,
                    contained.size.height,
                    padding_border,
                    name_key,
                );
                if tree.has_anchor_fallbacks
                    && let Some(fb) = tree.anchor_fallbacks.and_then(|f| f.get(id))
                {
                    inner = inner.with_anchored_fallback(Some(fb));
                }
                inputs.known_dimensions.width = Some(contained.size.width);
                inputs.known_dimensions_are_definite.width = true;
                if p_ct == ContainerType::Size {
                    inputs.known_dimensions.height = Some(contained.size.height);
                    inputs.known_dimensions_are_definite.height = true;
                }
                // Recorded on every entry so ancestor lookups (`scope_seen_by`, out-of-flow
                // descendants, named `@container <name>`) read the scope of this very descent.
                // Speculative `ComputeSize` probes save/restore any prior committed record.
                if inputs.run_mode != RunMode::PerformLayout {
                    saved_record = Some(tree.container_records.get(id));
                }
                tree.container_records.set(
                    id,
                    ContainerRecord {
                        inner,
                        padding_border,
                        self_type: p_ct,
                        self_size: (cw, ch),
                        name_key,
                        parent_container: enclosing.nearest,
                    },
                );
                if has_children {
                    let entered = tree.active_container.entering(id, inner);
                    saved_active = Some(std::mem::replace(&mut tree.active_container, entered));
                }
            } else {
                if inputs.run_mode == RunMode::PerformLayout {
                    tree.container_records.clear_slot(id.index());
                }
                if tree.has_anchor_fallbacks
                    && !is_contents
                    && has_children
                    && let Some(fb) = tree.anchor_fallbacks.and_then(|f| f.get(id))
                {
                    let inner = tree.scope_for(id).with_anchored_fallback(Some(fb));
                    let entered = tree.active_container.entering(id, inner);
                    saved_active = Some(std::mem::replace(&mut tree.active_container, entered));
                }
            }

            let mut direct_oof_markers = false;
            let mut out = match (display, has_children) {
                (NvDisplay::None, _) => {
                    tree.clear_hoisted_children(n);
                    compute_hidden_layout(tree, n)
                }
                (NvDisplay::Grid, true) => {
                    drop(p_style);
                    let prev = (tree.parent_cross_indefinite, tree.flex_item_ctx);
                    (tree.parent_cross_indefinite, tree.flex_item_ctx) = (Size { width: false, height: false }, (Size::NONE, 0));
                    let grid_out = if super::super::subgrid::has_subgrid_child(tree, n) {
                        super::super::subgrid::compute_subgrid_grid_layout(tree, n, inputs)
                    } else {
                        compute_grid_layout(tree, n, inputs)
                    };
                    (tree.parent_cross_indefinite, tree.flex_item_ctx) = prev;
                    grid_out
                }
                (_, true) => {
                    let style_needs = needs_settled_width_pass(&p_style, inputs, |val, basis| {
                        tree.resolve_calc_value(val, basis)
                    });
                    if style_needs {
                        let own_ar = p_style.aspect_ratio().is_some();
                        drop(p_style);
                        if own_ar || super::intrinsic::subtree_has_width_dependent_height(tree, n) {
                            let (flex_out, direct) = compute_column_with_settled_width(tree, n, inputs);
                            direct_oof_markers = direct;
                            flex_out
                        } else {
                            let p_style = tree.style(n);
                            let (flex_out, direct) = dispatch_flexbox_with_style(tree, n, p_style, inputs);
                            direct_oof_markers = direct;
                            flex_out
                        }
                    } else {
                        let (flex_out, direct) = dispatch_flexbox_with_style(tree, n, p_style, inputs);
                        direct_oof_markers = direct;
                        flex_out
                    }
                }
                (_, false) => {
                    if leaf_hook_hidden_only && inputs.run_mode == RunMode::PerformLayout {
                        // Zero layout boxes of Display::None children before running the leaf hook.
                        let count = tree.child_count(n);
                        for i in 0..count {
                            let cid = tree.get_child_id(n, i);
                            let _ = compute_hidden_layout(tree, cid);
                        }
                    }
                    tree.clear_hoisted_children(n);
                    if tree.paragraphs.has_placeholders(id) {
                        drop(p_style);
                        let prev = (tree.parent_cross_indefinite, tree.flex_item_ctx);
                        (tree.parent_cross_indefinite, tree.flex_item_ctx) = (Size { width: false, height: false }, (Size::NONE, 0));
                        let ph_out = compute_placeholder_paragraph_layout(tree, n, id, inputs);
                        (tree.parent_cross_indefinite, tree.flex_item_ctx) = prev;
                        ph_out
                    } else {
                        super::super::style::compute_leaf_with_baseline(tree, n, p_style, inputs)
                    }
                }
            };
            if let Some(saved) = saved_active {
                tree.active_container = saved;
            }
            if let Some(prev) = saved_record {
                match prev {
                    Some(rec) => tree.container_records.set(id, rec),
                    None => tree.container_records.clear_slot(id.index()),
                }
            }
            if inputs.run_mode == RunMode::PerformLayout && !tree.dry_run {
                let prev = (tree.parent_cross_indefinite, tree.flex_item_ctx);
                (tree.parent_cross_indefinite, tree.flex_item_ctx) = (Size { width: false, height: false }, (Size::NONE, 0));
                compute_oof_layout(tree, n, &mut out);
                (tree.parent_cross_indefinite, tree.flex_item_ctx) = prev;
                if direct_oof_markers { super::super::flex1d::marker::layout_direct_outside_markers(tree, n, &mut out); }
                let flags = tree.style_flags.get(id.index()).copied().unwrap_or(NodeStyleFlags::empty());
                if flags.contains(NodeStyleFlags::LIST_MARKER) { tree.flex_scratch.last_marker_baseline = out.baselines.first.map(|b| (id, b)); }
                if flags.contains(NodeStyleFlags::LIST_ITEM) { super::super::style::align_outside_list_markers(tree, n, original_inputs.parent_size.width, &out); }
                if let Some(br) = tree.boundary_records.as_deref_mut() {
                    if boundary_definite {
                        let mut rec = br.get(id).unwrap_or_default();
                        rec.layout = BoundaryLayoutInfo {
                            parent_size: original_inputs.parent_size,
                            available_space: original_inputs.available_space,
                            known_dimensions: original_inputs.known_dimensions,
                            known_dimensions_are_definite: original_inputs
                                .known_dimensions_are_definite,
                            sizing_mode: original_inputs.sizing_mode,
                            baselines: out.baselines,
                            oof_escaped: !out.oof_candidates.is_empty(),
                            definite_size: true,
                        };
                        rec.layout_valid = true;
                        br.set(id, rec);
                    } else {
                        br.clear_slot(id.index());
                    }
                }
            }
            out
        })
    }
}

/// Two-phase Taffy layout for a paragraph root containing inline embedded widget boxes
/// (`Display::InlineBlock` / `Display::InlineFlex` / `TextRunFlags::PLACEHOLDER`):
/// 1. Lays out each placeholder widget box at its intrinsic content size (bounded by paragraph width).
/// 2. Runs `TextMeasurer::layout_paragraph_placeholders` with exact widget outer dimensions.
/// 3. During `RunMode::PerformLayout`, writes each widget's border-box `(x, y)` relative to the
///    paragraph's border box so rounding, painting, and hit-testing align identically across hosts.
fn compute_placeholder_paragraph_layout(
    tree: &mut LayoutView<'_>,
    n: taffy::NodeId,
    id: NodeId,
    inputs: LayoutInput,
) -> LayoutOutput {
    use nativeview_abi::{NvTextParagraphView, TextRunFlags};
    use taffy::geometry::Line;

    let (pb_left, pb_top, pb_w, _pb_h) = {
        let st = tree.style(n);
        let calc = |val, basis| tree.resolve_calc_value(val, basis);
        let pad = st.padding().resolve_or_zero(inputs.parent_size.width, calc);
        let brd = st.border().resolve_or_zero(inputs.parent_size.width, calc);
        (pad.left + brd.left, pad.top + brd.top, pad.left + pad.right + brd.left + brd.right, pad.top + pad.bottom + brd.top + brd.bottom)
    };
    let avail_content_w = inputs.known_dimensions.width.map(|w| (w - pb_w).max(0.0)).or(match inputs.available_space.width {
        AvailableSpace::Definite(w) => Some((w - pb_w).max(0.0)),
        _ => None,
    });
    let widget_avail_w = avail_content_w.map_or(AvailableSpace::MaxContent, AvailableSpace::Definite);

    let mut scratch = tree
        .placeholder_scratch
        .as_deref_mut()
        .and_then(Vec::pop)
        .unwrap_or_default();
    scratch.ids.clear();
    if let Some(v) = tree.paragraphs.layout_paragraph_view(tree.store, id) {
        for r in crate::paragraph::measure::paragraph_runs(&v) {
            if r.run_flags.contains(TextRunFlags::PLACEHOLDER) {
                scratch.ids.push(r.node_id);
            }
        }
    }

    scratch.metrics.clear();
    for &wid in &scratch.ids {
        if !tree.store.is_live(wid) { continue; }
        let wt = super::super::view::tid_from_nv(wid);
        let margins = {
            let ws = tree.style(wt);
            ws.margin().resolve_or_zero(avail_content_w, |val, basis| tree.resolve_calc_value(val, basis))
        };
        let child_out = tree.compute_child_layout(wt, LayoutInput {
            run_mode: inputs.run_mode,
            sizing_mode: SizingMode::InherentSize,
            axis: RequestedAxis::Both,
            known_dimensions: Size::NONE,
            known_dimensions_are_definite: Size { width: false, height: false },
            available_space: Size { width: widget_avail_w, height: AvailableSpace::MaxContent },
            parent_size: Size { width: avail_content_w, height: None },
            vertical_margins_are_collapsible: Line::FALSE,
        });
        let bw = if child_out.size.width.is_finite() && child_out.size.width >= 0.0 { child_out.size.width } else { 0.0 };
        let bh = if child_out.size.height.is_finite() && child_out.size.height >= 0.0 { child_out.size.height } else { 0.0 };
        let (ml, mr) = (if margins.left.is_finite() { margins.left } else { 0.0 }, if margins.right.is_finite() { margins.right } else { 0.0 });
        let (mt, mb) = (if margins.top.is_finite() { margins.top } else { 0.0 }, if margins.bottom.is_finite() { margins.bottom } else { 0.0 });
        let (ow, oh) = ((bw + ml + mr).max(0.0), (bh + mt + mb).max(0.0));
        if inputs.run_mode == RunMode::PerformLayout && !tree.dry_run {
            let wi = wid.index();
            if wi < tree.boxes.len() {
                tree.boxes[wi] = super::super::UnroundedBox { x: f32::NAN, y: f32::NAN, w: bw, h: bh };
            }
            if let Some(meta) = tree.placeholder_meta.as_deref_mut()
                && wi < meta.len()
            {
                meta[wi] = super::super::view::PlaceholderBoxMeta {
                    outer_w: ow, outer_h: oh, logical_x: f32::NAN, logical_y: f32::NAN,
                };
            }
        }
        scratch.metrics.push((wid, ow, oh, ml, mt));
    }

    scratch.placements.clear();
    let mut first_b: Option<f32> = None;
    let mut out = {
        let p_style = tree.style(n);
        let ro: &LayoutView<'_> = tree;
        let metrics = &scratch.metrics;
        let patched_runs = &mut scratch.patched_runs;
        let placements = &mut scratch.placements;
        compute_leaf_layout(
            inputs,
            &p_style,
            |val, basis| ro.resolve_calc_value(val, basis),
            |known, available| {
                let Some(base_view) = ro.paragraphs.layout_paragraph_view(ro.store, id) else {
                    return Size::ZERO;
                };
                patched_runs.clear();
                patched_runs.extend_from_slice(crate::paragraph::measure::paragraph_runs(&base_view));
                let mut m_idx = 0usize;
                for run in patched_runs.iter_mut() {
                    if run.run_flags.contains(TextRunFlags::PLACEHOLDER)
                        && let Some(&(_, ow, oh, _, _)) = metrics
                            .get(m_idx)
                            .filter(|&&(nid, ..)| nid == run.node_id)
                    {
                        run.font_size = ow;
                        run.line_height = oh;
                        m_idx += 1;
                    }
                }
                let patched_view = NvTextParagraphView {
                    runs: nativeview_abi::slab_ptr(patched_runs),
                    run_count: patched_runs.len() as u32,
                    ..base_view
                };
                let clamp_non_neg = |v: f32| if v.is_finite() && v >= 0.0 { v } else { 0.0 };
                let max_width = match (known.width, available.width) {
                    (Some(_), AvailableSpace::Definite(content)) => Some(clamp_non_neg(content)),
                    (Some(w), _) => Some(clamp_non_neg(w)),
                    (None, AvailableSpace::Definite(w)) => Some(clamp_non_neg(w)),
                    (None, AvailableSpace::MinContent) => Some(0.0),
                    (None, AvailableSpace::MaxContent) => None,
                };
                let (mw, mh) = ro.measurer.layout_paragraph_placeholders(
                    &patched_view,
                    max_width,
                    placements,
                );
                first_b = crate::paragraph::measure::default_paragraph_first_baseline(&patched_view, mh);
                Size {
                    width: known.width.map_or(clamp_non_neg(mw), clamp_non_neg),
                    height: known.height.map_or(clamp_non_neg(mh), clamp_non_neg),
                }
            },
        )
    };
    if let Some(fb) = first_b && !tree.style(n).contain().suppresses_baseline() {
        out.baselines.first = Some(pb_top + fb);
    }

    if inputs.run_mode == RunMode::PerformLayout && !tree.dry_run {
        scratch.metrics.sort_unstable_by_key(|&(nid, ..)| nid);
        for pl in &scratch.placements {
            let wi = pl.node_id.index();
            if wi < tree.boxes.len() {
                let (ml, mt) = scratch
                    .metrics
                    .binary_search_by_key(&pl.node_id, |&(nid, ..)| nid)
                    .ok()
                    .map_or((0.0, 0.0), |k| (scratch.metrics[k].3, scratch.metrics[k].4));
                let (lx, ly) = (pb_left + pl.x + ml, pb_top + pl.y + mt);
                tree.boxes[wi].x = lx;
                tree.boxes[wi].y = ly;
                if let Some(meta) = tree.placeholder_meta.as_deref_mut() && wi < meta.len() {
                    meta[wi].logical_x = lx;
                    meta[wi].logical_y = ly;
                }
            }
        }
    }
    if let Some(pool) = tree.placeholder_scratch.as_deref_mut() {
        pool.push(scratch);
    }
    out
}

impl super::super::TaffyStoreLayout {
    pub(in crate::taffy_store) fn sync_placeholder_run_sizes(&mut self, store: &NodeStore) {
        use nativeview_abi::{TextRunFlags, NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS};
        let span_count = self.paragraphs.spans().len();
        if (0..span_count).all(|i| (self.paragraphs.spans()[i].flags & NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS) == 0) { return; }
        let mut sizes = core::mem::take(&mut self.placeholder_sizes_scratch);
        for si in 0..span_count {
            let span = self.paragraphs.spans()[si];
            if (span.flags & NV_PARAGRAPH_FLAG_HAS_PLACEHOLDERS) == 0 { continue; }
            let pid = span.owner_node_id;
            sizes.clear();
            if let Some(view) = self.paragraphs.layout_paragraph_view(store, pid) {
                for run in crate::paragraph::measure::paragraph_runs(&view) {
                    let (wid, wi) = (run.node_id, run.node_id.index());
                    if !run.run_flags.contains(TextRunFlags::PLACEHOLDER) || wi >= self.placeholder_meta.len() || !store.is_live(wid) { continue; }
                    let m = self.placeholder_meta[wi];
                    sizes.push((wid, m.outer_w, m.outer_h));
                }
            }
            if !sizes.is_empty() { let _ = self.paragraphs.update_placeholder_sizes(pid, &sizes); }
        }
        self.placeholder_sizes_scratch = sizes;
    }

    pub(in crate::taffy_store) fn reconcile_placeholder_text_overflow(
        &mut self,
        store: &NodeStore,
        interaction: Option<&nativeview_engine::InteractionTracker>,
        hide_clipped_rects: bool,
    ) {
        let mut roots = core::mem::take(&mut self.reconcile_roots_scratch);
        roots.clear();
        {
            let cascade = crate::scene::StyleCascade { responsive: &*self, interaction, inert: None };
            for (slot, pid) in self.paragraphs.text_overflow_roots() {
                if !self.paragraphs.has_placeholders(pid) { continue; }
                let (_, _, w) = cascade.paragraph_content_box(store, pid, self.last_viewport.map(|(_, vw, _)| vw), |n| {
                    self.boxes.get(n.index()).map(|b| b.w)
                });
                roots.push((slot, w));
            }
        }
        if !roots.is_empty() {
            self.paragraphs.apply_text_overflow(store, &*self.measurer, &roots);
            for &(slot, cw) in &roots {
                if let Some(span) = self.paragraphs.spans().get(slot as usize) {
                    self.sync_ellipsis_placeholder_shift_for(store, span.owner_node_id, cw.max(0.0));
                }
            }
            if hide_clipped_rects { self.reconcile_clipped_placeholders(store); }
        }
        self.reconcile_roots_scratch = roots;
    }
}
