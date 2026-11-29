//! Responsive bookkeeping of [`TaffyStoreLayout`]: exact `Responsive` / query-container
//! counters (so trees without them pay nothing) and the per-pass responsive tree flags
//! (`subtree_has_responsive`, `has_responsive_typo`, memo slots, `media_reshapes_boxes`).

use nve_store::{NodeId, NodeStore};
use nve_tables::tables::Responsive;

use super::TaffyStoreLayout;
use super::responsive::{RespMemoSlot, media_rules_patch_display, node_may_be_container};
use super::responsive_text::{node_has_own_responsive_typo, paragraph_has_inline_responsive_typo};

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
        self.had_responsive.fill(false);
        self.had_container.fill(false);
        self.responsive_node_count = 0;
        self.container_node_count = 0;
        self.responsive_tree_dirty = true;
        for i in 0..store.capacity().min(self.had_responsive.len()) {
            if let Some(id) = store.id_at(i) {
                self.sync_node_responsive_counters(store, id);
            }
        }
    }

    #[inline]
    pub(super) fn sync_node_responsive_counters(&mut self, store: &NodeStore, id: NodeId) {
        let idx = id.index();
        if idx >= self.had_responsive.len() {
            return;
        }
        let now_resp = store.has::<Responsive>(id);
        if self.had_responsive[idx] != now_resp {
            self.had_responsive[idx] = now_resp;
            if now_resp {
                self.responsive_node_count += 1;
            } else {
                self.responsive_node_count = self.responsive_node_count.saturating_sub(1);
            }
            self.responsive_tree_dirty = true;
        }
        let now_cont = node_may_be_container(store, id);
        if self.had_container[idx] != now_cont {
            self.had_container[idx] = now_cont;
            if now_cont {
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
            self.media_reshapes_boxes |= media_rules_patch_display(store, id);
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
