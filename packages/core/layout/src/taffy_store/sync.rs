//! Change-set synchronization, invalidation, and box-tree inheritance propagation for
//! [`TaffyStoreLayout`].

use nativeview_abi::table::effect;
use nativeview_engine::InteractionTracker;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::tables::{
    GridLayout, GridTracks, Interaction, Layout as NvLayout, Overlay, Responsive,
    Transform as TransformTable, Typography,
};
use taffy::tree::ClearState;

use crate::{InheritedText, ResolvedBoxEdges, ResolvedTextStyle};

use super::container::scope::committed_container_scope;
use super::responsive::text::ResponsiveTextEnv;
use super::transform_cb::{has_effective_transform, subtree_has_out_of_flow};
use crate::scene::{state_rules_patch_box, state_rules_patch_direction};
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
        // Refresh `style_flags` and counters BEFORE `top_layer.sync` / `paragraphs.sync_changes`.
        self.sync_style_flag_tables(store, changes);
        self.sync_concentric_visual_changes(store, changes);
        self.sync_accessibility_state_rules(store, changes, interaction);

        // Hoisting changes reshape only the affected DOM parents and the root (below), never the
        // whole box tree: a `display` / `OPEN` change triggers the inheritance
        // walk only when it flips `display: contents` (or direction).
        let top_layer_changed =
            self.top_layer
                .sync(store, changes, &display_env!(self, interaction));

        let root_id = self.last_viewport.map_or(NodeId::ROOT, |(r, _, _)| r);
        let dir_bit = 1u32 << NvLayout::DIRECTION.word();
        let disp_bit = 1u32 << NvLayout::DISPLAY.word();
        let order_bit = 1u32 << NvLayout::ORDER.word();
        let layout_bits = dir_bit | disp_bit | order_bit;
        if let Some(td) = changes.table(NvLayout::slot()) {
            for &id in &td.detached {
                if store.inherits_into_boxes(id) {
                    self.enqueue_inherit_root(store, id, true, interaction);
                }
                if let Some(parent) = self.nearest_box_parent(store, id) {
                    self.enqueue_inherit_root(store, parent, false, interaction);
                    self.mark_dirty(store, parent);
                }
                self.invalidate_following_not_first_child_siblings(store, id, interaction);
            }
            for (&id, &m) in td.nodes.iter().zip(&td.masks) {
                if store.is_inline(id) && m & dir_bit != 0 && store.inherits_into_boxes(id) {
                    self.enqueue_inherit_root(store, id, false, interaction);
                }
                if !store.is_inline(id) && m & layout_bits != 0 {
                    if m & order_bit != 0
                        && let Some(parent) = self.nearest_box_parent(store, id)
                        && (self.box_children.is_ordered(parent)
                            || display_env!(self, interaction).effective_order(store, id) != 0)
                    {
                        self.enqueue_inherit_root(store, parent, false, interaction);
                        self.mark_dirty_ex(store, parent, true);
                    }
                    if m & disp_bit != 0
                        && (self.anchored_node_count > 0 || !self.active_in_tree_anchors.is_empty())
                    {
                        self.full_layout_needed = true;
                    }
                    if m & disp_bit != 0 {
                        self.invalidate_following_not_first_child_siblings(store, id, interaction);
                    }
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
                    if m & bit != 0 && !store.is_inline(id) {
                        self.invalidate_following_not_first_child_siblings(store, id, interaction);
                        if self.display_change_reshapes_boxes(store, id, interaction) {
                            self.enqueue_inherit_root(store, id, true, interaction);
                        }
                    }
                }
                for &id in &td.detached {
                    if !store.is_inline(id) {
                        self.invalidate_following_not_first_child_siblings(store, id, interaction);
                        if self.display_change_reshapes_boxes(store, id, interaction) {
                            self.enqueue_inherit_root(store, id, true, interaction);
                        }
                    }
                }
            }
        }
        self.sync_not_first_child_visibility_changes(store, changes, interaction);
        if changes.tokens_changed && store.tokens().has_bindings() {
            for (id, b) in store.tokens().iter_bindings() {
                if !b.text_color.is_none() && store.is_live(id) && store.inherits_into_boxes(id) {
                    if id == root_id {
                        self.mark_inherit_full();
                        break;
                    }
                    self.enqueue_inherit_root(store, id, false, interaction);
                }
            }
        }
        // Box Typography edits (and inline ones reaching nested overlay cards) require subtree
        // inheritance propagation; pure inline edits are handled O(1) directly inside
        // `ParagraphStore::sync_changes`.
        if let Some(td) = changes.table(Typography::slot()) {
            for &id in td.nodes.iter().chain(&td.detached) {
                if store.inherits_into_boxes(id) {
                    self.enqueue_inherit_root(store, id, false, interaction);
                }
            }
        }
        let responsive_changed = if let Some(td) = changes.table(Responsive::slot()) {
            for &id in td.nodes.iter().chain(&td.detached) {
                if !store.is_inline(id) {
                    self.enqueue_inherit_root(store, id, true, interaction);
                    // Even if the removed/edited responsive rule was the last `order` override on
                    // a base-0 item, ensure an enclosing flattened/ordered box parent rebuilds.
                    if let Some(p) = self.nearest_box_parent(store, id)
                        && (self.box_children.is_flattened(p)
                            || self.was_ordered.get(p.index()).copied().unwrap_or(false))
                    {
                        self.enqueue_inherit_root(store, p, false, interaction);
                        self.mark_dirty(store, p);
                    }
                }
            }
            true
        } else {
            false
        };
        let box_topology_changed = changes.created.iter().any(|&id| !store.is_inline(id))
            || changes.removed.iter().any(|&id| self.paragraphs.owner_paragraph(id).is_none())
            || changes.children.iter().any(|&id| store.child_edit_reaches_boxes(id));
        if box_topology_changed && !self.inherit_full {
            for &id in &changes.children {
                if store.child_edit_reaches_boxes(id) { self.enqueue_inherit_root(store, id, true, interaction); }
            }
            for &id in &changes.created {
                if self.inherit_full { break; }
                if store.is_live(id) && !store.is_inline(id) {
                    if id == root_id { self.mark_inherit_full(); }
                    else if store.parent(id).is_none_or(|p| !changes.children.contains(&p)) {
                        self.enqueue_inherit_root(store, id, true, interaction);
                    }
                }
            }
            if !changes.removed.is_empty() && !self.inherit_dirty { self.committed_store_rev = None; }
        }
        let has_box_children_edit = changes
            .children
            .iter()
            .any(|&id| !store.is_inline(id) && !store.is_inline_context_root(id));
        let boundary_contained_topology = !top_layer_changed
            && (has_box_children_edit || !changes.removed.is_empty())
            && self.is_boundary_contained_topology_edit(store, changes, root_id);
        if has_box_children_edit && !boundary_contained_topology {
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
                    if boundary_contained_topology {
                        if let Some(anc) = self.live_inherit_ancestor(store, id) {
                            self.mark_dirty_ex(store, anc, true);
                        }
                    } else {
                        self.full_layout_needed = true;
                    }
                }
                self.caches[idx].clear();
                self.boxes[idx] = UnroundedBox::default();
                if idx < self.placeholder_meta.len() { self.placeholder_meta[idx] = super::view::PlaceholderBoxMeta::default(); }
                if self.capture_box_edges && idx < self.box_edges.len() {
                    self.box_edges[idx] = ResolvedBoxEdges::default();
                }
                self.rects[idx] = nativeview_engine::LayoutRect::default();
                self.rect_gen[idx] = 0;
                self.node_gens[idx] = 0;
                self.resolved_rtl[idx] = false;
                self.was_contents[idx] = false;
                self.was_ordered[idx] = false;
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
                self.inherit_parent[idx] = NodeId::NULL;
                self.prev_child_count[idx] = 0;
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
            if idx < self.placeholder_meta.len() { self.placeholder_meta[idx] = super::view::PlaceholderBoxMeta::default(); }
            if self.capture_box_edges && idx < self.box_edges.len() {
                self.box_edges[idx] = ResolvedBoxEdges::default();
            }
            self.rects[idx] = nativeview_engine::LayoutRect::default();
            self.rect_gen[idx] = 0;
            // Leave `node_gens[idx] = 0` (unvisited) until `propagate_inheritance` /
            // `commit_round_walk` resolves this node, so `resolve_inherit_roots` detects unvisited
            // parents accurately and slot-reused nodes always report in `changed_rects`.
            self.node_gens[idx] = 0;
            self.inherit_parent[idx] = NodeId::NULL;
            self.prev_child_count[idx] = 0;
            self.was_contents[idx] = false;
            self.was_ordered[idx] = false;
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
                self.mark_dirty_ex(store, id, boundary_contained_topology);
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
                                .layout_paragraph_view(store, id)
                                .is_none_or(|p| p.text.len == 0 || p.run_count == 0))))
            {
                let allow_self = boundary_contained_topology
                    && changes.children.contains(&id)
                    && !changes
                        .tables()
                        .iter()
                        .any(|td| td.nodes.contains(&id) || td.detached.contains(&id));
                self.mark_dirty_ex(store, id, allow_self);
            }
        }
        for slot in [TransformTable::slot(), Interaction::slot(), Responsive::slot()] {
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
                if idx < self.placeholder_meta.len() { self.placeholder_meta[idx] = super::view::PlaceholderBoxMeta::default(); }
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
            // A card under a link or paragraph root attaches hoisted to the root only: inline
            // runs and paragraph roots expose no box children to rebuild.
            if let Some(p) = parent
                && p != root
                && store.is_live(p)
                && !store.is_inline(p)
                && !store.is_inline_context_root(p)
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
        // Pseudo-state `StyleRules` that patch any layout, box, direction, or `Transform`
        // (containing block for OOF descendants) property reflow their node (Web parity).
        for &id in dirty_nodes {
            if !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            let idx = id.index();
            let flags = self.style_flags.get(idx).copied().unwrap_or(NodeStyleFlags::empty());
            if flags.contains(NodeStyleFlags::HAS_STATE_LAYOUT) {
                if state_rules_patch_box(store, id) {
                    let order_patched = nativeview_tables::interaction::style_rules_of(store, id)
                        .is_some_and(|r| r.iter().any(|rv| rv.predicate.has_state() && rv.patch.get_prop(NvLayout::ORDER).is_some()));
                    if self.display_change_reshapes_boxes(store, id, Some(interaction)) || order_patched {
                        self.enqueue_inherit_root(store, id, true, Some(interaction));
                        if order_patched && let Some(parent) = self.nearest_box_parent(store, id) {
                            self.enqueue_inherit_root(store, parent, false, Some(interaction));
                            self.mark_dirty(store, parent);
                        }
                    }
                    self.mark_dirty(store, id);
                    if let Some(parent) = store.parent(id) { self.mark_dirty(store, parent); }
                    self.invalidate_following_not_first_child_siblings(store, id, Some(interaction));
                } else { self.mark_dirty(store, id); }
                if state_rules_patch_direction(store, id) && self.direction_changed(store, id, Some(interaction)) {
                    self.enqueue_inherit_root(store, id, false, Some(interaction));
                    self.mark_dirty(store, id);
                }
                self.dry.invalidate();
            }
            if flags.contains(NodeStyleFlags::HAS_STATE_TRANSFORM) {
                let env = display_env!(self, Some(interaction));
                let now_tf = has_effective_transform(store, id, &env, Some(interaction));
                if self.was_transformed.get(idx).copied().unwrap_or(false) != now_tf {
                    if idx < self.was_transformed.len() { self.was_transformed[idx] = now_tf; }
                    if subtree_has_out_of_flow(store, id, &env) {
                        self.mark_dirty(store, id);
                        self.dry.invalidate();
                    }
                }
            }
        }
        self.flush_pending_list_markers(store, Some(interaction));
        self.mark_concentric_dirty_on_interaction(dirty_nodes);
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

    #[inline]
    pub(super) fn mark_dirty(&mut self, store: &NodeStore, id: NodeId) {
        self.mark_dirty_ex(store, id, false);
    }

    #[inline]
    pub(super) fn mark_dirty_ex(
        &mut self,
        store: &NodeStore,
        mut id: NodeId,
        allow_self_boundary: bool,
    ) {
        self.layout_dirty = true;
        // Before the first viewport (also after reset), committed caches are empty.
        let Some((root, _, _)) = self.last_viewport else { return };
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
            if (steps > 1 || allow_self_boundary) && self.try_record_dirty_boundary(id, root) {
                break;
            }
            // Stop upward invalidation at a strict `display: none` ancestor (not state-driven).
            if steps > 1 && id != root && !is_hoisted
                && !self.style_flags.get(idx).is_some_and(|f| f.contains(NodeStyleFlags::HAS_STATE_BOX))
                && display_env!(self, None).is_display_none(store, id)
            {
                break;
            }
            let is_subgrid = store.try_row::<GridLayout>(id).is_some_and(|g| {
                store.resource::<GridTracks>(g.template_columns()).is_some_and(|r| r.is_subgrid())
                    || store.resource::<GridTracks>(g.template_rows()).is_some_and(|r| r.is_subgrid())
            }) || (self.responsive_node_count > 0 && store.has::<Responsive>(id));
            if matches!(cleared, ClearState::AlreadyEmpty)
                && steps > 1 && !is_subgrid && !self.was_contents[idx]
                && !self.style_flags.get(idx).is_some_and(|f| f.contains(NodeStyleFlags::HAS_STATE_BOX))
                && !display_env!(self, None).is_display_contents(store, id)
            {
                break;
            }
            if id == root { self.full_layout_needed = true; break; }
            let Some(p) = store.parent(id) else { self.full_layout_needed = true; break; };
            id = p;
        }
    }
}
