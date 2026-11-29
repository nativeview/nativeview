//! Change-set synchronization, invalidation, and box-tree inheritance propagation for
//! [`TaffyStoreLayout`].

use nve_abi::table::effect;
use nve_engine::InteractionTracker;
use nve_store::{ChangeSet, NodeId, NodeStore, NveTable};
use nve_tables::tables::{
    Direction as NveDirection, Layout as NveLayout, Overlay, TextInput, Transform as TransformTable,
    Typography, is_display_contents, is_node_display_none, is_open_overlay,
};
use taffy::tree::ClearState;

use crate::{ResolvedBoxEdges, ResolvedTextStyle, resolve_inherited_text};

use super::transform_cb::{has_store_transform, subtree_has_out_of_flow};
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

        let has_overlays = self.has_hoisted_overlays
            || store
                .table_storage(Overlay::slot())
                .is_some_and(|s| s.row_count > 0);
        let display_bit = 1u32 << NveLayout::DISPLAY.word();
        let layout_bits = (1u32 << NveLayout::DIRECTION.word()) | display_bit;
        let layout_reshaped = changes.table(NveLayout::slot()).is_some_and(|td| {
            !td.detached.is_empty()
                || td.nodes.iter().zip(&td.masks).any(|(&id, &m)| {
                    !store.is_inline(id)
                        && m & layout_bits != 0
                        && ((has_overlays && m & display_bit != 0)
                            || self.direction_changed(store, id)
                            || self.display_change_reshapes_boxes(store, id))
                })
        });
        let input_kind_bit = 1u32 << TextInput::INPUT_KIND.word();
        let input_reshaped = changes.table(TextInput::slot()).is_some_and(|td| {
            td.nodes
                .iter()
                .zip(&td.masks)
                .filter(|&(_, &m)| m & input_kind_bit != 0)
                .map(|(&id, _)| id)
                .chain(td.detached.iter().copied())
                .any(|id| {
                    !store.is_inline(id)
                        && (has_overlays || self.display_change_reshapes_boxes(store, id))
                })
        });
        let overlay_opts_bit = 1u32 << Overlay::OPTIONS.word();
        let overlay_reshaped = changes.table(Overlay::slot()).is_some_and(|td| {
            !td.detached.is_empty()
                || td
                    .nodes
                    .iter()
                    .zip(&td.masks)
                    .any(|(&id, &m)| !store.is_inline(id) && m & overlay_opts_bit != 0)
        });
        // Non-inline Typography edits require box-tree inheritance propagation; pure inline edits
        // are handled O(1) directly inside `ParagraphStore::sync_changes`.
        let box_typo_changed = changes.table(Typography::slot()).is_some_and(|td| {
            td.nodes
                .iter()
                .chain(&td.detached)
                .any(|&id| !store.is_inline(id))
        });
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
        {
            self.inherit_dirty = true;
            self.committed_store_rev = None;
        }

        // Sync compiled paragraphs (lifting inline edits to owning paragraph roots).
        self.paragraphs.sync_changes(
            store,
            changes,
            &self.resolved_text,
            &self.resolved_rtl,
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
                let had_box = self.rect_gen[idx] != 0
                    || self.was_contents[idx]
                    || self.was_hoisted_overlay[idx];
                if had_box {
                    self.layout_dirty = true;
                }
                if self.was_hoisted_overlay[idx] {
                    self.was_hoisted_overlay[idx] = false;
                    self.inherit_dirty = true;
                    if root_id.index() < self.caches.len() {
                        self.caches[root_id.index()].clear();
                    }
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
            self.rects[idx] = nve_engine::LayoutRect::default();
            self.rect_gen[idx] = 0;
            self.node_gens[idx] = id.generation();
            self.was_contents[idx] = false;
            self.was_transformed[idx] = has_store_transform(store, id);
            self.was_hoisted_overlay[idx] = false;
            self.hoisted.release(idx);
            self.box_children.release(idx);
            self.mark_dirty(store, id);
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
        if self.inherit_dirty || self.layout_dirty {
            self.dry.invalidate();
        }
    }

    pub fn sync_interaction_paragraphs(
        &mut self,
        store: &NodeStore,
        interaction: &InteractionTracker,
        dirty_nodes: &[NodeId],
    ) -> (&[NodeId], &[NodeId]) {
        let layout_count = self
            .paragraphs
            .sync_interaction_dirty(store, interaction, dirty_nodes)
            .0
            .len();
        if layout_count > 0 {
            for i in 0..layout_count {
                let pid = self.paragraphs.dirty_layout_paragraphs()[i];
                self.mark_dirty(store, pid);
            }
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

    /// A `display` / hidden-input change on `id` reshapes box children only when it flips
    /// whether `id` is `display: contents`.
    fn display_change_reshapes_boxes(&self, store: &NodeStore, id: NodeId) -> bool {
        is_display_contents(store, id)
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
        self.was_hoisted_overlay.fill(false);
        self.hoisted_overlays.clear();
        self.has_hoisted_overlays = false;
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
            let is_hoisted = id != root
                && (self
                    .was_hoisted_overlay
                    .get(idx)
                    .copied()
                    .unwrap_or(false)
                    || is_open_overlay(store, id));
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
        let has_overlays = store
            .table_storage(Overlay::slot())
            .is_some_and(|s| s.row_count > 0);
        let prev_hoisted_len = self.hoisted_overlays.len();
        let mut prev_hoisted_sig = 0u64;
        for &old_id in &self.hoisted_overlays {
            prev_hoisted_sig = prev_hoisted_sig
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .wrapping_add(u64::from(old_id.raw()) ^ 0x517C_C1B7);
            let oi = old_id.index();
            if oi < self.was_hoisted_overlay.len() {
                self.was_hoisted_overlay[oi] = false;
            }
        }
        self.hoisted_overlays.clear();

        let root_hidden = is_node_display_none(store, root);
        self.inherit_stack.clear();
        self.inherit_stack
            .push((root, false, ResolvedTextStyle::default(), false));

        while let Some((id, parent_rtl, parent_text, ancestor_hidden)) = self.inherit_stack.pop() {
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
            let contents = is_display_contents(store, id);
            self.was_contents[idx] = contents;
            self.was_transformed[idx] = has_store_transform(store, id);
            self.resolved_text[idx] = text;

            let self_hidden = ancestor_hidden || is_node_display_none(store, id);
            if has_overlays
                && id != root
                && !self_hidden
                && !contents
                && is_open_overlay(store, id)
            {
                self.was_hoisted_overlay[idx] = true;
                self.hoisted_overlays.push(id);
            }

            if store.is_inline_context_root(id) {
                let (para_layout_changed, _) = self.paragraphs.sync_inherited_paragraph(
                    store,
                    id,
                    parent_text,
                    parent_rtl,
                    interaction,
                );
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
                    self.box_children
                        .rebuild(store, id, has_overlays && !self_hidden, &[]);
                }
            }

            for &child in store.children(id).iter().rev() {
                self.inherit_stack.push((child, rtl, text, self_hidden));
            }
        }
        self.has_hoisted_overlays = !self.hoisted_overlays.is_empty();
        if store.is_live(root) && !store.is_inline_context_root(root) {
            self.box_children.rebuild(
                store,
                root,
                has_overlays && !root_hidden,
                &self.hoisted_overlays,
            );
        }
        let mut new_hoisted_sig = 0u64;
        for &new_id in &self.hoisted_overlays {
            new_hoisted_sig = new_hoisted_sig
                .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                .wrapping_add(u64::from(new_id.raw()) ^ 0x517C_C1B7);
        }
        if prev_hoisted_len != self.hoisted_overlays.len() || prev_hoisted_sig != new_hoisted_sig {
            if root.index() < self.caches.len() {
                self.caches[root.index()].clear();
            }
            self.layout_dirty = true;
        }
        self.box_children.compact_if_fragmented();
        self.committed_store_rev = Some((store.instance_id(), store.frame()));
    }
}
