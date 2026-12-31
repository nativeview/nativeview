//! Multi-pass `@container` scope convergence and responsive paragraph recompilation for
//! [`YogaLayoutEngine`].

use nativeview_engine::InteractionTracker;
use nativeview_layout::MAX_TREE_DEPTH;
use nativeview_layout::responsive::container_content_box;
use nativeview_layout::responsive::scope::{
    ContainerRecord, ContainerScope, PaddingBorder, committed_container_scope,
    container_name_key_of,
};
use nativeview_layout::responsive::text::{
    ResponsiveTextEnv, node_has_own_responsive_typo, paragraph_env_hash,
    paragraph_has_inline_responsive_typo,
};
use nativeview_store::{NodeId, NodeStore};
use nativeview_tables::interaction::style_rules_of;
use nativeview_tables::rules::RuleSummaryMask;
use nativeview_tables::tables::{ContainerType, Layout};

use crate::ffi::nv_yg_node_get_layout_rect;
use crate::real::YogaLayoutEngine;
use crate::responsive::{calc_table_has_env_units, display_env_of};

impl YogaLayoutEngine {
    /// Recompiles committed responsive paragraphs whose `(media_signature, container_chain)` changed.
    pub(crate) fn sync_responsive_paragraphs(
        &mut self,
        store: &NodeStore,
        interaction: Option<&InteractionTracker>,
    ) {
        if !self.resp.active() {
            return;
        }
        self.resp.ensure_capacity(store.capacity());
        let span_count = self.paragraphs.spans().len();
        for si in 0..span_count {
            let pid = self.paragraphs.spans()[si].owner_node_id;
            if !store.is_live(pid)
                || !store.is_inline_context_root(pid)
                || !paragraph_or_ancestor_has_responsive_typo(store, pid)
            {
                continue;
            }
            let h = {
                let scopes = &self.resp.container_scopes;
                let lookup = |n: NodeId| committed_container_scope(scopes, n);
                paragraph_env_hash(store, pid, self.resp.media_signature, &lookup)
            };
            if self.resp.para_last_env_hash.get(pid) == Some(h) {
                continue;
            }
            self.resp.para_last_env_hash.set(pid, h);
            let parent = store.parent(pid);
            let parent_text = parent
                .and_then(|p| self.resolved_text.get(p.index()).copied())
                .unwrap_or_default();
            let parent_rtl = parent
                .and_then(|p| self.resolved_rtl.get(p.index()).copied())
                .unwrap_or(false);
            let (layout_changed, _) = {
                let scopes = &self.resp.container_scopes;
                let records = &self.resp.container_records;
                let lookup = |n: NodeId| committed_container_scope(scopes, n);
                let resp_env = ResponsiveTextEnv::new(&self.resp.media_env, &lookup, Some(records));
                self.paragraphs.recompile_paragraph(
                    store,
                    pid,
                    parent_text,
                    parent_rtl,
                    interaction,
                    Some(resp_env),
                )
            };
            if layout_changed {
                self.mark_paragraph_dirty(pid);
            }
        }
    }

    /// Walks the laid-out Yoga tree top-down, updating committed [`ContainerRecord`]s and
    /// per-node [`ContainerScope`]s. When any descendant's container scope changed, re-syncs
    /// affected Yoga nodes, children, and responsive paragraphs and returns `true` so the caller
    /// runs another Yoga layout pass until convergence.
    pub(crate) fn update_container_scopes_after_pass(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        if !self.resp.has_container_nodes {
            return false;
        }
        self.resp.ensure_capacity(store.capacity());
        let mut stack = core::mem::take(&mut self.resp.container_walk_stack);
        let mut dirty = core::mem::take(&mut self.resp.dirty_scope_nodes);
        stack.clear();
        dirty.clear();
        stack.push((root, ContainerScope::default(), 0));

        while let Some((id, scope, depth)) = stack.pop() {
            if depth > MAX_TREE_DEPTH || !store.is_live(id) {
                continue;
            }
            if store.is_inline(id) {
                self.resp.container_scopes.set(id, scope);
                if depth < MAX_TREE_DEPTH {
                    for &c in store.children(id).iter().rev() {
                        stack.push((c, scope, depth + 1));
                    }
                }
                continue;
            }
            // Top-down traversal already stops descending at hidden ancestors; check only the
            // current pass's `is_display_none` (never stale previous-frame `committed_hidden`).
            let hidden = self.nodes.get(&id).is_none_or(|e| e.is_display_none);
            if hidden {
                self.clear_hidden_container_subtree(store, id, depth);
                continue;
            }
            let prev_scope = self.resp.container_scopes.get(id);
            if prev_scope != Some(scope) {
                self.resp.container_scopes.set(id, scope);
                if node_uses_container_env(store, id) {
                    dirty.push(id);
                }
            }
            let is_contents = self.nodes.get(&id).is_some_and(|e| e.is_display_contents);
            let ct = if is_contents {
                ContainerType::Normal
            } else {
                self.effective_container_type(store, id, interaction)
            };
            let child_scope = if ct != ContainerType::Normal
                && let Some(entry) = self.nodes.get(&id)
            {
                // SAFETY: `entry.yg_node` is a live owned Yoga node after `calculate_layout`.
                let raw = unsafe { nv_yg_node_get_layout_rect(entry.yg_node) };
                let bw = if raw.width.is_finite() { raw.width.max(0.0) } else { 0.0 };
                let bh = if raw.height.is_finite() { raw.height.max(0.0) } else { 0.0 };
                let (cw, ch) = container_content_box(
                    store,
                    id,
                    bw,
                    bh,
                    Some(&self.resp.media_env),
                    interaction,
                );
                let pb = PaddingBorder {
                    x: (bw - cw).max(0.0),
                    y: (bh - ch).max(0.0),
                };
                let name_key = container_name_key_of(store, id);
                let inner = scope.nested(id, ct, bw, bh, pb, name_key);
                self.resp.container_records.set(
                    id,
                    ContainerRecord {
                        inner,
                        padding_border: pb,
                        self_type: ct,
                        self_size: (cw, ch),
                        name_key,
                        parent_container: scope.nearest,
                    },
                );
                inner
            } else {
                self.resp.container_records.clear_slot(id.index());
                scope
            };
            if depth < MAX_TREE_DEPTH {
                for &c in store.children(id).iter().rev() {
                    stack.push((c, child_scope, depth + 1));
                }
            }
        }

        let changed = !dirty.is_empty();
        if changed {
            self.resp.responsive_epoch = self.resp.responsive_epoch.wrapping_add(1).max(1);
            let mut parents = core::mem::take(&mut self.resp.resync_parents);
            parents.clear();
            for &id in &dirty {
                let prev_disp = self
                    .nodes
                    .get(&id)
                    .map(|e| (e.is_display_none, e.is_display_contents));
                self.sync_node_props_with_interaction(store, id, 0, interaction);
                let next_disp = self
                    .nodes
                    .get(&id)
                    .map(|e| (e.is_display_none, e.is_display_contents));
                if !store.is_inline_context_root(id) && !store.children(id).is_empty() {
                    self.resync_children_if_shrink_changed(store, id, 0, interaction);
                }
                if prev_disp != next_disp
                    || style_rules_of(store, id)
                        .is_some_and(|r| r.iter().any(|rv| rv.patch.get_prop(Layout::ORDER).is_some()))
                {
                    if !store.is_inline_context_root(id)
                        && !store.children(id).is_empty()
                        && !parents.contains(&id)
                    {
                        parents.push(id);
                    }
                    self.collect_enclosing_box_parent(store, id, &mut parents);
                }
            }
            for &p in &parents {
                self.sync_children_of(store, p, 0, interaction);
            }
            self.resp.resync_parents = parents;
            let top_changed = {
                let env = display_env_of(&self.resp, interaction);
                self.top_layer.refresh(store, root, &env)
            };
            if top_changed {
                self.overlays_dirty = true;
                self.reconcile_hoisted_overlays(store, root, interaction);
            }
            self.typo_dirty = true;
            self.propagate_typography(store, root, interaction);
            self.sync_responsive_paragraphs(store, interaction);
        }
        self.resp.container_walk_stack = stack;
        self.resp.dirty_scope_nodes = dirty;
        changed
    }

    fn clear_hidden_container_subtree(&mut self, store: &NodeStore, root: NodeId, start_depth: usize) {
        let mut clear_stack = Vec::with_capacity(8);
        clear_stack.push((root, start_depth));
        while let Some((cur, d)) = clear_stack.pop() {
            if d > MAX_TREE_DEPTH || !store.is_live(cur) {
                continue;
            }
            let idx = cur.index();
            self.resp.container_records.clear_slot(idx);
            self.resp.container_scopes.clear_slot(idx);
            self.resp.para_last_env_hash.clear_slot(idx);
            if d < MAX_TREE_DEPTH {
                for &c in store.children(cur) {
                    clear_stack.push((c, d + 1));
                }
            }
        }
    }

    fn effective_container_type(
        &self,
        store: &NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
    ) -> ContainerType {
        if let Some(resolved) = self.resolve_node_responsive(store, id, interaction) {
            if resolved.show_on_hidden {
                return ContainerType::Normal;
            }
            return store
                .row_from_words::<Layout>(&resolved.layout_words)
                .container_type();
        }
        store
            .try_row::<Layout>(id)
            .map_or(ContainerType::Normal, |l| l.container_type())
    }
}

fn node_uses_container_env(store: &NodeStore, id: NodeId) -> bool {
    if let Some(rules) = style_rules_of(store, id) {
        if rules.has_any(RuleSummaryMask::HAS_CONTAINER) {
            return true;
        }
        if rules.iter().any(|rv| {
            rv.patch
                .get_res_id(Layout::CALC_EXPRS)
                .is_some_and(|rid| calc_table_has_env_units(store, rid, true))
        }) {
            return true;
        }
    }
    if store
        .parent(id)
        .filter(|&p| p != id)
        .and_then(|p| style_rules_of(store, p))
        .is_some_and(|r| {
            r.summary_mask()
                .contains(RuleSummaryMask::HAS_CHILD_DIVIDE | RuleSummaryMask::HAS_CONTAINER)
        })
    {
        return true;
    }
    if store.is_inline_context_root(id) && paragraph_or_ancestor_has_responsive_typo(store, id) {
        return true;
    }
    if let Some(l) = store.try_row::<Layout>(id) {
        if calc_table_has_env_units(store, l.calc_exprs(), true) {
            return true;
        }
        let lens = [
            l.width(),
            l.height(),
            l.min_width(),
            l.min_height(),
            l.max_width(),
            l.max_height(),
            l.flex_basis(),
            l.padding_top(),
            l.padding_right(),
            l.padding_bottom(),
            l.padding_left(),
            l.margin_top(),
            l.margin_right(),
            l.margin_bottom(),
            l.margin_left(),
            l.inset_top(),
            l.inset_right(),
            l.inset_bottom(),
            l.inset_left(),
            l.row_gap(),
            l.column_gap(),
        ];
        if lens.iter().any(|len| len.is_container_relative()) {
            return true;
        }
    }
    false
}

fn paragraph_or_ancestor_has_responsive_typo(store: &NodeStore, pid: NodeId) -> bool {
    if paragraph_has_inline_responsive_typo(store, pid) {
        return true;
    }
    let mut cur = store.parent(pid).filter(|&p| p != pid);
    for _ in 0..MAX_TREE_DEPTH {
        let Some(anc) = cur else { break };
        if node_has_own_responsive_typo(store, anc) {
            return true;
        }
        cur = store.parent(anc).filter(|&p| p != anc);
    }
    false
}
