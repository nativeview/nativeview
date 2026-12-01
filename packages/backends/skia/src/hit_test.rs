//! Z-ordered, clip-aware, scroll-shifted, sticky-clamped, animated `Transform2D` hit testing for
//! [`crate::SkiaBackend`] delegating directly to [`nve_layout::LaidOutScene`].

use nve_abi::NodeId;
use nve_layout::{LaidOutScene, StoreLayoutEngine};
use nve_store::NodeStore;

use nve_engine::InteractionTracker;
use nve_tables::interaction::{CursorKind, FocusModality, InteractionState};

use crate::SkiaBackend;

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    #[inline]
    fn hit_test_impl(
        &self,
        store: &NodeStore,
        x: f32,
        y: f32,
        accepts: impl Fn(NodeId) -> bool,
    ) -> Option<NodeId> {
        if self.scene.is_initialized() && self.scene.matches_store(store) {
            let plugins = self.table_registry.iter();
            self.layout_tree.scene().hit_test_with_plan_and_fg(
                store,
                self.scene.stacking_plan(),
                x,
                y,
                |id, base| self.frame_hooks.resolve_transform(id, base),
                |id| !plugins.is_empty() && plugins.iter().any(|sys| store.has_slot(id, sys.slot())),
                accepts,
            )
        } else {
            self.layout_tree.scene().hit_test_where_with_transform(
                store,
                x,
                y,
                |id, base| self.frame_hooks.resolve_transform(id, base),
                accepts,
            )
        }
    }

    pub fn hit_test(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_impl(store, x, y, |id| LaidOutScene::<L>::is_event_target(store, id))
    }

    /// Hit-tests any visible laid-out node (including non-interactive views, cards, text, and
    /// containers) in reverse CSS 2.1 paint order. Used by the live Visual Layout Inspector picker.
    pub fn hit_test_any(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_impl(store, x, y, |_| true)
    }

    pub fn hit_test_interaction(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_impl(store, x, y, |id| {
            self.layout_tree.is_interaction_target(store, id)
        })
    }

    pub fn hit_test_scroll_container(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_impl(store, x, y, |id| {
            LaidOutScene::<L>::is_scroll_container(store, id)
        })
    }

    pub fn hit_test_drop_zone(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_impl(store, x, y, |id| {
            LaidOutScene::<L>::is_drop_target(store, id)
        })
    }

    pub fn hit_test_draggable(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_impl(store, x, y, |id| {
            LaidOutScene::<L>::is_draggable_target(store, id)
        })
    }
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
        self.layout_tree.interaction_tracker_mut().set_capture(pointer_id, node);
    }

    #[inline]
    pub fn release_pointer_capture(&mut self, pointer_id: u32) -> Option<NodeId> {
        self.layout_tree.interaction_tracker_mut().release_capture(pointer_id)
    }

    fn apply_interaction_change(&mut self, store: &NodeStore, relayout: bool) -> bool {
        let dirty_len = self.layout_tree.interaction_tracker().last_dirty().len();
        if dirty_len == 0 {
            return relayout;
        }
        let mut stack_buf = [NodeId::ROOT; 32];
        let heap_buf;
        let dirty: &[NodeId] = if dirty_len <= 32 {
            stack_buf[..dirty_len].copy_from_slice(self.layout_tree.interaction_tracker().last_dirty());
            &stack_buf[..dirty_len]
        } else {
            heap_buf = self.layout_tree.interaction_tracker().last_dirty().to_vec();
            &heap_buf
        };
        self.sync_frame_hooks(store, dirty);
        if relayout {
            self.sync_full_scene(store);
        } else {
            let dirty_paras = self
                .layout_tree
                .scene()
                .paragraphs()
                .map_or(&[][..], |p| p.dirty_paint_paragraphs());
            let filtered = nve_layout::interaction::filter_visual_interaction_dirty(
                store,
                dirty,
                dirty_paras,
            );
            if !filtered.is_empty() {
                self.update_scene_paint_nodes(store, filtered.as_slice());
            }
        }
        true
    }

    pub fn pointer_move(&mut self, store: &NodeStore, x: f32, y: f32) -> bool {
        let hit = self.hit_test_interaction(store, x, y);
        let relayout = self.layout_tree.scene_mut().pointer_move_in_store(store, hit).relayout;
        self.apply_interaction_change(store, relayout)
    }

    pub fn pointer_leave(&mut self, store: &NodeStore) -> bool {
        let relayout = self.layout_tree.scene_mut().pointer_leave_in_store(store).relayout;
        self.apply_interaction_change(store, relayout)
    }

    pub fn pointer_cancel(&mut self, store: &NodeStore) -> bool {
        let relayout = self.layout_tree.scene_mut().pointer_cancel_in_store(store).relayout;
        self.apply_interaction_change(store, relayout)
    }

    pub fn pointer_down(&mut self, store: &NodeStore, x: f32, y: f32) -> bool {
        let hit = self.hit_test_interaction(store, x, y);
        let relayout = self.layout_tree.scene_mut().pointer_down_in_store(store, hit).relayout;
        self.apply_interaction_change(store, relayout)
    }

    pub fn pointer_up_clicked(&mut self, store: &NodeStore, x: f32, y: f32) -> (Option<NodeId>, bool) {
        let hit = self.hit_test_interaction(store, x, y);
        let (clicked, change) = self.layout_tree.scene_mut().pointer_up_in_store(store, hit);
        let relayout = change.relayout;
        (clicked, self.apply_interaction_change(store, relayout))
    }

    pub fn pointer_up(&mut self, store: &NodeStore, x: f32, y: f32) -> bool {
        self.pointer_up_clicked(store, x, y).1
    }

    pub fn set_interaction_focus(&mut self, store: &NodeStore, node_id: Option<NodeId>, modality: FocusModality) -> bool {
        let relayout = self.layout_tree.scene_mut().set_focus_in_store(store, node_id, modality).relayout;
        self.apply_interaction_change(store, relayout)
    }

    pub fn set_drag_over(&mut self, store: &NodeStore, target: Option<NodeId>) -> bool {
        let relayout = self.layout_tree.scene_mut().set_drag_over_in_store(store, target).relayout;
        self.apply_interaction_change(store, relayout)
    }

    pub fn clear_active_press(&mut self, store: &NodeStore) -> bool {
        let relayout = self.layout_tree.scene_mut().clear_active_in_store(store).relayout;
        self.apply_interaction_change(store, relayout)
    }
}
