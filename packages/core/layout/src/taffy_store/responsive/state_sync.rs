//! State-rule layout invalidation (`Accessibility` & `Interaction` semantic/relational changes)
//! for [`TaffyStoreLayout`].

use nativeview_engine::InteractionTracker;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::interaction::{node_selectors_of, style_rules_of};
use nativeview_tables::rules::RuleSummaryMask;
use nativeview_tables::tables::{Accessibility, Interaction};

use crate::responsive::eval::{MAX_HAS_DEPTH, is_node_group, is_node_peer};

use super::super::TaffyStoreLayout;

impl TaffyStoreLayout {
    /// Invalidates layout for `id` when its state-dependent `StyleRules` patch layout, box, or
    /// direction properties.
    pub(in crate::taffy_store) fn invalidate_state_rule_layout(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
    ) {
        if !store.is_live(id) || store.is_inline(id) {
            return;
        }
        let Some(rules) = style_rules_of(store, id) else {
            return;
        };
        let sm = rules.summary_mask();
        if !sm.has_any_state_dep() {
            return;
        }
        if sm.contains(RuleSummaryMask::AFFECTS_BOX) {
            self.enqueue_inherit_root(store, id, true, interaction);
            self.mark_dirty(store, id);
            if let Some(parent) = store.parent(id) {
                self.mark_dirty(store, parent);
            }
        } else if sm.contains(RuleSummaryMask::AFFECTS_LAYOUT) {
            self.mark_dirty(store, id);
        }
        if sm.contains(RuleSummaryMask::AFFECTS_DIRECTION) {
            self.enqueue_inherit_root(store, id, false, interaction);
            self.mark_dirty(store, id);
        }
    }

    /// Walks group-scoped descendants of `group_id` reusing `self.resp_order_scratch` (0-alloc
    /// steady state) and invalidates any descendant whose `HAS_GROUP` rules patch layout.
    fn invalidate_group_descendants_layout(
        &mut self,
        store: &NodeStore,
        group_id: NodeId,
        interaction: Option<&InteractionTracker>,
    ) {
        let children = store.children(group_id);
        if children.is_empty() {
            return;
        }
        let own_name = node_selectors_of(store, group_id).and_then(|s| s.group_name_key());
        self.resp_order_scratch.clear();
        self.resp_order_scratch.extend_from_slice(children);
        while let Some(child) = self.resp_order_scratch.pop() {
            if !store.is_live(child) {
                continue;
            }
            if style_rules_of(store, child).is_some_and(|r| r.has_any(RuleSummaryMask::HAS_GROUP)) {
                self.invalidate_state_rule_layout(store, child, interaction);
            }
            let shadows = if let Some(key) = own_name {
                node_selectors_of(store, child).is_some_and(|s| s.group_name_key() == Some(key))
            } else {
                store.try_row::<Interaction>(child).is_some_and(|i| i.is_group())
            };
            if !shadows {
                self.resp_order_scratch.extend_from_slice(store.children(child));
            }
        }
    }

    /// Invalidates following siblings of a `.peer` node whose `HAS_PEER` rules patch layout.
    fn invalidate_peer_siblings_layout(
        &mut self,
        store: &NodeStore,
        peer_id: NodeId,
        interaction: Option<&InteractionTracker>,
    ) {
        let Some(parent) = store.parent(peer_id) else {
            return;
        };
        let siblings = store.children(parent);
        let Some(pos) = siblings.iter().position(|&c| c == peer_id) else {
            return;
        };
        for &sib in &siblings[pos + 1..] {
            if style_rules_of(store, sib).is_some_and(|r| r.has_any(RuleSummaryMask::HAS_PEER)) {
                self.invalidate_state_rule_layout(store, sib, interaction);
            }
        }
    }

    /// Invalidates ancestors within `MAX_HAS_DEPTH` whose `HAS_CHILD_HAS` rules patch layout.
    fn invalidate_has_ancestors_layout(
        &mut self,
        store: &NodeStore,
        child_id: NodeId,
        interaction: Option<&InteractionTracker>,
    ) {
        let mut cur = store.parent(child_id).filter(|&p| p != child_id);
        for _ in 0..MAX_HAS_DEPTH {
            let Some(anc) = cur else { break };
            if style_rules_of(store, anc).is_some_and(|r| r.has_any(RuleSummaryMask::HAS_CHILD_HAS))
            {
                self.invalidate_state_rule_layout(store, anc, interaction);
            }
            cur = store.parent(anc).filter(|&p| p != anc);
        }
    }

    /// Invalidates layout for nodes whose semantic, `group-*`, `peer-*`, or `:has()` `StyleRules`
    /// depend on changed `Accessibility` attributes or `Interaction` (`is_group`, `is_peer`,
    /// `disabled`) mutations (0-alloc steady state).
    pub(in crate::taffy_store) fn sync_accessibility_state_rules(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        interaction: Option<&InteractionTracker>,
    ) {
        if self.layout_gen == 0 {
            return;
        }
        if let Some(td) = changes.table(Accessibility::slot()) {
            for &id in td.nodes.iter().chain(&td.detached) {
                if !store.is_live(id)
                    || self.node_gens.get(id.index()).copied().unwrap_or(0)
                        != super::super::gen_tag(id)
                {
                    continue;
                }
                self.invalidate_state_rule_layout(store, id, interaction);
                if is_node_group(store, id) {
                    self.invalidate_group_descendants_layout(store, id, interaction);
                }
                if is_node_peer(store, id) {
                    self.invalidate_peer_siblings_layout(store, id, interaction);
                }
                self.invalidate_has_ancestors_layout(store, id, interaction);
            }
        }
        if let Some(td) = changes.table(Interaction::slot()) {
            let state_words = (1u32 << Interaction::IS_GROUP.word())
                | (1u32 << Interaction::IS_PEER.word())
                | (1u32 << Interaction::DISABLED.word());
            for (&id, &m) in td.nodes.iter().zip(&td.masks) {
                if !store.is_live(id)
                    || self.node_gens.get(id.index()).copied().unwrap_or(0)
                        != super::super::gen_tag(id)
                {
                    continue;
                }
                if (m & state_words) != 0 {
                    self.invalidate_state_rule_layout(store, id, interaction);
                    self.invalidate_group_descendants_layout(store, id, interaction);
                    self.invalidate_peer_siblings_layout(store, id, interaction);
                    self.invalidate_has_ancestors_layout(store, id, interaction);
                }
            }
            for &id in &td.detached {
                if store.is_live(id)
                    && self.node_gens.get(id.index()).copied().unwrap_or(0)
                        == super::super::gen_tag(id)
                {
                    self.invalidate_group_descendants_layout(store, id, interaction);
                    self.invalidate_peer_siblings_layout(store, id, interaction);
                    self.invalidate_has_ancestors_layout(store, id, interaction);
                }
            }
        }
    }
}
