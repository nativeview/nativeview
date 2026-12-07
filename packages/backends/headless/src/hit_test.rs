//! Hit-test geometry forwarding to [`nativeview_layout::LaidOutScene`].

use nativeview_tables::transform::Transform2D;
use nativeview_layout::StoreLayoutEngine;
use nativeview_store::{NodeId, NodeStore};

use crate::HeadlessBackend;

impl<L: StoreLayoutEngine> HeadlessBackend<L> {
    /// Computes the `(dx, dy)` sticky-positioning offset delta for `id`.
    #[inline]
    pub fn compute_sticky_delta(&self, store: &NodeStore, id: NodeId) -> (f32, f32) {
        self.scene.compute_sticky_delta(store, id)
    }

    /// Returns the effective 2D affine [`Transform2D`] applied to `id`, if any.
    #[inline]
    pub fn effective_transform(&self, store: &NodeStore, id: NodeId) -> Option<Transform2D> {
        self.scene.effective_transform(store, id)
    }

    /// Hit-tests surface coordinates `(x, y)` against the laid-out scene, returning the topmost hit node.
    #[inline]
    pub fn hit_test(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.scene.hit_test(store, x, y)
    }
}

#[cfg(test)]
#[path = "hit_test_tests.rs"]
mod tests;
