//! State-rule layout invalidation (`Accessibility`, `Interaction`, `Responsive::selector_meta`,
//! and sibling visibility changes) for [`TaffyStoreLayout`].

use nativeview_engine::InteractionTracker;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::interaction::{node_selectors_of, style_rules_of};
use nativeview_tables::rules::RuleSummaryMask;
use nativeview_tables::tables::{Accessibility, Interaction, Responsive};

use crate::responsive::eval::{MAX_HAS_DEPTH, is_node_group, is_node_peer};

use super::super::TaffyStoreLayout;

impl TaffyStoreLayout {
    /// Invalidates layout for `id` when its state-dependent `StyleRules` patch layout, box, or
    /// direction properties (using exact per-rule conjunction summary bits so paint-only `:hover`
    /// on a responsive layout node never triggers false relayout).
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
        if sm.contains(RuleSummaryMask::HAS_STATE_BOX) {
            self.enqueue_inherit_root(store, id, true, interaction);
            self.mark_dirty(store, id);
            if let Some(parent) = store.parent(id) {
                self.mark_dirty(store, parent);
                let is_list_item = self
                    .style_flags
                    .get(id.index())
                    .is_some_and(|f| f.contains(super::sync::NodeStyleFlags::LIST_ITEM))
                    || store
                        .try_row::<Accessibility>(id)
                        .is_some_and(|a| a.role() == Some(nativeview_tables::tables::AriaRole::ListItem));
                if is_list_item && parent != id {
                    self.paragraphs.queue_list_markers(parent);
                }
            }
            self.invalidate_following_not_first_child_siblings(store, id, interaction);
        } else if sm.contains(RuleSummaryMask::HAS_STATE_LAYOUT) {
            self.mark_dirty(store, id);
        } else if sm.contains(RuleSummaryMask::HAS_STATE_BOX_BORDERS) {
            let mut has_side_override = false;
            for rv in rules.iter() {
                if rv.predicate.has_state()
                    && let Some(rid) = rv.patch.get_res_id(nativeview_tables::tables::Visual::BOX_BORDERS)
                    && !rid.is_none()
                    && store
                        .resource::<nativeview_tables::tables::BoxBorders>(rid)
                        .is_some_and(|b| b.has_sides())
                {
                    has_side_override = true;
                    break;
                }
            }
            if has_side_override {
                self.mark_dirty(store, id);
            }
        }
        if sm.contains(RuleSummaryMask::HAS_STATE_DIRECTION) {
            self.enqueue_inherit_root(store, id, false, interaction);
            self.mark_dirty(store, id);
        }
    }

    /// Invalidates following siblings whose `StyleRules` use `NOT_FIRST_CHILD` when `id`'s
    /// effective visibility (`Display::None`, `Overlay`, `show_on`) changes.
    pub(in crate::taffy_store) fn invalidate_following_not_first_child_siblings(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
    ) {
        let Some(parent) = store.parent(id).filter(|&p| p != id) else {
            return;
        };
        let siblings = store.children(parent);
        let Some(pos) = siblings.iter().position(|&c| c == id) else {
            return;
        };
        let parent_has_divide = style_rules_of(store, parent)
            .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_CHILD_DIVIDE));
        for &sib in &siblings[pos + 1..] {
            if !store.is_live(sib) || store.is_inline(sib) {
                continue;
            }
            if parent_has_divide
                || style_rules_of(store, sib)
                    .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_NOT_FIRST_CHILD))
            {
                if sib.index() < self.caches.len() {
                    self.caches[sib.index()].clear();
                }
                if parent_has_divide {
                    self.mark_dirty(store, sib);
                }
                self.invalidate_state_rule_layout(store, sib, interaction);
            }
        }
    }

    /// Invalidates `NOT_FIRST_CHILD` siblings affected by `Responsive` visibility changes or
    /// child-list mutations under a parent.
    pub(in crate::taffy_store) fn sync_not_first_child_visibility_changes(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        interaction: Option<&InteractionTracker>,
    ) {
        if let Some(td) = changes.table(Responsive::slot()) {
            let vis_bits = Responsive::SHOW_ON_WIDTHS.word_mask()
                | Responsive::SHOW_ON_ENV.word_mask()
                | Responsive::STYLE_RULES.word_mask();
            for (&id, &m) in td.nodes.iter().zip(&td.masks) {
                if (m & vis_bits) != 0 && !store.is_inline(id) {
                    self.invalidate_following_not_first_child_siblings(store, id, interaction);
                }
                if (m & Responsive::STYLE_RULES.word_mask()) != 0
                    && store.is_live(id)
                    && style_rules_of(store, id)
                        .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_CHILD_DIVIDE))
                {
                    for &child in store.children(id) {
                        if store.is_live(child) && !store.is_inline(child) {
                            if child.index() < self.caches.len() {
                                self.caches[child.index()].clear();
                            }
                            self.mark_dirty(store, child);
                        }
                    }
                }
            }
            for &id in &td.detached {
                if !store.is_inline(id) {
                    self.invalidate_following_not_first_child_siblings(store, id, interaction);
                }
                if store.is_live(id) {
                    for &child in store.children(id) {
                        if store.is_live(child) && !store.is_inline(child) {
                            if child.index() < self.caches.len() {
                                self.caches[child.index()].clear();
                            }
                            self.mark_dirty(store, child);
                        }
                    }
                }
            }
        }
        for &parent in &changes.children {
            if !store.is_live(parent) {
                continue;
            }
            let parent_has_divide = style_rules_of(store, parent)
                .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_CHILD_DIVIDE));
            for &child in store.children(parent) {
                if store.is_live(child)
                    && !store.is_inline(child)
                    && (parent_has_divide
                        || style_rules_of(store, child)
                            .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_NOT_FIRST_CHILD)))
                {
                    if child.index() < self.caches.len() {
                        self.caches[child.index()].clear();
                    }
                    if parent_has_divide {
                        self.mark_dirty(store, child);
                    }
                    self.invalidate_state_rule_layout(store, child, interaction);
                }
            }
        }
    }

    /// Walks group-scoped descendants of `group_id` reusing `self.resp_order_scratch` (0-alloc
    /// steady state), tracking unnamed `.group` shadowing and named `group/<name>` shadowing
    /// independently so a node carrying BOTH `.group` and `group/card` still invalidates
    /// `group-*/card` descendants past an inner unnamed `.group`.
    fn invalidate_group_descendants_layout(
        &mut self,
        store: &NodeStore,
        group_id: NodeId,
        force_unnamed: bool,
        force_named: bool,
        interaction: Option<&InteractionTracker>,
    ) {
        let children = store.children(group_id);
        if children.is_empty() {
            return;
        }
        let unnamed_live =
            force_unnamed || store.try_row::<Interaction>(group_id).is_some_and(|i| i.is_group());
        let own_name = node_selectors_of(store, group_id).and_then(|s| s.group_name_key());

        if unnamed_live {
            self.resp_order_scratch.clear();
            self.resp_order_scratch.extend_from_slice(children);
            while let Some(child) = self.resp_order_scratch.pop() {
                if !store.is_live(child) {
                    continue;
                }
                if style_rules_of(store, child)
                    .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_GROUP))
                {
                    self.invalidate_state_rule_layout(store, child, interaction);
                }
                if !store.try_row::<Interaction>(child).is_some_and(|i| i.is_group()) {
                    self.resp_order_scratch.extend_from_slice(store.children(child));
                }
            }
        }

        if own_name.is_some() || force_named {
            self.resp_order_scratch.clear();
            self.resp_order_scratch.extend_from_slice(children);
            while let Some(child) = self.resp_order_scratch.pop() {
                if !store.is_live(child) {
                    continue;
                }
                if style_rules_of(store, child)
                    .is_some_and(|r| r.has_any(RuleSummaryMask::HAS_GROUP))
                {
                    self.invalidate_state_rule_layout(store, child, interaction);
                }
                let shadows = own_name.is_some_and(|key| {
                    node_selectors_of(store, child).is_some_and(|s| s.group_name_key() == Some(key))
                });
                if !shadows {
                    self.resp_order_scratch.extend_from_slice(store.children(child));
                }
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

    /// Recompiles any sibling list markers queued during interaction-time state invalidation and
    /// marks layout-dirty markers so counters renumber immediately.
    pub(in crate::taffy_store) fn flush_pending_list_markers(
        &mut self,
        store: &NodeStore,
        interaction: Option<&InteractionTracker>,
    ) {
        if !self.paragraphs.has_queued_list_markers() {
            return;
        }
        let prev = self.paragraphs.dirty_layout_paragraphs().len();
        let scopes = &self.resolved_container_scope;
        let lookup = |n: NodeId| super::super::container::scope::committed_container_scope(scopes, n);
        let responsive = (self.responsive_node_count > 0).then_some(super::text::ResponsiveTextEnv {
            media: &self.media_env,
            container_scope_of: &lookup,
            container_records: Some(&self.container_records),
        });
        let total = self.paragraphs.flush_queued_list_markers(
            store,
            crate::InheritedText { text: &self.resolved_text, rtl: &self.resolved_rtl, responsive },
            interaction,
        );
        if total > prev {
            for i in prev..total {
                let pid = self.paragraphs.dirty_layout_paragraphs()[i];
                self.mark_dirty(store, pid);
            }
            self.dry.invalidate();
        }
    }

    /// Invalidates layout for nodes whose semantic, `group-*`, `peer-*`, `data-*`, or `:has()`
    /// `StyleRules` depend on changed `Accessibility`, `Interaction`, or `Responsive::selector_meta`
    /// mutations (0-alloc steady state).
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
                    self.invalidate_group_descendants_layout(store, id, false, false, interaction);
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
                    self.invalidate_group_descendants_layout(store, id, true, false, interaction);
                    self.invalidate_peer_siblings_layout(store, id, interaction);
                    self.invalidate_has_ancestors_layout(store, id, interaction);
                }
            }
            for &id in &td.detached {
                if store.is_live(id)
                    && self.node_gens.get(id.index()).copied().unwrap_or(0)
                        == super::super::gen_tag(id)
                {
                    self.invalidate_group_descendants_layout(store, id, true, false, interaction);
                    self.invalidate_peer_siblings_layout(store, id, interaction);
                    self.invalidate_has_ancestors_layout(store, id, interaction);
                }
            }
        }
        if let Some(td) = changes.table(Responsive::slot()) {
            let sel_word = Responsive::SELECTOR_META.word_mask();
            for (&id, &m) in td.nodes.iter().zip(&td.masks) {
                if (m & sel_word) == 0
                    || !store.is_live(id)
                    || self.node_gens.get(id.index()).copied().unwrap_or(0)
                        != super::super::gen_tag(id)
                {
                    continue;
                }
                self.invalidate_state_rule_layout(store, id, interaction);
                self.invalidate_group_descendants_layout(store, id, false, true, interaction);
                self.invalidate_peer_siblings_layout(store, id, interaction);
                self.invalidate_has_ancestors_layout(store, id, interaction);
            }
            for &id in &td.detached {
                if store.is_live(id)
                    && self.node_gens.get(id.index()).copied().unwrap_or(0)
                        == super::super::gen_tag(id)
                {
                    self.invalidate_state_rule_layout(store, id, interaction);
                    self.invalidate_group_descendants_layout(store, id, false, true, interaction);
                    self.invalidate_peer_siblings_layout(store, id, interaction);
                    self.invalidate_has_ancestors_layout(store, id, interaction);
                }
            }
        }
    }
}
