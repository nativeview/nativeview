//! Zero-allocation scroll chaining, `overscroll-behavior`, rubber-band, smooth-wheel, and
//! momentum physics bridge between [`crate::SkiaBackend`], [`nativeview_layout::LaidOutScene`], and
//! [`crate::retained::CompositorScene`].

use nativeview_abi::NodeId;
use nativeview_layout::{ScrollChainOutcome, ScrollInputKind, ScrollPhysicsEngine, StoreLayoutEngine};
use nativeview_store::NodeStore;

use crate::SkiaBackend;

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    #[inline]
    pub fn set_scroll_physics(&mut self, engine: Box<dyn ScrollPhysicsEngine>) {
        self.layout_tree.scene_mut().set_scroll_physics(engine);
    }

    #[inline]
    pub fn scroll_physics(&self) -> &dyn ScrollPhysicsEngine {
        self.layout_tree.scene().scroll_physics()
    }

    #[inline]
    pub fn scroll_physics_mut(&mut self) -> &mut dyn ScrollPhysicsEngine {
        self.layout_tree.scene_mut().scroll_physics_mut()
    }

    #[inline]
    pub fn scroll_px_per_line(&self) -> f32 {
        self.layout_tree.scene().scroll_px_per_line()
    }

    #[inline]
    pub fn set_scroll_synthetic_momentum(&mut self, enabled: bool) {
        self.layout_tree.scene_mut().set_scroll_synthetic_momentum(enabled);
    }

    #[inline]
    pub fn scroll_overscroll(&self, node_id: NodeId) -> (f32, f32) {
        self.layout_tree.scene().scroll_overscroll(node_id)
    }

    #[inline]
    pub fn has_active_scroll_physics(&self) -> bool {
        self.layout_tree.scene().has_active_scroll_physics()
    }

    #[inline]
    pub fn last_scroll_chain_clamped_changed(&self) -> &[NodeId] {
        self.layout_tree.scene().last_scroll_chain_clamped_changed()
    }

    #[inline]
    pub fn last_physics_clamped_changed(&self) -> &[NodeId] {
        self.layout_tree.scene().last_physics_clamped_changed()
    }

    /// Runs nested scroll chaining (`Scroll::axes` + `OverscrollBehavior::{Auto, Contain, None}`)
    /// and updates the retained compositor property tree + open overlays in O(affected) with zero
    /// steady-state heap allocations.
    pub fn apply_scroll_chain(
        &mut self, store: &NodeStore, start: NodeId, dx: f32, dy: f32, kind: ScrollInputKind,
    ) -> ScrollChainOutcome {
        let outcome = self.layout_tree.scene_mut().apply_scroll_chain(store, start, dx, dy, kind);
        if outcome.any_visual_changed {
            self.sync_scroll_physics_nodes(store, false);
        }
        outcome
    }

    /// Advances all active scroll animations (`SmoothWheel`, `Momentum`, `RubberBand`) by `dt_s`
    /// seconds and patches the retained compositor property tree in O(active) with zero heap
    /// allocations. Returns `(still_active, any_visual_changed)`.
    pub fn step_scroll_physics(&mut self, store: &NodeStore, dt_s: f32) -> (bool, bool) {
        let (still_active, any_visual_changed) =
            self.layout_tree.scene_mut().step_scroll_physics(store, dt_s);
        if any_visual_changed {
            self.sync_scroll_physics_nodes(store, true);
        }
        (still_active, any_visual_changed)
    }

    pub(crate) fn sync_scroll_physics_nodes(&mut self, store: &NodeStore, from_physics_step: bool) {
        self.reconcile_overlays_if_open(store);
        let count = if from_physics_step {
            self.layout_tree.scene().last_physics_visual_changed().len()
        } else {
            self.layout_tree.scene().last_scroll_chain_changed().len()
        };
        for idx in 0..count {
            let node_id = if from_physics_step {
                self.layout_tree.scene().last_physics_visual_changed()[idx]
            } else {
                self.layout_tree.scene().last_scroll_chain_changed()[idx]
            };
            let (cx, cy) = self.layout_tree.scene().scroll_offset(node_id);
            self.update_scene_scroll(store, node_id, cx, cy);
        }
    }
}
