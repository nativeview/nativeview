//! Zero-allocation scroll chaining, `overscroll-behavior`, rubber-band, smooth-wheel, and
//! momentum physics bridge between [`crate::SkiaBackend`], [`nativeview_layout::LaidOutScene`], and
//! [`crate::retained::CompositorScene`].

use nativeview_abi::NodeId;
use nativeview_layout::{ScrollChainOutcome, ScrollInputKind, ScrollPhysicsEngine, StoreLayoutEngine};
use nativeview_store::NodeStore;
use nativeview_tables::interaction::FocusModality;
use nativeview_tables::tables::{KeyboardDismissMode, Scroll};

use crate::SkiaBackend;

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Replaces the pluggable [`ScrollPhysicsEngine`] driving momentum, smooth-wheel, and rubber-band scrolling.
    #[inline]
    pub fn set_scroll_physics(&mut self, engine: Box<dyn ScrollPhysicsEngine>) {
        self.layout_tree.scene_mut().set_scroll_physics(engine);
    }

    /// Returns the active [`ScrollPhysicsEngine`].
    #[inline]
    pub fn scroll_physics(&self) -> &dyn ScrollPhysicsEngine {
        self.layout_tree.scene().scroll_physics()
    }

    /// Returns mutable access to the active [`ScrollPhysicsEngine`].
    #[inline]
    pub fn scroll_physics_mut(&mut self) -> &mut dyn ScrollPhysicsEngine {
        self.layout_tree.scene_mut().scroll_physics_mut()
    }

    /// Returns the logical pixel distance scrolled per discrete wheel line.
    #[inline]
    pub fn scroll_px_per_line(&self) -> f32 {
        self.layout_tree.scene().scroll_px_per_line()
    }

    /// Enables or disables synthetic momentum scrolling for wheel/trackpad inputs.
    #[inline]
    pub fn set_scroll_synthetic_momentum(&mut self, enabled: bool) {
        self.layout_tree.scene_mut().set_scroll_synthetic_momentum(enabled);
    }

    /// Returns the active rubber-band `(overscroll_x, overscroll_y)` displacement for `node_id`.
    #[inline]
    pub fn scroll_overscroll(&self, node_id: NodeId) -> (f32, f32) {
        self.layout_tree.scene().scroll_overscroll(node_id)
    }

    /// Returns `true` when any scroll container has an in-flight physics animation.
    #[inline]
    pub fn has_active_scroll_physics(&self) -> bool {
        self.layout_tree.scene().has_active_scroll_physics()
    }

    /// Returns containers whose clamped scroll offset changed during the last [`Self::apply_scroll_chain`].
    #[inline]
    pub fn last_scroll_chain_clamped_changed(&self) -> &[NodeId] {
        self.layout_tree.scene().last_scroll_chain_clamped_changed()
    }

    /// Returns containers whose clamped scroll offset changed during the last [`Self::step_scroll_physics`].
    #[inline]
    pub fn last_physics_clamped_changed(&self) -> &[NodeId] {
        self.layout_tree.scene().last_physics_clamped_changed()
    }

    /// Returns containers whose scroll-snap target settled during the last physics step or gesture end.
    #[inline]
    pub fn last_physics_snapped_nodes(&self) -> &[NodeId] {
        self.layout_tree.scene().last_physics_snapped_nodes()
    }

    /// Clears [`Self::last_physics_snapped_nodes`] after draining pending snap events.
    #[inline]
    pub fn clear_physics_snapped_nodes(&mut self) {
        self.layout_tree.scene_mut().clear_physics_snapped_nodes();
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
            if matches!(kind, ScrollInputKind::SmoothPixels { .. }) {
                self.dismiss_text_input_focus_for_drag_scroll(store);
            }
        }
        outcome
    }

    /// Clears focus from a focused editable control when a drag scroll moves any scroll container
    /// with `Scroll::keyboard_dismiss_mode != KeyboardDismissMode::None`.
    pub(crate) fn dismiss_text_input_focus_for_drag_scroll(&mut self, store: &NodeStore) {
        let Some(focused) = self.focused_node else { return };
        if !crate::RetainedEditHost::is_editable_node(self, store, focused) {
            return;
        }
        let should_dismiss = self
            .layout_tree
            .scene()
            .last_scroll_chain_changed()
            .iter()
            .any(|&id| {
                store
                    .try_row::<Scroll>(id)
                    .is_some_and(|s| s.keyboard_dismiss_mode() != KeyboardDismissMode::None)
            });
        if should_dismiss {
            self.set_focused_node_with_modality(store, None, FocusModality::Pointer);
        }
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
