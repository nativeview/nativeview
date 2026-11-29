//! Query-container machinery of [`LayoutView`]: the `@container` env stack, CSS Containment 3
//! size containment, O(1) responsive cache keys, and committed per-container envs.

use nve_store::NodeId;
use nve_tables::container::ContainerEnv;
use nve_tables::tables::{ContainerType, Display as NveDisplay};
use taffy::geometry::Size;
use taffy::tree::{LayoutInput, LayoutOutput, RequestedAxis, RunMode};
use taffy::util::ResolveOrZero;
use taffy::{
    CoreStyle, LayoutContainingBlock, compute_cached_layout, compute_flexbox_layout,
    compute_grid_layout, compute_hidden_layout, compute_leaf_layout, compute_oof_layout,
};

use crate::MAX_TREE_DEPTH;

use super::layout_view::{LayoutView, ix};
use super::responsive::{
    ResolvedResponsiveStyle, container_env_hash, content_box_env, env_hash,
    resolve_responsive_style,
};

impl LayoutView<'_> {
    /// `id`'s responsive overlay under its active env, resolved once per env and pass.
    pub(super) fn resolved_responsive(&self, id: NodeId) -> Option<ResolvedResponsiveStyle> {
        let cenv = self.active_container_env(id);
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

    #[inline]
    pub(super) fn find_dom_ancestor_container(&self, id: NodeId) -> (NodeId, ContainerEnv) {
        if self.container_node_count == 0 || self.container_env_by_node.is_empty() {
            return (NodeId::NULL, ContainerEnv::NONE);
        }
        let mut cur = self.store.parent(id).filter(|&p| p != id);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(anc) = cur else {
                break;
            };
            let aidx = anc.index();
            if let Some(&(g, env)) = self.container_env_by_node.get(aidx)
                && g == anc.generation()
                && !env.is_none()
            {
                return (anc, env);
            }
            cur = self.store.parent(anc).filter(|&p| p != anc);
        }
        (NodeId::NULL, ContainerEnv::NONE)
    }

    #[inline]
    pub(super) fn active_container_env(&self, id: NodeId) -> ContainerEnv {
        if self.container_node_count == 0 {
            return ContainerEnv::NONE;
        }
        if self.in_oof_layout {
            return self.find_dom_ancestor_container(id).1;
        }
        self.container_stack.active_for(id)
    }

    /// The env `id`'s `@container` rules resolve against while `id` is an ancestor of (or is) the
    /// node being laid out: its nearest ancestor container, which is on the stack.
    pub(super) fn env_seen_by(&self, id: NodeId) -> ContainerEnv {
        if self.container_node_count == 0 {
            return ContainerEnv::NONE;
        }
        let mut cur = self.store.parent(id).filter(|&p| p != id);
        for _ in 0..MAX_TREE_DEPTH {
            let Some(a) = cur else { break };
            if let Some(env) = self.container_stack.env_of_owner(a) {
                return env;
            }
            cur = self.store.parent(a).filter(|&p| p != a);
        }
        ContainerEnv::NONE
    }

    /// O(1) cache key of a responsive subtree rooted at `id`: media env + enclosing container chain.
    #[inline]
    pub(super) fn responsive_cache_key(&self, id: NodeId) -> u64 {
        let chain = if self.container_node_count == 0 {
            0
        } else if self.in_oof_layout {
            container_env_hash(0, self.find_dom_ancestor_container(id).1)
        } else {
            self.container_stack.chain_hash_for(id)
        };
        env_hash(self.media_signature, chain)
    }

    #[inline]
    pub(super) fn record_container_env(
        &mut self,
        id: NodeId,
        env: ContainerEnv,
        padding_border: (f32, f32),
    ) {
        let idx = id.index();
        if let Some(slot) = self.container_env_by_node.get_mut(idx) {
            *slot = (id.generation(), env);
        }
        if let Some(slot) = self.container_padding_border.get_mut(idx) {
            *slot = padding_border;
        }
    }

    #[inline]
    pub(super) fn clear_container_env(&mut self, id: NodeId) {
        let idx = id.index();
        if let Some(slot) = self.container_env_by_node.get_mut(idx) {
            *slot = (0, ContainerEnv::NONE);
        }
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
                    tree.clear_container_env(id);
                }
                tree.clear_hoisted_children(n);
                return compute_hidden_layout(tree, n);
            }
            let display = p_style.effective_display();
            let p_ct = p_style.effective_container_type();
            let is_contents = ix(n) as u32 != tree.root_index && display == NveDisplay::Contents;
            let has_children = !tree.box_children(n).is_empty();

            let mut pushed_container = false;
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
                let pb = (pb.width, pb.height);
                let env = content_box_env(p_ct, contained.size.width, contained.size.height, pb);
                inputs.known_dimensions.width = Some(contained.size.width);
                inputs.known_dimensions_are_definite.width = true;
                if p_ct == ContainerType::Size {
                    inputs.known_dimensions.height = Some(contained.size.height);
                    inputs.known_dimensions_are_definite.height = true;
                }
                if inputs.run_mode == RunMode::PerformLayout {
                    tree.record_container_env(id, env, pb);
                }
                if has_children {
                    tree.container_stack.push(id, env);
                    pushed_container = true;
                }
            } else if inputs.run_mode == RunMode::PerformLayout {
                tree.clear_container_env(id);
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
            if pushed_container {
                tree.container_stack.pop();
            }
            if inputs.run_mode == RunMode::PerformLayout && !tree.dry_run {
                let prev_oof = tree.in_oof_layout;
                tree.in_oof_layout = true;
                compute_oof_layout(tree, n, &mut out);
                tree.in_oof_layout = prev_oof;
            }
            out
        })
    }
}
