//! Query-container machinery of [`LayoutView`]: the active container frame, CSS Containment 3
//! size containment, O(1) responsive cache keys, and per-container scope records.

use std::cell::Ref;

use nativeview_store::NodeId;
use nativeview_tables::tables::{ContainerType, Display as NvDisplay};
use taffy::geometry::Size;
use taffy::style::Contain;
use taffy::tree::{LayoutInput, LayoutOutput, RequestedAxis, RunMode};
use taffy::util::{MaybeResolve, ResolveOrZero};
use taffy::{
    CoreStyle, LayoutContainingBlock, LayoutPartialTree, TraversePartialTree,
    compute_cached_layout, compute_flexbox_layout, compute_grid_layout, compute_hidden_layout,
    compute_leaf_layout, compute_oof_layout,
};

use super::super::boundary::BoundaryLayoutInfo;
use super::super::flex1d::{Flex1dEntry, prepare_simple_flex_1d, try_compute_simple_flex_1d};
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

            let mut out = match (display, has_children) {
                (NvDisplay::None, _) => {
                    tree.clear_hoisted_children(n);
                    compute_hidden_layout(tree, n)
                }
                (NvDisplay::Grid, true) => {
                    drop(p_style);
                    if super::super::subgrid::has_subgrid_child(tree, n) {
                        super::super::subgrid::compute_subgrid_grid_layout(tree, n, inputs)
                    } else {
                        compute_grid_layout(tree, n, inputs)
                    }
                }
                (_, true) => {
                    let allow_fast = {
                        #[cfg(test)]
                        {
                            !tree.force_taffy_flexbox
                        }
                        #[cfg(not(test))]
                        {
                            true
                        }
                    };
                    let prepared = allow_fast
                        .then(|| {
                            prepare_simple_flex_1d(&p_style, inputs, |val, basis| {
                                tree.resolve_calc_value(val, basis)
                            })
                        })
                        .flatten();
                    drop(p_style);
                    match prepared {
                        Some(Flex1dEntry::ShortCircuit(out)) => {
                            #[cfg(test)]
                            {
                                *tree.flex1d_hits += 1;
                            }
                            out
                        }
                        Some(Flex1dEntry::Run(header)) => {
                            if let Some(fast_out) =
                                try_compute_simple_flex_1d(tree, n, inputs, header)
                            {
                                fast_out
                            } else {
                                compute_flexbox_layout(tree, n, inputs)
                            }
                        }
                        None => compute_flexbox_layout(tree, n, inputs),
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
                    let ro: &Self = tree;
                    compute_leaf_layout(
                        inputs,
                        &p_style,
                        |val, basis| ro.resolve_calc_value(val, basis),
                        |k, a| ro.measure(n, k, a, inputs.parent_size.width),
                    )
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
                compute_oof_layout(tree, n, &mut out);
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
