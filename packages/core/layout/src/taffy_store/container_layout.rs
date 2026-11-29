//! Query-container machinery of [`LayoutView`]: the active container frame, CSS Containment 3
//! size containment, O(1) responsive cache keys, and per-container scope records.

use nve_store::NodeId;
use nve_tables::container::ContainerEnv;
use nve_tables::tables::{
    ContainerType, Display as NveDisplay, Layout as NveLayout, Position as NvePosition,
};
use taffy::geometry::Size;
use taffy::tree::{LayoutInput, LayoutOutput, RequestedAxis, RunMode};
use taffy::util::ResolveOrZero;
use taffy::{
    CoreStyle, LayoutContainingBlock, compute_cached_layout, compute_flexbox_layout,
    compute_grid_layout, compute_hidden_layout, compute_leaf_layout, compute_oof_layout,
};

use super::container_scope::{
    ActiveContainer, ContainerRecord, ContainerScope, PaddingBorder, scope_of,
};
use super::layout_view::{LayoutView, ix};
use super::responsive::{
    ResolvedResponsiveStyle, container_env_hash, env_hash, resolve_responsive_style,
    rules_patch_position,
};

impl LayoutView<'_> {
    /// `id`'s responsive overlay under its active env, resolved once per env and pass.
    pub(super) fn resolved_responsive(&self, id: NodeId) -> Option<ResolvedResponsiveStyle> {
        let cenv = self.scope_for(id).env;
        let slot = self.resp_memo_slot.get(id.index()).and_then(|s| s.index());
        let mut memo = self.resp_memo.borrow_mut();
        let Some(entry) = slot.and_then(|s| memo.get_mut(s)) else {
            return resolve_responsive_style(self.store, id, &self.media_env, cenv);
        };
        let key = env_hash(self.media_signature, container_env_hash(0, cenv));
        if entry.0 != key {
            *entry = (key, resolve_responsive_style(self.store, id, &self.media_env, cenv));
        }
        entry.1
    }

    /// The container scope `id` resolves `@container` rules against right now: the active frame
    /// for boxes laid out under their flat-tree parent, the flat-tree ancestor's record for boxes
    /// a containing block or the top layer lays out (whichever algorithm reads their style).
    #[inline]
    pub(super) fn scope_for(&self, id: NodeId) -> ContainerScope {
        if self.container_node_count == 0 {
            return ContainerScope::default();
        }
        if self.active_container.owner != id && self.is_out_of_flow_candidate(id) {
            return scope_of(self.store, self.container_records, id);
        }
        self.active_container.scope_for(id)
    }

    /// Whether Taffy may lay `id` out outside its flat-tree parent's layout: hoisted to the top
    /// layer, `position: absolute | fixed`, or a responsive rule that may make it so.
    #[inline]
    pub(super) fn is_out_of_flow_candidate(&self, id: NodeId) -> bool {
        self.top_layer.is_hoisted(id)
            || self.store.try_row::<NveLayout>(id).is_some_and(|l| {
                matches!(l.position(), NvePosition::Absolute | NvePosition::Fixed)
            })
            || rules_patch_position(self.store, id)
    }

    /// The env `id`'s `@container` rules resolve against while `id` is an ancestor of the node
    /// being measured: its nearest container ancestor recorded its scope when it was entered in
    /// this very descent (O(depth), no stack scan).
    pub(super) fn env_seen_by(&self, id: NodeId) -> ContainerEnv {
        if self.container_node_count == 0 {
            return ContainerEnv::NONE;
        }
        scope_of(self.store, self.container_records, id).env
    }

    /// O(1) cache key of a responsive subtree rooted at `id`: media signature + container chain.
    #[inline]
    pub(super) fn responsive_cache_key(&self, id: NodeId) -> u64 {
        env_hash(self.media_signature, self.scope_for(id).chain)
    }

    /// Lays out an out-of-flow box under its flat-tree ancestor container's full scope (env and
    /// chain), never under its containing block's.
    pub(super) fn compute_out_of_flow_child(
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

    pub(super) fn compute_child_layout_inner(
        &mut self,
        n: taffy::NodeId,
        inputs: LayoutInput,
    ) -> LayoutOutput {
        compute_cached_layout(self, n, inputs, |tree, n, mut inputs| {
            let id = tree.id_of(n);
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
            let is_contents = ix(n) as u32 != tree.root_index && display == NveDisplay::Contents;
            let has_children = !tree.box_children(n).is_empty();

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
            }

            let mut out = match (display, has_children) {
                (NveDisplay::None, _) => {
                    tree.clear_hoisted_children(n);
                    compute_hidden_layout(tree, n)
                }
                (NveDisplay::Grid, true) => compute_grid_layout(tree, n, inputs),
                (_, true) => compute_flexbox_layout(tree, n, inputs),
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
            }
            out
        })
    }
}
