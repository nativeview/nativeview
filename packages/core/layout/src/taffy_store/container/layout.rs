//! Query-container machinery of [`LayoutView`]: the active container frame, CSS Containment 3
//! size containment, O(1) responsive cache keys, and per-container scope records.

use std::cell::Ref;

use nativeview_store::NodeId;
use nativeview_tables::container::ContainerEnv;
use nativeview_tables::tables::{ContainerType, Display as NvDisplay};
use taffy::geometry::Size;
use taffy::style::Contain;
use taffy::tree::{LayoutInput, LayoutOutput, RequestedAxis, RunMode};
use taffy::util::ResolveOrZero;
use taffy::{
    CoreStyle, LayoutContainingBlock, compute_cached_layout, compute_flexbox_layout,
    compute_grid_layout, compute_hidden_layout, compute_leaf_layout, compute_oof_layout,
};

use super::super::boundary::BoundaryLayoutInfo;
use super::scope::{
    ActiveContainer, ContainerRecord, ContainerScope, PaddingBorder, scope_of,
};
use super::super::layout_view::{LayoutView, ix};
use super::super::responsive::{
    ResolvedResponsiveStyle, container_env_hash, env_hash, resolve_responsive_style,
};
use super::super::responsive::sync::NodeStyleFlags;

impl<'s> LayoutView<'s> {
    /// `id`'s responsive overlay under its active env, resolved once per env and pass and
    /// returned as a shared `Ref` borrow from `id`'s dedicated `RefCell<RespMemo>` slot.
    pub(crate) fn resolved_responsive(&self, id: NodeId) -> Option<Ref<'s, ResolvedResponsiveStyle>> {
        let cenv = self.scope_for(id).env;
        let slot = self.resp_memo_slot.get(id.index()).and_then(|s| s.index())?;
        let cell = self.resp_memo.get(slot)?;
        let key = env_hash(
            self.media_signature,
            container_env_hash(self.resp_pass_gen, cenv),
        );
        // Fast path: repeated reads of the same node under the same env take only a shared borrow.
        {
            let r = cell.borrow();
            if r.0 == key {
                return Ref::filter_map(r, |m| m.1.as_ref()).ok();
            }
        }
        let resolved = resolve_responsive_style(self.store, id, &self.media_env, cenv);
        *cell.borrow_mut() = (key, resolved);
        Ref::filter_map(cell.borrow(), |m| m.1.as_ref()).ok()
    }

    /// The container scope `id` resolves `@container` rules against right now: the active frame
    /// for boxes laid out under their flat-tree parent, the flat-tree ancestor's record for boxes
    /// a containing block or the top layer lays out (whichever algorithm reads their style).
    #[inline]
    pub(crate) fn scope_for(&self, id: NodeId) -> ContainerScope {
        if self.container_node_count == 0 {
            return ContainerScope::default();
        }
        if self.active_container.owner != id && self.is_out_of_flow_candidate(id) {
            return scope_of(self.store, self.container_records, id);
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

    /// The env `id`'s `@container` rules resolve against while `id` is an ancestor of the node
    /// being measured: its nearest container ancestor recorded its scope when it was entered in
    /// this very descent (O(depth), no stack scan).
    pub(crate) fn env_seen_by(&self, id: NodeId) -> ContainerEnv {
        if self.container_node_count == 0 {
            return ContainerEnv::NONE;
        }
        scope_of(self.store, self.container_records, id).env
    }

    /// O(1) cache key of a responsive subtree rooted at `id`: media signature + container chain.
    #[inline]
    pub(crate) fn responsive_cache_key(&self, id: NodeId) -> u64 {
        env_hash(self.media_signature, self.scope_for(id).chain)
    }

    /// Lays out an out-of-flow box under its flat-tree ancestor container's full scope (env and
    /// chain), never under its containing block's.
    pub(crate) fn compute_out_of_flow_child(
        &mut self,
        n: taffy::NodeId,
        inputs: LayoutInput,
    ) -> LayoutOutput {
        let scope = scope_of(self.store, self.container_records, self.id_of(n));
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
                    if let Some(br) = tree.boundary_records.as_deref_mut() {
                        br.clear_slot(id.index());
                    }
                }
                tree.clear_hoisted_children(n);
                return compute_hidden_layout(tree, n);
            }
            let display = p_style.effective_display();
            let p_ct = p_style.effective_container_type();
            let is_contents = ix(n) as u32 != tree.root_index && display == NvDisplay::Contents;
            let has_children = !tree.box_children(n).is_empty();
            let boundary_definite = if p_ct == ContainerType::Size
                && !is_contents
                && ix(n) as u32 != tree.root_index
                && inputs.run_mode == RunMode::PerformLayout
                && !tree.dry_run
            {
                let sz = p_style.size();
                !sz.width.is_auto()
                    && !sz.height.is_auto()
                    && p_style.contain().contains(Contain::LAYOUT)
            } else {
                false
            };

            let mut saved_active = None;
            if p_ct != ContainerType::Normal && !is_contents {
                let contained =
                    compute_leaf_layout(inputs, &p_style, |_, _| 0.0, |_, _| Size::ZERO);
                if inputs.run_mode == RunMode::ComputeSize
                    && (p_ct == ContainerType::Size
                        || (p_ct == ContainerType::InlineSize
                            && inputs.axis == RequestedAxis::Horizontal))
                {
                    return contained;
                }
                let no_calc = |_, _| 0.0;
                let pb = (p_style
                    .padding()
                    .resolve_or_zero(inputs.parent_size.width, no_calc)
                    + p_style
                        .border()
                        .resolve_or_zero(inputs.parent_size.width, no_calc))
                .sum_axes();
                let padding_border = PaddingBorder {
                    x: pb.width,
                    y: pb.height,
                };
                let inner = tree.scope_for(id).nested(
                    p_ct,
                    contained.size.width,
                    contained.size.height,
                    padding_border,
                );
                inputs.known_dimensions.width = Some(contained.size.width);
                inputs.known_dimensions_are_definite.width = true;
                if p_ct == ContainerType::Size {
                    inputs.known_dimensions.height = Some(contained.size.height);
                    inputs.known_dimensions_are_definite.height = true;
                }
                // Recorded on every entry so ancestor lookups (`env_seen_by`, out-of-flow
                // descendants) read the scope of this very descent.
                tree.container_records.set(
                    id,
                    ContainerRecord {
                        inner,
                        padding_border,
                    },
                );
                if has_children {
                    let entered = tree.active_container.entering(id, inner);
                    saved_active = Some(std::mem::replace(&mut tree.active_container, entered));
                }
            } else if inputs.run_mode == RunMode::PerformLayout {
                tree.container_records.clear_slot(id.index());
                if let Some(br) = tree.boundary_records.as_deref_mut() {
                    br.clear_slot(id.index());
                }
            }

            let mut out = match (display, has_children) {
                (NvDisplay::None, _) => {
                    tree.clear_hoisted_children(n);
                    compute_hidden_layout(tree, n)
                }
                (NvDisplay::Grid, true) => {
                    drop(p_style);
                    compute_grid_layout(tree, n, inputs)
                }
                (_, true) => {
                    drop(p_style);
                    compute_flexbox_layout(tree, n, inputs)
                }
                (_, false) => {
                    tree.clear_hoisted_children(n);
                    let ro: &Self = tree;
                    compute_leaf_layout(
                        inputs,
                        &p_style,
                        |_, _| 0.0,
                        |k, a| ro.measure(n, k, a, inputs.parent_size.width),
                    )
                }
            };
            if let Some(saved) = saved_active {
                tree.active_container = saved;
            }
            if inputs.run_mode == RunMode::PerformLayout && !tree.dry_run {
                compute_oof_layout(tree, n, &mut out);
                if let Some(br) = tree.boundary_records.as_deref_mut() {
                    if p_ct == ContainerType::Size
                        && !is_contents
                        && ix(n) as u32 != tree.root_index
                    {
                        let mut rec = br.get(id).unwrap_or_default();
                        rec.layout = BoundaryLayoutInfo {
                            parent_size: original_inputs.parent_size,
                            available_space: original_inputs.available_space,
                            known_dimensions: original_inputs.known_dimensions,
                            known_dimensions_are_definite: original_inputs
                                .known_dimensions_are_definite,
                            sizing_mode: original_inputs.sizing_mode,
                            oof_escaped: !out.oof_candidates.is_empty(),
                            definite_size: boundary_definite,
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
