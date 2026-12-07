//! Change-set synchronization, invalidation, and box-tree inheritance propagation for
//! [`TaffyStoreLayout`].

use nativeview_abi::table::effect;
use nativeview_engine::InteractionTracker;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{
    Direction as NvDirection, Interaction, Layout as NvLayout, Overlay, Responsive,
    Transform as TransformTable, Typography,
};
use taffy::tree::ClearState;

use crate::{InheritedText, ResolvedBoxEdges, ResolvedTextStyle};

use super::container::scope::committed_container_scope;
use super::responsive::text::ResponsiveTextEnv;
use super::transform_cb::{has_effective_transform, subtree_has_out_of_flow};
use crate::scene::state_rules_patch_box;
use super::responsive::sync::NodeStyleFlags;
use super::{TaffyStoreLayout, UnroundedBox};

impl TaffyStoreLayout {
    /// Invalidates cached Taffy entries for all layout/measure/structural changes in `changes`.
    pub fn sync_changes(&mut self, store: &NodeStore, changes: &ChangeSet) {
        self.sync_changes_with_interaction(store, changes, None);
    }

    /// Invalidates cached Taffy entries for `changes`, factoring in `interaction` state rules.
    pub fn sync_changes_with_interaction(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        interaction: Option<&InteractionTracker>,
    ) {
        self.ensure_capacity(store.capacity());
        // Refresh `style_flags` and responsive/container counters BEFORE `top_layer.sync`,
        // `enqueue_inherit_root`, and `paragraphs.sync_changes` so `0 -> 1` transitions enable
        // `display_env!` media/container resolution on the very same commit.
        for &id in &changes.removed {
            let idx = id.index();
            if idx < self.style_flags.len() {
                self.set_style_flags(idx, NodeStyleFlags::empty());
            }
        }
        for &id in &changes.created {
            if store.is_live(id) {
                self.sync_node_responsive_counters(store, id);
            }
        }
        if let Some(resp_td) = changes.table(Responsive::slot()) {
            for &id in resp_td.nodes.iter().chain(&resp_td.detached) {
                if store.is_live(id) {
                    self.sync_node_responsive_counters(store, id);
                }
            }
            self.responsive_changed_this_pass = true;
            // `@media { display: none }` or `show_on` on open overlays/ancestors may flip hoisting.
            self.top_layer.invalidate();
        }
        let flag_words = super::responsive::LAYOUT_FLAG_WORD_MASK;
        if let Some(layout_td) = changes.table(NvLayout::slot()) {
            for (&id, &m) in layout_td.nodes.iter().zip(&layout_td.masks) {
                if (m & flag_words) != 0 && store.is_live(id) {
                    self.sync_node_responsive_counters(store, id);
                }
            }
            for &id in &layout_td.detached {
                if store.is_live(id) {
                    self.sync_node_responsive_counters(store, id);
                }
            }
        }
        // A state rule may patch `position` (OOF candidacy), `container_type`, or `display`.
        if let Some(td) = changes.table(Interaction::slot()) {
            for &id in td.nodes.iter().chain(&td.detached) {
                if store.is_live(id) {
                    self.sync_node_responsive_counters(store, id);
                }
            }
        }

        // Hoisting changes reshape only the affected DOM parents and the root (below), never the
        // whole box tree: a `display` / `OPEN` change triggers the inheritance
        // walk only when it flips `display: contents` (or direction).
        let top_layer_changed =
            self.top_layer
                .sync(store, changes, &display_env!(self, interaction));

        let root_id = self.last_viewport.map_or(NodeId::ROOT, |(r, _, _)| r);
        let dir_bit = 1u32 << NvLayout::DIRECTION.word();
        let disp_bit = 1u32 << NvLayout::DISPLAY.word();
        let layout_bits = dir_bit | disp_bit;
        if let Some(td) = changes.table(NvLayout::slot()) {
            for &id in &td.detached {
                if !store.is_inline(id) {
                    self.enqueue_inherit_root(store, id, true, interaction);
                }
            }
            for (&id, &m) in td.nodes.iter().zip(&td.masks) {
                if !store.is_inline(id) && m & layout_bits != 0 {
                    if m & disp_bit != 0
                        && self.display_change_reshapes_boxes(store, id, interaction)
                    {
                        self.enqueue_inherit_root(store, id, true, interaction);
                    } else if m & dir_bit != 0 && self.direction_changed(store, id, interaction) {
                        self.enqueue_inherit_root(store, id, false, interaction);
                    }
                }
            }
        }
        for (slot, bit) in [(Overlay::slot(), 1u32 << Overlay::OPTIONS.word())] {
            if let Some(td) = changes.table(slot) {
                for (&id, &m) in td.nodes.iter().zip(&td.masks) {
                    if m & bit != 0 && !store.is_inline(id) && self.display_change_reshapes_boxes(store, id, interaction) {
                        self.enqueue_inherit_root(store, id, true, interaction);
                    }
                }
                for &id in &td.detached {
                    if !store.is_inline(id) && self.display_change_reshapes_boxes(store, id, interaction) {
                        self.enqueue_inherit_root(store, id, true, interaction);
                    }
                }
            }
        }
        // Non-inline Typography edits require subtree inheritance propagation; pure inline edits
        // are handled O(1) directly inside `ParagraphStore::sync_changes`.
        if let Some(td) = changes.table(Typography::slot()) {
            for &id in td.nodes.iter().chain(&td.detached) {
                if !store.is_inline(id) {
                    self.enqueue_inherit_root(store, id, false, interaction);
                }
            }
        }
        let responsive_changed = if let Some(td) = changes.table(Responsive::slot()) {
            for &id in td.nodes.iter().chain(&td.detached) {
                if !store.is_inline(id) {
                    self.enqueue_inherit_root(store, id, true, interaction);
                }
            }
            true
        } else {
            false
        };
        let box_topology_changed = changes.created.iter().any(|&id| !store.is_inline(id))
            || changes.removed.iter().any(|&id| self.paragraphs.owner_paragraph(id).is_none())
            || changes.children.iter().any(|&id| !store.is_inline(id) && !store.is_inline_context_root(id));
        if box_topology_changed {
            for &id in &changes.children {
                if !store.is_inline(id) && !store.is_inline_context_root(id) {
                    self.enqueue_inherit_root(store, id, true, interaction);
                }
            }
            for &id in &changes.created {
                if store.is_live(id) && !store.is_inline(id) {
                    if id == root_id {
                        self.mark_inherit_full();
                    } else if store.parent(id).is_none_or(|p| !changes.children.contains(&p)) {
                        self.enqueue_inherit_root(store, id, true, interaction);
                    }
                }
            }
            if !changes.removed.is_empty() && !self.inherit_dirty {
                self.committed_store_rev = None;
            }
        }
        if changes.children.iter().any(|&id| !store.is_inline(id) && !store.is_inline_context_root(id)) {
            self.full_layout_needed = true;
        }
        if box_topology_changed
            || responsive_changed
            || (self.responsive_node_count > 0
                && changes.children.iter().any(|&id| store.is_inline_context_root(id) || store.is_inline(id)))
        {
            self.responsive_tree_dirty = true;
        }

        // Sync compiled paragraphs (lifting inline edits to owning paragraph roots). Defer
        // compilation only when a full-tree inheritance walk will visit every paragraph anyway;
        // localized subtree walks leave untouched branches to this pass.
        let scopes = &self.resolved_container_scope;
        let lookup = |n: NodeId| committed_container_scope(scopes, n);
        self.paragraphs.sync_changes(
            store,
            changes,
            InheritedText {
                text: &self.resolved_text,
                rtl: &self.resolved_rtl,
                responsive: (self.responsive_node_count > 0).then_some(ResponsiveTextEnv {
                    media: &self.media_env,
                    container_scope_of: &lookup,
                    container_records: Some(&self.container_records),
                }),
            },
            interaction,
            self.inherit_full,
        );
        if !self.paragraphs.box_to_inline_transitions().is_empty()
            || !self.paragraphs.inline_to_box_transitions().is_empty()
        {
            self.full_layout_needed = true;
            if self.responsive_node_count > 0 {
                self.responsive_tree_dirty = true;
            }
        }

        for &id in &changes.removed {
            let idx = id.index();
            if idx < self.caches.len() {
                if self.rect_gen[idx] != 0 || self.was_contents[idx] {
                    self.layout_dirty = true;
                    self.full_layout_needed = true;
                }
                self.caches[idx].clear();
                self.boxes[idx] = UnroundedBox::default();
                if self.capture_box_edges && idx < self.box_edges.len() {
                    self.box_edges[idx] = ResolvedBoxEdges::default();
                }
                self.rects[idx] = nativeview_engine::LayoutRect::default();
                self.rect_gen[idx] = 0;
                self.node_gens[idx] = 0;
                self.resolved_rtl[idx] = false;
                self.was_contents[idx] = false;
                self.was_transformed[idx] = false;
                if idx < self.cached_env_hash.len() {
                    self.cached_env_hash[idx] = 0;
                    self.para_last_env_hash[idx] = 0;
                }
                self.container_records.clear_slot(idx);
                self.boundary_records.clear_slot(idx);
                self.resolved_container_scope.clear_slot(idx);
                self.anchor_fallbacks.clear_slot(idx);
                self.resolved_text[idx] = ResolvedTextStyle::default();
                self.hoisted.release(idx);
                self.box_children.release(idx);
            }
        }
        for &id in &changes.created {
            if !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            let idx = id.index();
            self.caches[idx].clear();
            self.boxes[idx] = UnroundedBox::default();
            if self.capture_box_edges && idx < self.box_edges.len() {
                self.box_edges[idx] = ResolvedBoxEdges::default();
            }
            self.rects[idx] = nativeview_engine::LayoutRect::default();
            self.rect_gen[idx] = 0;
            // Leave `node_gens[idx] = 0` (unvisited) until `propagate_inheritance` /
            // `commit_round_walk` resolves this node, so `resolve_inherit_roots` detects unvisited
            // parents accurately and slot-reused nodes always report in `changed_rects`.
            self.node_gens[idx] = 0;
            self.was_contents[idx] = false;
            self.was_transformed[idx] =
                has_effective_transform(store, id, &display_env!(self, interaction), interaction);
            if idx < self.cached_env_hash.len() {
                self.cached_env_hash[idx] = 0;
                self.para_last_env_hash[idx] = 0;
            }
            self.container_records.clear_slot(idx);
            self.boundary_records.clear_slot(idx);
            self.resolved_container_scope.clear_slot(idx);
            self.hoisted.release(idx);
            self.box_children.release(idx);
            self.mark_dirty(store, id);
        }
        if let Some(resp_td) = changes.table(Responsive::slot()) {
            for &id in resp_td.nodes.iter().chain(&resp_td.detached) {
                if store.is_live(id) {
                    if id.index() < self.para_last_env_hash.len() {
                        self.para_last_env_hash[id.index()] = 0;
                    }
                    if store.is_inline(id) {
                        if let Some(owner) = self.paragraphs.owner_paragraph(id)
                            && store.is_live(owner)
                        {
                            if owner.index() < self.para_last_env_hash.len() {
                                self.para_last_env_hash[owner.index()] = 0;
                            }
                            self.mark_dirty(store, owner);
                        }
                    } else {
                        self.mark_dirty(store, id);
                    }
                }
            }
        }
        for &id in &changes.children {
            if !store.is_inline(id) && !store.is_inline_context_root(id) {
                self.mark_dirty(store, id);
            }
        }
        for (&id, &fx) in changes.touched.iter().zip(changes.effects.iter()) {
            if store.is_inline(id) {
                continue;
            }
            if fx & effect::LAYOUT != 0
                || (fx & effect::MEASURE != 0
                    && (!store.is_inline_context_root(id)
                        || (!self.measure_hooks.is_empty()
                            && self
                                .paragraphs
                                .paragraph_view(store, id)
                                .is_none_or(|p| p.text.len == 0 || p.run_count == 0))))
            {
                self.mark_dirty(store, id);
            }
        }
        for slot in [TransformTable::slot(), Interaction::slot()] {
            if let Some(td) = changes.table(slot) {
                for &id in td.nodes.iter().chain(&td.detached) {
                    if store.is_live(id) && !store.is_inline(id) {
                        let env = display_env!(self, interaction);
                        let now_tf = has_effective_transform(store, id, &env, interaction);
                        if self.was_transformed[id.index()] != now_tf {
                            self.was_transformed[id.index()] = now_tf;
                            if subtree_has_out_of_flow(store, id, &env) {
                                self.mark_dirty(store, id);
                            }
                        }
                    }
                }
            }
        }
        for i in 0..self.paragraphs.box_to_inline_transitions().len() {
            let id = self.paragraphs.box_to_inline_transitions()[i];
            let idx = id.index();
            self.sync_node_responsive_counters(store, id);
            if idx < self.caches.len() {
                self.caches[idx].clear();
                self.boxes[idx] = UnroundedBox::default();
                self.rects[idx] = nativeview_engine::LayoutRect::default();
                self.rect_gen[idx] = 0;
                self.container_records.clear_slot(idx);
                self.boundary_records.clear_slot(idx);
                self.hoisted.release(idx);
                self.box_children.release(idx);
            }
            if let Some(p) = store.parent(id) {
                self.enqueue_inherit_root(store, p, true, interaction);
                self.mark_dirty(store, p);
            } else {
                self.mark_inherit_full();
            }
        }
        for i in 0..self.paragraphs.inline_to_box_transitions().len() {
            let id = self.paragraphs.inline_to_box_transitions()[i];
            self.sync_node_responsive_counters(store, id);
            if let Some(p) = store.parent(id) {
                self.enqueue_inherit_root(store, p, true, interaction);
            } else {
                self.mark_inherit_full();
            }
            self.mark_dirty(store, id);
        }
        for i in 0..self.paragraphs.dirty_layout_paragraphs().len() {
            let pid = self.paragraphs.dirty_layout_paragraphs()[i];
            self.mark_dirty(store, pid);
        }
        if top_layer_changed {
            self.reshape_top_layer(store, root_id, interaction);
        }
        if self.inherit_dirty || self.layout_dirty {
            self.dry.invalidate();
        }
        if !self.inherit_dirty && self.committed_store_rev.is_some() {
            // Inherited state is untouched by this commit: dry runs may keep reusing it.
            self.committed_store_rev = Some((store.instance_id(), store.frame()));
        }
    }

    /// After a pass committed new `@container` environments, re-resolves hoisting against them.
    /// Returns `true` (with the box lists reshaped) when the hoisted set changed.
    pub(super) fn refresh_top_layer_after_pass(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        if self.container_node_count == 0 {
            return false;
        }
        self.top_layer.invalidate();
        let changed = self
            .top_layer
            .refresh(store, root, &display_env!(self, interaction));
        if changed {
            self.reshape_top_layer(store, root, interaction);
        }
        changed
    }

    /// Re-attaches top-layer roots whose state changed without an inheritance walk: each one's
    /// nearest box-generating DOM parent rebuilds its box children (dropping or regaining it)
    /// and the layout root rebuilds with the new hoisted set appended.
    pub(super) fn reshape_top_layer(
        &mut self,
        store: &NodeStore,
        root: NodeId,
        interaction: Option<&InteractionTracker>,
    ) {
        self.layout_dirty = true;
        self.full_layout_needed = true;
        if let Some(c) = self.caches.get_mut(root.index()) {
            c.clear();
        }
        if self.inherit_full {
            // The pending full inheritance walk rebuilds every list.
            return;
        }
        for i in 0..self.top_layer.transitions().len() {
            let id = self.top_layer.transitions()[i];
            if !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            if let Some(c) = self.caches.get_mut(id.index()) {
                c.clear();
            }
            let mut parent = store.parent(id);
            for _ in 0..crate::MAX_TREE_DEPTH {
                match parent {
                    Some(p)
                        if p != root
                            && display_env!(self, interaction).is_display_contents(store, p) =>
                    {
                        parent = store.parent(p).filter(|&gp| gp != p);
                    }
                    _ => break,
                }
            }
            if let Some(p) = parent
                && p != root
                && store.is_live(p)
            {
                let env = display_env!(self, interaction);
                self.box_children
                    .rebuild(store, &self.top_layer, p, &[], &env);
                self.mark_dirty(store, p);
            }
        }
        if store.is_live(root) && !store.is_inline_context_root(root) {
            let env = display_env!(self, interaction);
            self.box_children
                .rebuild(store, &self.top_layer, root, self.top_layer.hoisted(), &env);
        }
        self.box_children.compact_if_fragmented();
    }

    /// Recompiles paragraphs affected by interaction pseudo-state changes, returning
    /// `(dirty_layout_paragraphs, dirty_paint_paragraphs)`.
    pub fn sync_interaction_paragraphs(
        &mut self,
        store: &NodeStore,
        interaction: &InteractionTracker,
        dirty_nodes: &[NodeId],
    ) -> (&[NodeId], &[NodeId]) {
        let scopes = &self.resolved_container_scope;
        let lookup = |n: NodeId| committed_container_scope(scopes, n);
        let responsive = (self.responsive_node_count > 0).then_some(ResponsiveTextEnv {
            media: &self.media_env,
            container_scope_of: &lookup,
            container_records: Some(&self.container_records),
        });
        let layout_count = self
            .paragraphs
            .sync_interaction_dirty(store, interaction, dirty_nodes, responsive)
            .0
            .len();
        if layout_count > 0 {
            for i in 0..layout_count {
                let pid = self.paragraphs.dirty_layout_paragraphs()[i];
                self.mark_dirty(store, pid);
            }
            self.dry.invalidate();
        }
        // Pseudo-state `StateRules` that patch `display`/`position`/`container_type` or `Transform`
        // (containing block for OOF descendants) reflow their node (Web parity).
        for &id in dirty_nodes {
            if !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            if state_rules_patch_box(store, id) {
                if self.display_change_reshapes_boxes(store, id, Some(interaction)) {
                    self.enqueue_inherit_root(store, id, true, Some(interaction));
                }
                self.mark_dirty(store, id);
                if let Some(parent) = store.parent(id) {
                    self.mark_dirty(store, parent);
                }
                self.dry.invalidate();
            }
            let idx = id.index();
            if self.style_flags.get(idx).is_some_and(|f| f.contains(NodeStyleFlags::HAS_STATE_TRANSFORM)) {
                let env = display_env!(self, Some(interaction));
                let now_tf = has_effective_transform(store, id, &env, Some(interaction));
                if self.was_transformed.get(idx).copied().unwrap_or(false) != now_tf {
                    if idx < self.was_transformed.len() {
                        self.was_transformed[idx] = now_tf;
                    }
                    if subtree_has_out_of_flow(store, id, &env) {
                        self.mark_dirty(store, id);
                        self.dry.invalidate();
                    }
                }
            }
        }
        // The same patches on an overlay's chain re-hoist it.
        if self
            .top_layer
            .sync_nodes(store, dirty_nodes, &display_env!(self, Some(interaction)))
        {
            let root = self.last_viewport.map_or(NodeId::ROOT, |(r, _, _)| r);
            self.reshape_top_layer(store, root, Some(interaction));
            self.dry.invalidate();
        }
        (
            self.paragraphs.dirty_layout_paragraphs(),
            self.paragraphs.dirty_paint_paragraphs(),
        )
    }

    fn direction_changed(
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


    /// A `display` / hidden-input / pseudo-state change on `id` reshapes box children only when
    /// it flips whether `id` is `display: contents`.
    pub(super) fn display_change_reshapes_boxes(
        &self,
        store: &NodeStore,
        id: NodeId,
        interaction: Option<&InteractionTracker>,
    ) -> bool {
        display_env!(self, interaction).is_display_contents(store, id)
            != self.was_contents.get(id.index()).copied().unwrap_or(false)
    }

    /// Marks every live node dirty (used after full replica load or measurer swap).
    pub fn invalidate_all(&mut self, store: &NodeStore) {
        self.hoisted.reset();
        self.box_children.reset();
        self.ensure_capacity(store.capacity());
        for c in &mut self.caches {
            c.clear();
        }
        self.resolved_rtl.fill(false);
        self.resolved_text.fill(ResolvedTextStyle::default());
        self.paragraphs.reset();
        self.was_contents.fill(false);
        self.was_transformed.fill(false);
        self.top_layer.invalidate();
        self.style_flags.fill(NodeStyleFlags::empty());
        self.responsive_node_count = 0;
        self.container_node_count = 0;
        self.size_container_count = 0;
        self.anchored_node_count = 0;
        self.has_anchor_fallbacks = false;
        self.responsive_changed_this_pass = true;
        self.counts_dirty = true;
        self.responsive_tree_dirty = true;
        self.cached_env_hash.fill(0);
        self.para_last_env_hash.fill(0);
        self.container_records.reset_all();
        self.boundary_records.reset_all();
        self.dirty_boundaries.clear();
        self.resolved_container_scope.reset_all();
        self.anchor_fallbacks.reset_all();
        self.overlay_anchor_fallbacks.clear();
        self.anchor_index.clear();
        self.pass_root = None;
        self.dry.invalidate();
        self.mark_inherit_full();
        self.layout_dirty = true;
        self.full_layout_needed = true;
    }

    #[inline]
    pub(super) fn mark_dirty(&mut self, store: &NodeStore, mut id: NodeId) {
        self.layout_dirty = true;
        let root = self.last_viewport.map_or(NodeId::ROOT, |(r, _, _)| r);
        let mut steps = 0usize;
        while store.is_live(id) {
            steps += 1;
            debug_assert!(
                steps <= crate::MAX_TREE_DEPTH + 1,
                "parent cycle detected in mark_dirty at node {:?}",
                id
            );
            if steps > crate::MAX_TREE_DEPTH + 1 {
                self.full_layout_needed = true;
                break;
            }
            let idx = id.index();
            if idx >= self.caches.len() {
                self.full_layout_needed = true;
                break;
            }
            let is_hoisted = id != root && self.top_layer.is_hoisted(id);
            let cleared = self.caches[idx].clear();
            if is_hoisted {
                // Hoisted overlays are laid out directly under `root`; jump straight there so
                // already-empty DOM ancestors cannot short-circuit `caches[root]` invalidation.
                let ridx = root.index();
                if ridx < self.caches.len() {
                    self.caches[ridx].clear();
                }
                self.full_layout_needed = true;
                break;
            }
            if steps > 1 && self.try_record_dirty_boundary(id, root) {
                break;
            }
            if matches!(cleared, ClearState::AlreadyEmpty)
                && steps > 1
                && !self.was_contents[idx]
                && !self
                    .style_flags
                    .get(idx)
                    .is_some_and(|f| f.contains(NodeStyleFlags::HAS_STATE_BOX_PATCH))
                && !display_env!(self, None).is_display_contents(store, id)
            {
                break;
            }
            if id == root {
                self.full_layout_needed = true;
                break;
            }
            let Some(p) = store.parent(id) else {
                self.full_layout_needed = true;
                break;
            };
            id = p;
        }
    }
}
