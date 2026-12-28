//! Subtree-scoped inheritance propagation (`resolved_rtl`, `resolved_text`, `was_contents`,
//! `was_transformed`, flattened `box_children`, and inherited paragraph sync) for
//! [`super::TaffyStoreLayout`].
//!
//! Full-tree walks from `root` still run on initial load, resets, root changes, `@media`
//! display-reshaping changes, or when more than [`MAX_INHERIT_DIRTY_ROOTS`] distinct roots are
//! dirtied in one frame. Localized edits (typography, direction, child-list mutations, or
//! `display: contents` flips) walk only their disjoint dirty subtrees using each root's already
//! committed parent `(resolved_rtl, resolved_text)`.

use nativeview_engine::InteractionTracker;
use nativeview_store::{ChangeSet, NodeId, NodeStore};
use nativeview_tables::tables::{Direction as NvDirection, Display as NvDisplay, Responsive};

use crate::{ResolvedTextStyle, resolve_inherited_text};

use super::container::scope::committed_container_scope;
use super::{TaffyStoreLayout, gen_tag};
use super::responsive::text::ResponsiveTextEnv;
use super::transform_cb::has_effective_transform;

/// Cap on distinct localized inheritance roots per frame; overflowing falls back to a full walk.
pub(super) const MAX_INHERIT_DIRTY_ROOTS: usize = 16;

const _: () = assert!(MAX_INHERIT_DIRTY_ROOTS <= u16::BITS as usize);

impl TaffyStoreLayout {
    /// Reconciles Flex/Grid `box_children` ordering after new `@container` environments commit.
    pub(super) fn reconcile_cq_order_changes(&mut self, store: &NodeStore, root: NodeId, interaction: Option<&InteractionTracker>) -> bool {
        let (mut changed, mut write) = (false, 0usize);
        for read in 0..self.ordered_parents.len() {
            let pid = self.ordered_parents[read];
            let idx = pid.index();
            if !store.is_live(pid) || store.is_inline(pid) || store.is_inline_context_root(pid)
                || store.children(pid).is_empty()
                || idx >= self.was_ordered.len()
                || (!self.was_ordered[idx] && !self.box_children.is_flattened(pid))
            {
                if idx < self.ordered_parent_marks.len()
                    && self.ordered_parent_marks[idx] == (self.ordered_parent_epoch, pid.generation())
                {
                    self.ordered_parent_marks[idx] = (0, 0);
                }
                continue;
            }
            self.ordered_parents[write] = pid;
            write += 1;
            self.resp_order_scratch.clear();
            self.resp_order_scratch.extend_from_slice(self.box_children.get(store, pid));
            {
                let env = display_env!(self, interaction);
                let extras = if pid == root { self.top_layer.hoisted() } else { &[] };
                self.box_children.rebuild(store, &self.top_layer, pid, extras, &env);
            }
            if self.box_children.get(store, pid) != self.resp_order_scratch.as_slice() {
                self.mark_dirty(store, pid);
                changed = true;
            }
        }
        self.ordered_parents.truncate(write);
        changed
    }

    /// Nearest live non-`display: contents` ancestor of `id` (climbing through contents wrappers).
    pub(super) fn nearest_box_parent(&self, store: &NodeStore, id: NodeId) -> Option<NodeId> {
        let mut cur = store.parent(id).filter(|&p| p != id);
        for _ in 0..crate::MAX_TREE_DEPTH {
            let p = cur.filter(|&p| store.is_live(p))?;
            if !self.was_contents.get(p.index()).copied().unwrap_or(false) { return Some(p); }
            cur = store.parent(p).filter(|&gp| gp != p);
        }
        None
    }

    #[inline]
    pub(super) fn mark_inherit_full(&mut self) {
        self.inherit_dirty = true;
        self.inherit_full = true;
        self.inherit_dirty_roots.clear();
        self.committed_store_rev = None;
    }

    /// Schedules a localized inheritance walk rooted at `id`.
    ///
    /// When `promote_box_parent` is `true` (child-list changes, `display: contents` flips,
    /// inline/box transitions, or `Responsive` edits that may alter `display: contents`), the root
    /// is promoted to its nearest box-generating (non-`display: contents`) ancestor so that
    /// ancestor rebuilds its flattened `box_children`.
    pub(super) fn enqueue_inherit_root(
        &mut self,
        store: &NodeStore,
        id: NodeId,
        promote_box_parent: bool,
        interaction: Option<&InteractionTracker>,
    ) {
        self.inherit_dirty = true;
        self.committed_store_rev = None;
        if self.inherit_full || self.counts_dirty || self.inherit_walks == 0 {
            self.inherit_full = true;
            self.inherit_dirty_roots.clear();
            return;
        }
        if !store.is_live(id) {
            return;
        }
        let root_id = self.last_viewport.map_or(NodeId::ROOT, |(r, _, _)| r);
        let mut target = id;
        // An inline run, or an out-of-flow root nested in one (an open overlay card under a
        // link), restarts from its paragraph root: runs hold no committed box state.
        if store.is_inline(target) || store.parent(target).is_some_and(|p| store.is_inline(p)) {
            let mut anc = Some(target).filter(|&t| store.is_inline(t)).or(store.parent(target));
            for _ in 0..crate::MAX_TREE_DEPTH {
                match anc {
                    Some(p) if store.is_inline(p) => anc = store.parent(p).filter(|&gp| gp != p),
                    _ => break,
                }
            }
            match anc {
                Some(ctx) => target = ctx,
                None => return,
            }
        }
        if promote_box_parent {
            let flipped_contents = display_env!(self, interaction).is_display_contents(store, target)
                != self.was_contents.get(target.index()).copied().unwrap_or(false);
            if flipped_contents
                && target != root_id
                && let Some(p) = store.parent(target).filter(|&p| p != target)
            {
                target = p;
            }
            for _ in 0..crate::MAX_TREE_DEPTH {
                if target == root_id {
                    break;
                }
                let idx = target.index();
                let is_contents = self.was_contents.get(idx).copied().unwrap_or(false)
                    || display_env!(self, interaction).is_display_contents(store, target);
                if !is_contents {
                    break;
                }
                match store.parent(target).filter(|&p| p != target) {
                    Some(p) => target = p,
                    None => break,
                }
            }
        }
        if target == root_id {
            self.inherit_full = true;
            self.inherit_dirty_roots.clear();
            return;
        }
        if self.inherit_dirty_roots.contains(&target) {
            return;
        }
        if self.inherit_dirty_roots.len() >= MAX_INHERIT_DIRTY_ROOTS {
            self.inherit_full = true;
            self.inherit_dirty_roots.clear();
            return;
        }
        self.inherit_dirty_roots.push(target);
    }

    /// Returns `true` when every box-parent child-list edit in `changes.children` and every
    /// previously-laid-out removal in `changes.removed` stays strictly inside valid committed
    /// relayout boundaries with zero live nodes detached into orphanhood, allowing incremental
    /// boundary relayout instead of a full-root pass.
    pub(super) fn is_boundary_contained_topology_edit(
        &self,
        store: &NodeStore,
        changes: &ChangeSet,
        root: NodeId,
    ) -> bool {
        if self.boundary_candidate_count == 0
            || self.full_layout_needed
            || self.rect_valid_gen == 0
        {
            return false;
        }
        if !changes.removed.is_empty()
            && (self.anchored_node_count > 0 || !self.active_in_tree_anchors.is_empty())
        {
            return false;
        }
        let in_hidden_subtree = |mut cur: NodeId| -> bool {
            for _ in 0..=crate::MAX_TREE_DEPTH {
                if !store.is_live(cur) || cur == root || self.top_layer.is_hoisted(cur) {
                    return false;
                }
                let cidx = cur.index();
                if !self
                    .style_flags
                    .get(cidx)
                    .is_some_and(|f| f.contains(super::responsive::sync::NodeStyleFlags::HAS_STATE_BOX))
                    && display_env!(self, None).is_display_none(store, cur)
                {
                    return true;
                }
                let Some(p) = store.parent(cur).filter(|&p| p != cur) else {
                    return false;
                };
                cur = p;
            }
            false
        };
        for &r in &changes.removed {
            let ridx = r.index();
            if ridx >= self.rect_gen.len() || (self.rect_gen[ridx] == 0 && !self.was_contents[ridx]) { continue; }
            let Some(anc) = self.live_inherit_ancestor(store, r) else { return false; };
            if !self.has_valid_boundary_at_or_above(store, anc, root) && !in_hidden_subtree(anc) { return false; }
        }
        for &p in &changes.children {
            if store.is_inline(p) || store.is_inline_context_root(p) { continue; }
            if !store.is_live(p) { return false; }
            let pidx = p.index();
            if pidx >= self.node_gens.len() || self.node_gens[pidx] != gen_tag(p) { return false; }
            if !self.has_valid_boundary_at_or_above(store, p, root) && !in_hidden_subtree(p) { return false; }
            let prev = self.prev_child_count.get(pidx).copied().unwrap_or(0) as usize;
            let mut kept = 0usize;
            for &c in store.children(p) {
                if store.is_inline(c) { continue; }
                let cidx = c.index();
                if cidx < self.node_gens.len() && self.node_gens[cidx] == gen_tag(c) && self.inherit_parent[cidx] == p { kept += 1; }
            }
            let mut removed_from_p = 0usize;
            for &r in &changes.removed {
                let ridx = r.index();
                if ridx < self.node_gens.len() && self.node_gens[ridx] == gen_tag(r) && self.inherit_parent[ridx] == p {
                    removed_from_p += 1;
                }
            }
            if kept + removed_from_p != prev {
                return false;
            }
        }
        true
    }

    /// Walks `self.inherit_parent` upward from a removed node `id` to its nearest still-live box
    /// ancestor, returning `None` if no live ancestor is found.
    pub(super) fn live_inherit_ancestor(&self, store: &NodeStore, id: NodeId) -> Option<NodeId> {
        let mut cur = self.inherit_parent.get(id.index()).copied().unwrap_or(NodeId::NULL);
        for _ in 0..=crate::MAX_TREE_DEPTH {
            if cur.is_null() {
                return None;
            }
            if store.is_live(cur) {
                return Some(cur);
            }
            let next = self
                .inherit_parent
                .get(cur.index())
                .copied()
                .unwrap_or(NodeId::NULL);
            if next == cur {
                return None;
            }
            cur = next;
        }
        None
    }

    #[inline]
    fn mark_inherit_must_visit(&mut self, id: NodeId, epoch: u32) {
        let idx = id.index();
        if idx >= self.inherit_must_visit_marks.len() {
            self.inherit_must_visit_marks.resize(idx + 1, 0);
        }
        self.inherit_must_visit_marks[idx] = epoch;
    }

    /// Validates and deduplicates `self.inherit_dirty_roots` against `root`. Returns `true` when a
    /// full-tree walk from `root` must run instead of subtree walks.
    fn resolve_inherit_roots(&mut self, store: &NodeStore, root: NodeId) -> bool {
        if self.inherit_full || self.counts_dirty || self.inherit_walks == 0 {
            return true;
        }
        let len = self.inherit_dirty_roots.len();
        if len == 0 {
            return false;
        }
        self.inherit_must_visit_epoch = self.inherit_must_visit_epoch.wrapping_add(1);
        if self.inherit_must_visit_epoch == 0 {
            self.inherit_must_visit_marks.fill(0);
            self.inherit_must_visit_epoch = 1;
        }
        let mark_epoch = self.inherit_must_visit_epoch;
        debug_assert!(len <= MAX_INHERIT_DIRTY_ROOTS);
        let mut keep_mask = 0u16;
        for read in 0..len {
            let r = self.inherit_dirty_roots[read];
            if !store.is_live(r) || store.is_inline(r) {
                continue;
            }
            if r == root {
                return true;
            }
            let Some(parent) = store.parent(r) else {
                // Detached orphan outside `root`: unreachable from `root`.
                continue;
            };
            // Verify `r` reaches `root` and track the nearest live dirty ancestor without
            // mutating `self.inherit_dirty_roots` during the scan.
            let mut cur = Some(parent);
            let mut reached_root = false;
            let mut covered_by: Option<NodeId> = None;
            for _ in 0..=crate::MAX_TREE_DEPTH {
                let Some(p) = cur else {
                    break;
                };
                if !store.is_live(p) {
                    break;
                }
                if covered_by.is_none() && self.inherit_dirty_roots[..len].contains(&p) {
                    covered_by = Some(p);
                }
                if p == root {
                    reached_root = true;
                    break;
                }
                cur = store.parent(p).filter(|&gp| gp != p);
            }
            if !reached_root {
                continue;
            }
            if let Some(anc) = covered_by {
                // Mark every node on `r..anc` so `anc`'s localized walk descends to `r` even when
                // `anc`'s own `(rtl, text)` did not change (e.g. sibling append + child style edit).
                let mut walk = Some(r);
                for _ in 0..=crate::MAX_TREE_DEPTH {
                    let Some(nid) = walk else {
                        break;
                    };
                    if nid == anc {
                        break;
                    }
                    self.mark_inherit_must_visit(nid, mark_epoch);
                    walk = store.parent(nid).filter(|&gp| gp != nid);
                }
                continue;
            }
            // Parent must already hold committed inheritance state from an earlier walk.
            let pidx = parent.index();
            if pidx >= self.node_gens.len() || self.node_gens[pidx] != gen_tag(parent) {
                return true;
            }
            keep_mask |= 1u16 << read;
        }
        let mut write = 0usize;
        for read in 0..len {
            if (keep_mask & (1u16 << read)) != 0 {
                self.inherit_dirty_roots[write] = self.inherit_dirty_roots[read];
                write += 1;
            }
        }
        self.inherit_dirty_roots.truncate(write);
        false
    }

    pub(super) fn direction_changed(
        &self,
        store: &NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        let parent_rtl = store
            .parent(id)
            .is_some_and(|p| self.resolved_rtl.get(p.index()).copied().unwrap_or(false));
        let rtl = match display_env!(self, interaction).own_direction(store, id) {
            NvDirection::Ltr => false,
            NvDirection::Rtl => true,
            NvDirection::Inherit => parent_rtl,
        };
        self.resolved_rtl.get(id.index()).copied() != Some(rtl)
    }

    pub(super) fn display_change_reshapes_boxes(&self, store: &NodeStore, id: NodeId, interaction: Option<&InteractionTracker>) -> bool {
        let env = display_env!(self, interaction);
        let idx = id.index();
        if env.is_display_contents(store, id) != self.was_contents.get(idx).copied().unwrap_or(false) {
            return true;
        }
        if !store.children(id).is_empty() {
            let now_ordered = matches!(env.display(store, id), NvDisplay::Flex | NvDisplay::InlineFlex | NvDisplay::Grid);
            let kids = self.box_children.get(store, id);
            let now_reordered = now_ordered && kids.iter().any(|&c| env.effective_order(store, c) != 0);
            if now_reordered != self.box_children.is_ordered(id) { return true; }
            if now_ordered && !self.was_ordered.get(idx).copied().unwrap_or(false)
                && self.responsive_node_count > 0 && kids.iter().any(|&c| store.has::<Responsive>(c))
            { return true; }
        }
        false
    }

    pub(super) fn propagate_inheritance(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        interaction: Option<&InteractionTracker>,
    ) {
        if !self.inherit_dirty {
            return;
        }
        let do_full = self.resolve_inherit_roots(store, root);
        self.inherit_dirty = false;
        self.inherit_full = false;
        if self.counts_dirty {
            self.rebuild_responsive_counters(store);
        }
        self.inherit_stack.clear();
        if do_full {
            self.inherit_dirty_roots.clear();
            self.ordered_parents.clear();
            self.ordered_parent_epoch = self.ordered_parent_epoch.wrapping_add(1);
            if self.ordered_parent_epoch == 0 {
                self.ordered_parent_marks.fill((0, 0));
                self.ordered_parent_epoch = 1;
            }
            self.inherit_walks = self.inherit_walks.wrapping_add(1);
            self.full_inherit_walks = self.full_inherit_walks.wrapping_add(1);
            self.inherit_stack.push((
                root,
                false,
                ResolvedTextStyle::default(),
                self.responsive_env_changed,
            ));
        } else {
            if self.inherit_dirty_roots.is_empty() {
                self.committed_store_rev = Some((store.instance_id(), store.frame()));
                return;
            }
            self.inherit_walks = self.inherit_walks.wrapping_add(1);
            for i in (0..self.inherit_dirty_roots.len()).rev() {
                let r = self.inherit_dirty_roots[i];
                let Some(p) = store.parent(r) else {
                    continue;
                };
                let pidx = p.index();
                self.inherit_stack.push((
                    r,
                    self.resolved_rtl[pidx],
                    self.resolved_text[pidx],
                    self.responsive_env_changed,
                ));
            }
            self.inherit_dirty_roots.clear();
        }

        let mark_epoch = self.inherit_must_visit_epoch;
        let resp_mark_epoch = self.responsive_dirty_epoch;
        while let Some((id, parent_rtl, parent_text, parent_force_resp)) = self.inherit_stack.pop() {
            if !store.is_live(id) {
                continue;
            }
            let idx = id.index();
            let force_resp = parent_force_resp
                || (self.responsive_changed_this_pass
                    && self.responsive_dirty_marks.get(idx).copied() == Some(resp_mark_epoch));
            if store.is_inline(id) {
                // An inline run has no box, but its out-of-flow descendants (open overlay cards)
                // do and inherit through it: record its `(rtl, text)` and keep descending.
                let rtl = match display_env!(self, interaction).own_direction(store, id) {
                    NvDirection::Inherit => parent_rtl,
                    NvDirection::Ltr => false,
                    NvDirection::Rtl => true,
                };
                let text = resolve_inherited_text(store, id, parent_text);
                self.resolved_rtl[idx] = rtl;
                self.resolved_text[idx] = text;
                for &child in store.children(id).iter().rev() {
                    self.inherit_stack.push((child, rtl, text, force_resp));
                }
                continue;
            }
            self.inherit_nodes_visited = self.inherit_nodes_visited.wrapping_add(1);
            let was_visited = self.node_gens[idx] == gen_tag(id);
            let rtl = match display_env!(self, interaction).own_direction(store, id) {
                NvDirection::Inherit => parent_rtl,
                NvDirection::Ltr => false,
                NvDirection::Rtl => true,
            };

            let text = resolve_inherited_text(store, id, parent_text);
            let dir_changed = !was_visited || self.resolved_rtl[idx] != rtl;
            let text_changed = !was_visited || !self.resolved_text[idx].style_eq(&text);

            self.node_gens[idx] = gen_tag(id);
            self.inherit_parent[idx] = if id == root {
                NodeId::NULL
            } else {
                store.parent(id).unwrap_or(NodeId::NULL)
            };
            self.resolved_rtl[idx] = rtl;
            let env = display_env!(self, interaction);
            let contents = id != root && env.is_display_contents(store, id);
            let now_ordered = matches!(
                env.display(store, id),
                NvDisplay::Flex | NvDisplay::InlineFlex | NvDisplay::Grid
            );
            let ordered_changed = !was_visited || self.was_ordered[idx] != now_ordered;
            self.was_ordered[idx] = now_ordered;
            let mark = (self.ordered_parent_epoch, id.generation());
            if !contents
                && !store.is_inline_context_root(id)
                && !store.children(id).is_empty()
                && (now_ordered || self.box_children.is_flattened(id))
                && idx < self.ordered_parent_marks.len()
                && self.ordered_parent_marks[idx] != mark
            {
                self.ordered_parent_marks[idx] = mark;
                self.ordered_parents.push(id);
            }
            let contents_changed = !was_visited || self.was_contents[idx] != contents || ordered_changed;
        if self.was_contents[idx] != contents {
            self.was_contents[idx] = contents;
            self.mark_dirty(store, id);
            if !do_full && id != root {
                let mut anc = store.parent(id);
                for _ in 0..crate::MAX_TREE_DEPTH {
                    match anc {
                        Some(p) if p != root && self.was_contents.get(p.index()).copied().unwrap_or(false) => {
                            anc = store.parent(p).filter(|&gp| gp != p);
                        }
                        _ => break,
                    }
                }
                if let Some(p) = anc && store.is_live(p) && !store.is_inline_context_root(p) {
                    let env = display_env!(self, interaction);
                    let extras = if p == root { self.top_layer.hoisted() } else { &[] };
                    self.box_children.rebuild(store, &self.top_layer, p, extras, &env);
                    if p == root { self.full_layout_needed = true; }
                    self.mark_dirty(store, p);
                }
            }
        }
            self.was_transformed[idx] =
                has_effective_transform(store, id, &display_env!(self, interaction), interaction);
            self.resolved_text[idx] = text;

            if store.is_inline_context_root(id) {
                let scopes = &self.resolved_container_scope;
                let lookup = |n: NodeId| committed_container_scope(scopes, n);
                let resp_env = (self.responsive_node_count > 0).then_some(ResponsiveTextEnv {
                    media: &self.media_env,
                    container_scope_of: &lookup,
                    container_records: Some(&self.container_records),
                });
                let (para_layout_changed, _) = if force_resp {
                    self.paragraphs.recompile_paragraph(
                        store,
                        id,
                        parent_text,
                        parent_rtl,
                        interaction,
                        resp_env,
                    )
                } else {
                    self.paragraphs.sync_inherited_paragraph(
                        store,
                        id,
                        parent_text,
                        parent_rtl,
                        interaction,
                        resp_env,
                    )
                };
                if idx < self.para_last_env_hash.len() {
                    self.para_last_env_hash[idx] = 0;
                }
                if force_resp {
                    if idx < self.caches.len() {
                        self.caches[idx].clear();
                    }
                    if idx < self.cached_env_hash.len() {
                        self.cached_env_hash[idx] = 0;
                    }
                }
                if dir_changed || para_layout_changed || force_resp {
                    self.mark_dirty(store, id);
                }
                self.prev_child_count[idx] = 0;
                self.box_children.release(idx);
                // The paragraph's runs are compiled above; descend only to reach out-of-flow
                // roots inside them, which lay out as boxes (hoisted into the top layer).
                for &child in store.children(id).iter().rev() {
                    self.inherit_stack.push((child, rtl, text, force_resp));
                }
                continue;
            }
            if dir_changed || ordered_changed {
                self.mark_dirty(store, id);
            }
            if id != root {
                if contents {
                    self.hoisted.release(idx);
                    self.box_children.release(idx);
                } else {
                    let env = display_env!(self, interaction);
                    self.box_children
                        .rebuild(store, &self.top_layer, id, &[], &env);
                }
            }

            let children = store.children(id);
            let can_skip_unchanged = !do_full
                && was_visited
                && !dir_changed
                && !text_changed
                && !contents_changed
                && !force_resp;
            let mut box_child_count = 0u32;
            for &child in children.iter().rev() {
                if store.is_inline(child) {
                    continue;
                }
                box_child_count = box_child_count.saturating_add(1);
                if can_skip_unchanged {
                    let cidx = child.index();
                    if cidx < self.node_gens.len()
                        && self.node_gens[cidx] == gen_tag(child)
                        && self.inherit_parent[cidx] == id
                        && !self.was_contents[cidx]
                        && !display_env!(self, interaction).is_display_contents(store, child)
                        && self.inherit_must_visit_marks.get(cidx).copied() != Some(mark_epoch)
                    {
                        continue;
                    }
                }
                self.inherit_stack.push((child, rtl, text, force_resp));
            }
            self.prev_child_count[idx] = box_child_count;
        }
        // Root caches are cleared by `reshape_top_layer` whenever the hoisted set changes.
        if do_full && store.is_live(root) && !store.is_inline_context_root(root) {
            let env = display_env!(self, interaction);
            self.box_children
                .rebuild(store, &self.top_layer, root, self.top_layer.hoisted(), &env);
        }
        self.box_children.compact_if_fragmented();
        self.committed_store_rev = Some((store.instance_id(), store.frame()));
    }
}
