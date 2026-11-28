//! Z-ordered, clip-aware, scroll-shifted, sticky-clamped, animated `Transform2D` hit testing for
//! [`crate::SkiaBackend`] delegating directly to [`nve_layout::LaidOutScene`].

use nve_abi::NodeId;
use nve_layout::{LaidOutScene, StoreLayoutEngine};
use nve_store::NodeStore;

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
