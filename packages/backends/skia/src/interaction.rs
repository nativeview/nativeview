//! Interactive pseudo-state tracking (`:hover`, `:focus`, `:focus-visible`, `:active`,
//! `:disabled`), pointer capture, and live [`CursorKind`] resolution for [`crate::SkiaBackend`]
//! over `&NodeStore`.

use nve_abi::NodeId;
use nve_engine::InteractionTracker;
use nve_layout::StoreLayoutEngine;
use nve_store::NodeStore;
use nve_tables::interaction::{CursorKind, FocusModality, InteractionState};
use nve_tables::tables::{Interaction, Link, TextInput};

use crate::SkiaBackend;

/// Returns `true` when an interaction state change (`:hover`/`:active`/`:focus`/`:disabled`) on
/// `id` can actually alter painted output (either `id` is an inline node lifted to a paragraph,
/// a dirty paragraph root, carries `StateRules`, or can draw a focus ring / text caret).
///
/// Filtering out plain ancestor containers (e.g. `NodeId::ROOT` or wrapper `view {}` nodes with no
/// `StateRules`) keeps inline `:hover` toggles strictly on the O(1) zero-allocation
/// `try_update_paragraphs_in_place` fast path.
#[inline]
fn has_visual_interaction_effect(
    store: &NodeStore,
    id: NodeId,
    dirty_paint_paras: &[NodeId],
) -> bool {
    if !store.is_live(id) {
        return false;
    }
    if dirty_paint_paras.contains(&id) {
        return true;
    }
    if store.is_inline(id) {
        return !dirty_paint_paras.is_empty();
    }
    if store.has::<TextInput>(id) || store.has::<Link>(id) {
        return true;
    }
    store.try_row::<Interaction>(id).is_some_and(|i| {
        !i.state_rules().is_none() || i.focusable() || i.tab_index().is_some()
    })
}

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    #[inline]
    pub fn interaction_tracker(&self) -> &InteractionTracker {
        self.layout_tree.interaction_tracker()
    }

    #[inline]
    pub fn interaction_state(&self, node_id: NodeId) -> InteractionState {
        self.layout_tree.interaction_state(node_id)
    }

    /// Resolves the active cursor (captured ancestor chain -> hovered chain -> active chain ->
    /// `CursorKind::Default`).
    pub fn current_cursor(&self, store: &NodeStore) -> CursorKind {
        self.layout_tree.current_cursor(store)
    }

    pub fn effective_cursor(&self, store: &NodeStore, node_id: NodeId) -> CursorKind {
        self.layout_tree.effective_cursor(store, node_id)
    }

    #[inline]
    pub fn captured_node(&self) -> Option<NodeId> {
        self.layout_tree.interaction_tracker().captured_node()
    }

    #[inline]
    pub fn set_pointer_capture(&mut self, pointer_id: u32, node: NodeId) {
        self.layout_tree
            .interaction_tracker_mut()
            .set_capture(pointer_id, node);
    }

    #[inline]
    pub fn release_pointer_capture(&mut self, pointer_id: u32) -> Option<NodeId> {
        self.layout_tree
            .interaction_tracker_mut()
            .release_capture(pointer_id)
    }

    fn apply_last_interaction_dirty(&mut self, store: &NodeStore) -> bool {
        let dirty_len = self.layout_tree.interaction_tracker().last_dirty().len();
        if dirty_len == 0 {
            return false;
        }
        // A pseudo-state `display` patch that re-hoisted a top-layer root already re-ran layout
        // and overlays inside the scene: resync the whole retained scene like a paragraph relayout.
        let top_layer_relayout = self.layout_tree.scene_mut().take_interaction_relayout();
        let needs_para_layout = top_layer_relayout
            || self
                .layout_tree
                .scene()
                .paragraphs()
                .is_some_and(|p| !p.dirty_layout_paragraphs().is_empty());
        if dirty_len <= 32 {
            let mut buf = [NodeId::ROOT; 32];
            buf[..dirty_len]
                .copy_from_slice(self.layout_tree.interaction_tracker().last_dirty());
            if needs_para_layout {
                let _ = self.layout_tree.scene_mut().recompute_layout(store);
            }
            self.sync_frame_hooks(store, &buf[..dirty_len]);
            if needs_para_layout {
                self.sync_full_scene(store);
            } else {
                let dirty_paras = self
                    .layout_tree
                    .scene()
                    .paragraphs()
                    .map_or(&[][..], |p| p.dirty_paint_paragraphs());
                let mut paint_buf = [NodeId::ROOT; 32];
                let mut paint_len = 0usize;
                for &id in &buf[..dirty_len] {
                    if has_visual_interaction_effect(store, id, dirty_paras) {
                        paint_buf[paint_len] = id;
                        paint_len += 1;
                    }
                }
                if paint_len > 0 {
                    self.update_scene_paint_nodes(store, &paint_buf[..paint_len]);
                }
            }
        } else {
            let owned = self.layout_tree.interaction_tracker().last_dirty().to_vec();
            if needs_para_layout {
                let _ = self.layout_tree.scene_mut().recompute_layout(store);
            }
            self.sync_frame_hooks(store, &owned);
            if needs_para_layout {
                self.sync_full_scene(store);
            } else {
                let dirty_paras = self
                    .layout_tree
                    .scene()
                    .paragraphs()
                    .map_or(&[][..], |p| p.dirty_paint_paragraphs());
                let paint_nodes: Vec<NodeId> = owned
                    .iter()
                    .copied()
                    .filter(|&id| has_visual_interaction_effect(store, id, dirty_paras))
                    .collect();
                if !paint_nodes.is_empty() {
                    self.update_scene_paint_nodes(store, &paint_nodes);
                }
            }
        }
        true
    }

    pub fn pointer_move(&mut self, store: &NodeStore, x: f32, y: f32) -> bool {
        let hit = self.hit_test_interaction(store, x, y);
        let _ = self.layout_tree.scene_mut().pointer_move_in_store(store, hit);
        self.apply_last_interaction_dirty(store)
    }

    pub fn pointer_leave(&mut self, store: &NodeStore) -> bool {
        let _ = self.layout_tree.scene_mut().pointer_leave_in_store(store);
        self.apply_last_interaction_dirty(store)
    }

    pub fn pointer_cancel(&mut self, store: &NodeStore) -> bool {
        let _ = self.layout_tree.scene_mut().pointer_cancel_in_store(store);
        self.apply_last_interaction_dirty(store)
    }

    pub fn pointer_down(&mut self, store: &NodeStore, x: f32, y: f32) -> bool {
        let hit = self.hit_test_interaction(store, x, y);
        let _ = self.layout_tree.scene_mut().pointer_down_in_store(store, hit);
        self.apply_last_interaction_dirty(store)
    }

    /// Releases any active press and pointer capture, returning `(clicked_node, visual_changed)`
    /// where `clicked_node` is the deepest common non-disabled ancestor of press and release.
    pub fn pointer_up_clicked(
        &mut self,
        store: &NodeStore,
        x: f32,
        y: f32,
    ) -> (Option<NodeId>, bool) {
        let hit = self.hit_test_interaction(store, x, y);
        let clicked = self.layout_tree.scene_mut().pointer_up_in_store(store, hit).0;
        let dirty = self.apply_last_interaction_dirty(store);
        (clicked, dirty)
    }

    pub fn pointer_up(&mut self, store: &NodeStore, x: f32, y: f32) -> bool {
        self.pointer_up_clicked(store, x, y).1
    }

    pub fn set_interaction_focus(
        &mut self,
        store: &NodeStore,
        node_id: Option<NodeId>,
        modality: FocusModality,
    ) -> bool {
        let _ = self
            .layout_tree
            .scene_mut()
            .set_focus_in_store(store, node_id, modality);
        self.apply_last_interaction_dirty(store)
    }

    /// Updates `:drag-over` pseudo-state on `target`'s ancestor chain with zero recomposition and
    /// zero steady-state heap allocations.
    pub fn set_drag_over(&mut self, store: &NodeStore, target: Option<NodeId>) -> bool {
        let _ = self
            .layout_tree
            .scene_mut()
            .set_drag_over_in_store(store, target);
        self.apply_last_interaction_dirty(store)
    }

    /// Clears `:active` press state without disturbing hover (prevents stray `Press` on drag end).
    pub fn clear_active_press(&mut self, store: &NodeStore) -> bool {
        let _ = self.layout_tree.scene_mut().clear_active_in_store(store);
        self.apply_last_interaction_dirty(store)
    }
}
