//! Change-set synchronization, invalidation, and box-tree inheritance propagation for
//! [`TaffyStoreLayout`].

use nve_abi::table::effect;
use nve_engine::InteractionTracker;
use nve_store::{ChangeSet, NodeId, NodeStore, NveTable};
use nve_tables::tables::{
    Direction as NveDirection, Layout as NveLayout, Overlay, Responsive, TextInput,
    Transform as TransformTable, Typography, is_display_contents,
};
use taffy::tree::ClearState;

use crate::{InheritedText, ResolvedBoxEdges, ResolvedTextStyle, resolve_inherited_text};

use super::container_scope::committed_container_env;
use super::responsive_text::ResponsiveTextEnv;
use super::transform_cb::{has_store_transform, subtree_has_out_of_flow};
use crate::scene::state_rules_patch_box;
use super::{TaffyStoreLayout, UnroundedBox};

impl TaffyStoreLayout {
    /// Invalidates cached Taffy entries for all layout/measure/structural changes in `changes`.
    pub fn sync_changes(&mut self, store: &NodeStore, changes: &ChangeSet) {
        self.sync_changes_with_interaction(store, changes, None);
    }

    pub fn sync_changes_with_interaction(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        interaction: Option<&InteractionTracker>,
    ) {
        self.ensure_capacity(store.capacity());
        // Hoisting changes reshape only the affected DOM parents and the root (below), never the
        // whole box tree: a `display` / `input_kind` / `OPEN` change triggers the inheritance
        // walk only when it flips `display: contents` (or direction).
        let top_layer_changed =
            self.top_layer
                .sync(store, changes, &display_env!(self, interaction));

        let layout_bits =
            (1u32 << NveLayout::DIRECTION.word()) | (1u32 << NveLayout::DISPLAY.word());
        let layout_reshaped = changes.table(NveLayout::slot()).is_some_and(|td| {
            !td.detached.is_empty()
                || td.nodes.iter().zip(&td.masks).any(|(&id, &m)| {
                    !store.is_inline(id)
                        && m & layout_bits != 0
                        && (self.direction_changed(store, id)
                            || self.display_change_reshapes_boxes(store, id, interaction))
                })
        });
        let contents_flipped = |slot, bit: u32| {
            changes.table(slot).is_some_and(|td| {
                td.nodes
                    .iter()
                    .zip(&td.masks)
                    .filter(|&(_, &m)| m & bit != 0)
                    .map(|(&id, _)| id)
                    .chain(td.detached.iter().copied())
                    .any(|id| {
                        !store.is_inline(id)
                            && self.display_change_reshapes_boxes(store, id, interaction)
                    })
            })
        };
        let input_reshaped =
            contents_flipped(TextInput::slot(), 1u32 << TextInput::INPUT_KIND.word());
        let overlay_reshaped =
            contents_flipped(Overlay::slot(), 1u32 << Overlay::OPTIONS.word());
        // Non-inline Typography edits require box-tree inheritance propagation; pure inline edits
        // are handled O(1) directly inside `ParagraphStore::sync_changes`.
        let box_typo_changed = changes.table(Typography::slot()).is_some_and(|td| {
            td.nodes
                .iter()
                .chain(&td.detached)
                .any(|&id| !store.is_inline(id))
        });
        let responsive_changed = changes.table(Responsive::slot()).is_some();
        let box_topology_changed = changes.created.iter().any(|&id| !store.is_inline(id))
            || changes
                .removed
                .iter()
                .any(|&id| self.paragraphs.owner_paragraph(id).is_none())
            || changes
                .children
                .iter()
                .any(|&id| !store.is_inline(id) && !store.is_inline_context_root(id));
        if box_topology_changed
            || box_typo_changed
            || layout_reshaped
            || input_reshaped
            || overlay_reshaped
            || responsive_changed
        {
            self.inherit_dirty = true;
            self.committed_store_rev = None;
        }
        if box_topology_changed || responsive_changed {
            self.responsive_tree_dirty = true;
        }

        // Sync compiled paragraphs (lifting inline edits to owning paragraph roots).
        let cenvs = &self.resolved_container_env;
        let lookup = |n: NodeId| committed_container_env(cenvs, n);
        self.paragraphs.sync_changes(
            store,
            changes,
            InheritedText {
                text: &self.resolved_text,
                rtl: &self.resolved_rtl,
                responsive: (self.responsive_node_count > 0).then_some(ResponsiveTextEnv {
                    media: &self.media_env,
                    container_env_of: &lookup,
                }),
            },
            interaction,
            self.inherit_dirty,
        );
        if !self.paragraphs.box_to_inline_transitions().is_empty()
            || !self.paragraphs.inline_to_box_transitions().is_empty()
        {
            self.inherit_dirty = true;
            self.committed_store_rev = None;
        }

        let root_id = self.last_viewport.map_or(NodeId::ROOT, |(r, _, _)| r);
        for &id in &changes.removed {
            let idx = id.index();
            if idx < self.caches.len() {
                if self.rect_gen[idx] != 0 || self.was_contents[idx] {
                    self.layout_dirty = true;
                }
                self.caches[idx].clear();
                self.boxes[idx] = UnroundedBox::default();
                if self.capture_box_edges && idx < self.box_edges.len() {
                    self.box_edges[idx] = ResolvedBoxEdges::default();
                }
                self.rects[idx] = nve_engine::LayoutRect::default();
                self.rect_gen[idx] = 0;
                self.node_gens[idx] = 0;
                self.resolved_rtl[idx] = false;
                self.was_contents[idx] = false;
                self.was_transformed[idx] = false;
                if self.had_responsive[idx] {
                    self.had_responsive[idx] = false;
                    self.responsive_node_count = self.responsive_node_count.saturating_sub(1);
                    self.responsive_tree_dirty = true;
                }
                if self.had_container[idx] {
                    self.had_container[idx] = false;
                    self.container_node_count = self.container_node_count.saturating_sub(1);
                    self.responsive_tree_dirty = true;
                }
                if idx < self.cached_env_hash.len() {
                    self.cached_env_hash[idx] = 0;
                    self.para_last_env_hash[idx] = 0;
                }
                self.container_records.clear_slot(idx);
                self.resolved_container_env.clear_slot(idx);
                self.resolved_text[idx] = ResolvedTextStyle::default();
                self.hoisted.release(idx);
                self.box_children.release(idx);
            }
        }
        for &id in &changes.created {
            if !store.is_live(id) {
                continue;
            }
            let idx = id.index();
            self.sync_node_responsive_counters(store, id);
            if store.is_inline(id) {
                continue;
            }
            self.caches[idx].clear();
            self.boxes[idx] = UnroundedBox::default();
            if self.capture_box_edges && idx < self.box_edges.len() {
                self.box_edges[idx] = ResolvedBoxEdges::default();
            }
            self.rects[idx] = nve_engine::LayoutRect::default();
            self.rect_gen[idx] = 0;
            self.node_gens[idx] = id.generation();
            self.was_contents[idx] = false;
            self.was_transformed[idx] = has_store_transform(store, id);
            if idx < self.cached_env_hash.len() {
                self.cached_env_hash[idx] = 0;
                self.para_last_env_hash[idx] = 0;
            }
            self.container_records.clear_slot(idx);
            self.resolved_container_env.clear_slot(idx);
            self.hoisted.release(idx);
            self.box_children.release(idx);
            self.mark_dirty(store, id);
        }
        if let Some(resp_td) = changes.table(Responsive::slot()) {
            for &id in resp_td.nodes.iter().chain(&resp_td.detached) {
                if store.is_live(id) {
                    self.sync_node_responsive_counters(store, id);
                    if id.index() < self.para_last_env_hash.len() {
                        self.para_last_env_hash[id.index()] = 0;
                    }
                    if !store.is_inline(id) {
                        self.mark_dirty(store, id);
                    }
                }
            }
        }
        let ct_word_bit = 1u32 << NveLayout::CONTAINER_TYPE.word();
        if let Some(layout_td) = changes.table(NveLayout::slot()) {
            for (&id, &m) in layout_td.nodes.iter().zip(&layout_td.masks) {
                if (m & ct_word_bit) != 0 && store.is_live(id) {
                    self.sync_node_responsive_counters(store, id);
                }
            }
            for &id in &layout_td.detached {
                if store.is_live(id) {
                    self.sync_node_responsive_counters(store, id);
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
                || (fx & effect::MEASURE != 0 && !store.is_inline_context_root(id))
            {
                self.mark_dirty(store, id);
            }
        }
        if let Some(tf_td) = changes.table(TransformTable::slot()) {
            for &id in tf_td.nodes.iter().chain(&tf_td.detached) {
                if store.is_live(id) && !store.is_inline(id) {
                    let now_tf = has_store_transform(store, id);
                    if self.was_transformed[id.index()] != now_tf {
                        self.was_transformed[id.index()] = now_tf;
                        if subtree_has_out_of_flow(store, id) {
                            self.mark_dirty(store, id);
                        }
                    }
                }
            }
        }
        for i in 0..self.paragraphs.box_to_inline_transitions().len() {
            let id = self.paragraphs.box_to_inline_transitions()[i];
            let idx = id.index();
            if idx < self.caches.len() {
                self.caches[idx].clear();
                self.boxes[idx] = UnroundedBox::default();
                self.rects[idx] = nve_engine::LayoutRect::default();
                self.rect_gen[idx] = 0;
                self.hoisted.release(idx);
                self.box_children.release(idx);
            }
            if let Some(p) = store.parent(id) {
                self.mark_dirty(store, p);
            }
        }
        for i in 0..self.paragraphs.inline_to_box_transitions().len() {
            let id = self.paragraphs.inline_to_box_transitions()[i];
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
        if let Some(c) = self.caches.get_mut(root.index()) {
            c.clear();
        }
        if self.inherit_dirty {
            // The pending inheritance walk rebuilds every list.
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

    pub fn sync_interaction_paragraphs(
        &mut self,
        store: &NodeStore,
        interaction: &InteractionTracker,
        dirty_nodes: &[NodeId],
    ) -> (&[NodeId], &[NodeId]) {
        let cenvs = &self.resolved_container_env;
        let lookup = |n: NodeId| committed_container_env(cenvs, n);
        let responsive = (self.responsive_node_count > 0).then_some(ResponsiveTextEnv {
            media: &self.media_env,
            container_env_of: &lookup,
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
        // Pseudo-state `StateRules` that patch `display` / `position` reflow their node (Web
        // parity): a `display: contents` flip reshapes box lists, any other change re-lays out.
        for &id in dirty_nodes {
            if store.is_live(id) && !store.is_inline(id) && state_rules_patch_box(store, id) {
                if self.display_change_reshapes_boxes(store, id, Some(interaction)) {
                    self.inherit_dirty = true;
                }
                self.mark_dirty(store, id);
                if let Some(parent) = store.parent(id) {
                    self.mark_dirty(store, parent);
                }
                self.dry.invalidate();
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

    /// Whether `id`'s resolved direction differs from the one recorded by the last inheritance
    /// walk (its parent's recorded direction stands in for `inherit`; a parent whose own
    /// direction changed in the same frame triggers the walk itself).
    fn direction_changed(&self, store: &NodeStore, id: NodeId) -> bool {
        let parent_rtl = store
            .parent(id)
            .is_some_and(|p| self.resolved_rtl.get(p.index()).copied().unwrap_or(false));
        let rtl = match store.try_row::<NveLayout>(id).map(|l| l.direction()) {
            Some(NveDirection::Ltr) => false,
            Some(NveDirection::Rtl) => true,
            _ => parent_rtl,
        };
        self.resolved_rtl.get(id.index()).copied() != Some(rtl)
    }


    /// A `display` / hidden-input / pseudo-state change on `id` reshapes box children only when
    /// it flips whether `id` is `display: contents`.
    fn display_change_reshapes_boxes(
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
        self.had_responsive.fill(false);
        self.had_container.fill(false);
        self.responsive_node_count = 0;
        self.container_node_count = 0;
        self.counts_dirty = true;
        self.responsive_tree_dirty = true;
        self.cached_env_hash.fill(0);
        self.para_last_env_hash.fill(0);
        self.container_records.reset_all();
        self.resolved_container_env.reset_all();
        self.pass_root = None;
        self.dry.invalidate();
        self.inherit_dirty = true;
        self.layout_dirty = true;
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
                break;
            }
            let idx = id.index();
            if idx >= self.caches.len() {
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
                break;
            }
            if matches!(cleared, ClearState::AlreadyEmpty)
                && steps > 1
                && !is_display_contents(store, id)
            {
                break;
            }
            let Some(p) = store.parent(id) else {
                break;
            };
            id = p;
        }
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
        self.inherit_dirty = false;
        self.inherit_walks = self.inherit_walks.wrapping_add(1);
        if self.counts_dirty {
            self.rebuild_responsive_counters(store);
        }
        self.inherit_stack.clear();
        self.inherit_stack
            .push((root, false, ResolvedTextStyle::default()));

        while let Some((id, parent_rtl, parent_text)) = self.inherit_stack.pop() {
            if !store.is_live(id) || store.is_inline(id) {
                continue;
            }
            let idx = id.index();
            let rtl = if let Some(l) = store.try_row::<NveLayout>(id) {
                match l.direction() {
                    NveDirection::Inherit => parent_rtl,
                    NveDirection::Ltr => false,
                    NveDirection::Rtl => true,
                }
            } else {
                parent_rtl
            };

            let text = resolve_inherited_text(store, id, parent_text);
            let dir_changed = self.resolved_rtl[idx] != rtl;

            self.node_gens[idx] = id.generation();
            self.resolved_rtl[idx] = rtl;
            let contents = id != root
                && display_env!(self, interaction).is_display_contents(store, id);
            // A flip between `contents` and a box (`@media`, pseudo-state) reshapes this node's
            // parent's box children and its own layout: cached Taffy outputs of either shape are
            // stale.
            if self.was_contents[idx] != contents {
                self.was_contents[idx] = contents;
                self.mark_dirty(store, id);
            }
            self.was_transformed[idx] = has_store_transform(store, id);
            self.resolved_text[idx] = text;

            if store.is_inline_context_root(id) {
                let cenvs = &self.resolved_container_env;
                let lookup = |n: NodeId| committed_container_env(cenvs, n);
                let (para_layout_changed, _) = self.paragraphs.sync_inherited_paragraph(
                    store,
                    id,
                    parent_text,
                    parent_rtl,
                    interaction,
                    (self.responsive_node_count > 0).then_some(ResponsiveTextEnv {
                        media: &self.media_env,
                        container_env_of: &lookup,
                    }),
                );
                if idx < self.para_last_env_hash.len() {
                    self.para_last_env_hash[idx] = 0;
                }
                if dir_changed || para_layout_changed {
                    self.mark_dirty(store, id);
                }
                self.box_children.release(idx);
                continue;
            }
            if dir_changed {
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

            for &child in store.children(id).iter().rev() {
                self.inherit_stack.push((child, rtl, text));
            }
        }
        // Root caches are cleared by `reshape_top_layer` whenever the hoisted set changes.
        if store.is_live(root) && !store.is_inline_context_root(root) {
            let env = display_env!(self, interaction);
            self.box_children
                .rebuild(store, &self.top_layer, root, self.top_layer.hoisted(), &env);
        }
        self.box_children.compact_if_fragmented();
        self.committed_store_rev = Some((store.instance_id(), store.frame()));
    }

}
