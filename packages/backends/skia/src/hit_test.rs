//! Z-ordered, clip-aware, scroll-shifted, sticky-clamped, animated `Transform2D` hit testing for
//! [`crate::SkiaBackend`] delegating directly to [`nativeview_layout::LaidOutScene`].

use std::sync::{Arc, OnceLock};

use nativeview_abi::{EventBatchBuf, NodeId, SurfaceId, TimestampUs, ValidatedEvent};
use nativeview_layout::{
    LaidOutScene, LeafHitTestHook, PointerHitTest, PointerProbe, PointerResolution,
    ResolvedOverlay, StoreLayoutEngine,
};
use nativeview_store::NodeStore;

use nativeview_engine::InteractionTracker;
use nativeview_tables::interaction::{CursorKind, FocusModality, InteractionState};

use crate::SkiaBackend;

/// [`LeafHitTestHook`] installed automatically for every [`crate::SkiaPaintPhase::Foreground`]
/// plugin registered in [`crate::SkiaTableRegistry`], reporting Step 7 foreground hit coverage
/// above negative-z-index stacking-context children.
#[derive(Debug, Default, Clone, Copy)]
pub struct SkiaTableHitHook;

impl SkiaTableHitHook {
    /// Returns a process-wide shared `Arc<dyn LeafHitTestHook>` (zero per-registration allocation).
    #[inline]
    pub fn shared() -> Arc<dyn LeafHitTestHook> {
        static SHARED: OnceLock<Arc<dyn LeafHitTestHook>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| Arc::new(Self)))
    }
}

impl LeafHitTestHook for SkiaTableHitHook {}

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
            self.layout_tree.scene().hit_test_with_plan(
                store,
                self.scene.stacking_plan(),
                x,
                y,
                |id, base| self.frame_hooks.resolve_transform(id, base),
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

/// The paint-accurate geometry (live animated transforms, the painted stacking plan) the core
/// pointer stage resolves against.
impl<L: StoreLayoutEngine> PointerHitTest for SkiaBackend<L> {
    #[inline]
    fn hit_interaction(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_interaction(store, x, y).or_else(|| self.hit_test(store, x, y))
    }

    #[inline]
    fn hit_painted(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_any(store, x, y)
    }

    #[inline]
    fn overlay_contains(&self, store: &NodeStore, ro: ResolvedOverlay, x: f32, y: f32) -> bool {
        self.overlay_contains_point(store, ro, x, y)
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
        let dirty_paras = self
            .layout_tree
            .scene()
            .paragraphs()
            .map_or(&[][..], |p| p.dirty_paint_paragraphs());
        let filtered = nativeview_layout::interaction::filter_visual_interaction_dirty(
            store,
            dirty,
            dirty_paras,
        );
        if relayout {
            self.sync_layout_delta(store, filtered.as_slice());
        } else if !filtered.is_empty() {
            self.update_scene_paint_nodes(store, filtered.as_slice());
        }
        true
    }

    /// Resolves raw pointer sample `ev` through the core pointer stage
    /// ([`nativeview_layout::LaidOutScene::apply_pointer`]) against this backend's paint-accurate
    /// hit test, appending the targeted events to `out` and syncing pseudo-state repaints.
    pub fn resolve_pointer(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        out: &mut EventBatchBuf,
    ) -> Option<PointerResolution> {
        let probe = PointerProbe::new(self.layout_tree.scene(), store, ev, &*self, out)?;
        let r = self.layout_tree.scene_mut().apply_pointer(store, ev, &probe, out);
        if r.changed {
            let _ = self.apply_interaction_change(store, r.relayout);
        }
        Some(r)
    }

    /// [`Self::resolve_pointer`] of a [`nativeview_layout::with_mouse_sample`] mouse sample
    /// (test drivers, benches and tools; zero allocations once `out` is warm).
    pub fn resolve_mouse(
        &mut self,
        store: &NodeStore,
        kind: nativeview_abi::InteractionEvent,
        x: f32,
        y: f32,
        out: &mut EventBatchBuf,
    ) -> PointerResolution {
        nativeview_layout::with_mouse_sample(kind, x, y, |ev| self.resolve_pointer(store, ev, out)).unwrap_or_default()
    }

    /// Applies an app's W3C capture request as the pointer's pending capture.
    #[inline]
    pub fn request_pointer_capture(
        &mut self,
        store: &NodeStore,
        req: nativeview_engine::tracker::PointerCaptureRequest,
    ) -> Result<(), nativeview_engine::tracker::CaptureError> {
        self.layout_tree.scene_mut().request_pointer_capture(store, req)
    }

    pub fn set_interaction_focus(&mut self, store: &NodeStore, node_id: Option<NodeId>, modality: FocusModality) -> bool {
        let relayout = self.layout_tree.scene_mut().set_focus_in_store(store, node_id, modality).relayout;
        self.apply_interaction_change(store, relayout)
    }

    pub fn set_drag_over(&mut self, store: &NodeStore, target: Option<NodeId>) -> bool {
        let relayout = self.layout_tree.scene_mut().set_drag_over_in_store(store, target).relayout;
        self.apply_interaction_change(store, relayout)
    }

    /// A host gesture (drag and drop) takes pointer `key` over
    /// ([`nativeview_layout::LaidOutScene::take_over_pointer`]): `pointercancel` lands in `out`.
    pub fn take_over_pointer(
        &mut self,
        store: &NodeStore,
        key: nativeview_engine::tracker::PointerKey,
        surface: SurfaceId,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> PointerResolution {
        let r = self.layout_tree.scene_mut().take_over_pointer(store, key, surface, timestamp, out);
        if r.changed {
            let _ = self.apply_interaction_change(store, r.relayout);
        }
        r
    }

    /// Fires due core gesture deadlines (long press) on the frame clock `now_ms`
    /// ([`nativeview_layout::LaidOutScene::tick_gestures`]).
    pub fn tick_gestures(
        &mut self,
        store: &NodeStore,
        surface: SurfaceId,
        now_ms: u64,
        out: &mut EventBatchBuf,
    ) -> PointerResolution {
        let r = self.layout_tree.scene_mut().tick_gestures(store, surface, now_ms, out);
        if r.changed {
            let _ = self.apply_interaction_change(store, r.relayout);
        }
        r
    }

    /// The frame the core gesture arenas need next (`Idle` without a pending long press).
    #[inline]
    pub fn gesture_demand(&self, now_ms: u64) -> nativeview_engine::ext::frame::TickDemand {
        self.layout_tree.scene().gesture_demand(now_ms)
    }

    /// The resolved gesture settings (slop, long press, fling) of the core pointer stage.
    #[inline]
    pub fn gesture_settings(&self) -> nativeview_abi::runtime::NvGestureSettings {
        self.layout_tree.scene().gesture_settings()
    }
}
