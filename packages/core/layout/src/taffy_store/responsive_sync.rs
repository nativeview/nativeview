//! Responsive bookkeeping of [`TaffyStoreLayout`]: exact `Responsive` / query-container
//! counters (so trees without them pay nothing) and the per-pass responsive tree flags
//! (`subtree_has_responsive`, `has_responsive_typo`, memo slots, `media_reshapes_boxes`).

use nve_abi::define_bitflags;
use nve_store::{NodeId, NodeStore};
use nve_tables::tables::{Layout as NveLayout, Responsive};

use super::TaffyStoreLayout;
use super::responsive::{
    RespMemoSlot, RuleLists, node_may_be_container, node_may_be_out_of_flow, responsive_rules_any,
};
use super::responsive_text::{node_has_own_responsive_typo, paragraph_has_inline_responsive_typo};

define_bitflags! {
    /// What a node's rows and rules (in force or not) may make it, kept per slot in sync with the
    /// store so hot layout reads are O(1).
    #[derive(Default)]
    pub(crate) struct NodeStyleFlags(u8) {
        /// Has a `Responsive` row.
        const RESPONSIVE = 1 << 0;
        /// Is, or through a rule may become, a query container.
        const CONTAINER = 1 << 1;
        /// Is, or through an `@media` / `@container` / state rule may become, `absolute | fixed`.
        const OUT_OF_FLOW = 1 << 2;
    }
}

impl NodeStyleFlags {
    /// `id`'s flags from the store.
    #[inline]
    pub(crate) fn of(store: &NodeStore, id: NodeId) -> Self {
        let mut flags = Self::empty();
        flags.set(Self::RESPONSIVE, store.has::<Responsive>(id));
        flags.set(Self::CONTAINER, node_may_be_container(store, id));
        flags.set(Self::OUT_OF_FLOW, node_may_be_out_of_flow(store, id));
        flags
    }
}

impl TaffyStoreLayout {
    /// Recomputes the `@media` signature after a responsive-tree or env change (breakpoints
    /// rebuilt only with the tree), bumping `responsive_epoch` when it changed.
    pub(super) fn refresh_media_signature(&mut self, store: &NodeStore, tree_changed: bool) {
        if self.responsive_node_count == 0 || !(tree_changed || self.media_signature_dirty) {
            return;
        }
        if tree_changed {
            self.media_breakpoints.rebuild(store);
        }
        let signature = self.media_breakpoints.signature(&self.media_env);
        self.responsive_epoch += u64::from(signature != self.media_signature);
        self.media_signature = signature;
        self.media_signature_dirty = false;
    }

    /// Recounts `Responsive` rows and query containers over every live slot (the same population
    /// the incremental [`Self::sync_node_responsive_counters`] tracks, attached or not).
    pub(super) fn rebuild_responsive_counters(&mut self, store: &NodeStore) {
        self.counts_dirty = false;
        self.style_flags.fill(NodeStyleFlags::empty());
        self.responsive_node_count = 0;
        self.container_node_count = 0;
        self.responsive_tree_dirty = true;
        for i in 0..store.capacity().min(self.style_flags.len()) {
            if let Some(id) = store.id_at(i) {
                self.sync_node_responsive_counters(store, id);
            }
        }
    }

    /// Re-derives `id`'s [`NodeStyleFlags`] and the counters built on them.
    #[inline]
    pub(super) fn sync_node_responsive_counters(&mut self, store: &NodeStore, id: NodeId) {
        let idx = id.index();
        if idx >= self.style_flags.len() {
            return;
        }
        self.set_style_flags(idx, NodeStyleFlags::of(store, id));
    }

    /// Stores `idx`'s flags, keeping the responsive / container counters exact.
    pub(super) fn set_style_flags(&mut self, idx: usize, now: NodeStyleFlags) {
        let was = std::mem::replace(&mut self.style_flags[idx], now);
        let flipped = |f| was.contains(f) != now.contains(f);
        if flipped(NodeStyleFlags::RESPONSIVE) {
            if now.contains(NodeStyleFlags::RESPONSIVE) {
                self.responsive_node_count += 1;
            } else {
                self.responsive_node_count = self.responsive_node_count.saturating_sub(1);
            }
            self.responsive_tree_dirty = true;
        }
        if flipped(NodeStyleFlags::CONTAINER) {
            if now.contains(NodeStyleFlags::CONTAINER) {
                self.container_node_count += 1;
            } else {
                self.container_node_count = self.container_node_count.saturating_sub(1);
                self.container_records.clear_slot(idx);
            }
            self.responsive_tree_dirty = true;
        }
    }

    pub(super) fn rebuild_responsive_tree_if_needed(&mut self, store: &NodeStore, root: NodeId) {
        if !self.responsive_tree_dirty {
            return;
        }
        self.responsive_tree_dirty = false;
        self.media_reshapes_boxes = false;
        self.resp_memo.clear();
        self.resp_memo_slot.clear();
        let cap = store.capacity();
        if self.responsive_node_count == 0 {
            if !self.subtree_has_responsive.is_empty() {
                self.subtree_has_responsive.fill(false);
                self.has_responsive_typo.fill(false);
            }
            return;
        }
        self.ensure_responsive_buffers(cap);
        self.subtree_has_responsive[..cap].fill(false);
        self.has_responsive_typo[..cap].fill(false);

        self.resp_order_scratch.clear();
        self.resp_order_scratch.push(root);
        let mut cursor = 0usize;
        while cursor < self.resp_order_scratch.len() {
            let id = self.resp_order_scratch[cursor];
            cursor += 1;
            if !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            let idx = id.index();
            let parent_typo = store.parent(id).is_some_and(|p| {
                self.has_responsive_typo
                    .get(p.index())
                    .copied()
                    .unwrap_or(false)
            });
            let own_typo = if store.is_inline_context_root(id) {
                paragraph_has_inline_responsive_typo(store, id)
            } else {
                node_has_own_responsive_typo(store, id)
            };
            if parent_typo || own_typo {
                self.has_responsive_typo[idx] = true;
            }
            self.media_reshapes_boxes |= responsive_rules_any(store, id, RuleLists::Media, |pv| {
                pv.get_prop(NveLayout::DISPLAY).is_some()
            });
            if store.has::<Responsive>(id) {
                if self.resp_memo_slot.len() < cap {
                    self.resp_memo_slot.resize(cap, RespMemoSlot::NONE);
                }
                self.resp_memo_slot[idx] = RespMemoSlot::new(self.resp_memo.len());
                self.resp_memo.push((0, None));
            }
            if !store.is_inline_context_root(id) {
                for &c in store.children(id) {
                    if store.is_live(c) && !store.is_inline(c) {
                        self.resp_order_scratch.push(c);
                    }
                }
            }
        }
        for i in (0..self.resp_order_scratch.len()).rev() {
            let id = self.resp_order_scratch[i];
            let idx = id.index();
            let mut any = store.has::<Responsive>(id) || self.has_responsive_typo[idx];
            if !any && !store.is_inline_context_root(id) {
                for &c in store.children(id) {
                    if self
                        .subtree_has_responsive
                        .get(c.index())
                        .copied()
                        .unwrap_or(false)
                    {
                        any = true;
                        break;
                    }
                }
            }
            self.subtree_has_responsive[idx] = any;
        }
    }
}
