//! Z-ordered, clip-aware, scroll-shifted, sticky-clamped, animated `Transform2D` hit testing for
//! [`crate::SkiaBackend`] delegating directly to [`nativeview_layout::LaidOutScene`].

use nativeview_abi::{EventBatchBuf, EventSet, NodeId, SurfaceId, TimestampUs, ValidatedEvent};
use nativeview_layout::{
    ForegroundLeafHitHook, GestureEngine, LaidOutScene, PointerHitTest, PointerProbe, PointerResolution,
    ResolvedOverlay, StoreLayoutEngine, TrackpadProbe,
};
use nativeview_compositor::HookOverrides;
use nativeview_store::{ChangeSet, NodeStore};

use nativeview_engine::InteractionTracker;
use nativeview_tables::interaction::{CursorKind, FocusModality, InteractionState};

use crate::SkiaBackend;

/// [`nativeview_layout::LeafHitTestHook`] installed automatically for every
/// [`crate::SkiaPaintPhase::Foreground`] plugin registered in [`crate::SkiaTableRegistry`],
/// reporting Step 7 foreground hit coverage above negative-z-index stacking-context children.
pub type SkiaTableHitHook = ForegroundLeafHitHook;

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    #[inline]
    fn hit_test_impl(
        &self,
        store: &NodeStore,
        x: f32,
        y: f32,
        accepts: impl Fn(NodeId) -> bool,
    ) -> Option<NodeId> {
        let ov = HookOverrides(&self.frame_hooks);
        let scene = self.layout_tree.scene();
        // The compositor plan's bands carry paint pads only: hit outsets need the scene's plan.
        if self.scene.is_initialized()
            && self.scene.matches_store(store)
            && !scene.has_hit_outsets(store)
        {
            scene.hit_test_with_plan_and_overrides(store, self.scene.stacking_plan(), x, y, ov, accepts)
        } else {
            scene.hit_test_where_with_overrides(store, x, y, ov, accepts)
        }
    }

    /// Hit-tests the topmost interactive event target at logical viewport coordinates `(x, y)`.
    pub fn hit_test(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_impl(store, x, y, |id| LaidOutScene::<L>::is_event_target(store, id))
    }

    /// Hit-tests any visible laid-out node (including non-interactive views, cards, text, and
    /// containers) in reverse CSS 2.1 paint order. Used by the live Visual Layout Inspector picker.
    pub fn hit_test_any(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_impl(store, x, y, |_| true)
    }

    /// Hit-tests the topmost node participating in pointer interaction state rules at `(x, y)`.
    pub fn hit_test_interaction(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_impl(store, x, y, |id| {
            self.layout_tree.is_interaction_target(store, id)
        })
    }

    /// Hit-tests the topmost scrollable container under `(x, y)`.
    pub fn hit_test_scroll_container(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_impl(store, x, y, |id| {
            self.layout_tree.scene().is_scroll_container(store, id)
        })
    }

    /// Hit-tests the topmost drop-zone target under `(x, y)`.
    pub fn hit_test_drop_zone(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_impl(store, x, y, |id| {
            LaidOutScene::<L>::is_drop_target(store, id)
        })
    }

    /// Hit-tests the topmost draggable node under `(x, y)`.
    pub fn hit_test_draggable(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_impl(store, x, y, |id| {
            LaidOutScene::<L>::is_draggable_target(store, id)
        })
    }

    /// Evaluates `LayoutEvent::Visibility` using live [`CompositorFrameHook`] overrides
    /// (`HookOverrides(&self.frame_hooks)`).
    #[inline]
    pub fn push_visibility_events(
        &mut self,
        store: &NodeStore,
        surface: SurfaceId,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> usize {
        let ov = HookOverrides(&self.frame_hooks);
        self.layout_tree
            .scene_mut()
            .push_visibility_events_with_overrides(store, surface, timestamp, &ov, out)
    }

    /// Evaluates changed layout/resize/visibility events using live [`CompositorFrameHook`]
    /// overrides (`HookOverrides(&self.frame_hooks)`).
    #[inline]
    pub fn push_changed_layout_events(
        &mut self,
        store: &NodeStore,
        changes: &ChangeSet,
        surface: SurfaceId,
        timestamp: TimestampUs,
        out: &mut EventBatchBuf,
    ) -> usize {
        let ov = HookOverrides(&self.frame_hooks);
        self.layout_tree
            .scene_mut()
            .push_changed_layout_events_with_overrides(store, changes, surface, timestamp, &ov, out)
    }
}

/// The paint-accurate geometry (live animated transforms, the painted stacking plan) the core
/// pointer stage resolves against.
impl<L: StoreLayoutEngine> PointerHitTest for SkiaBackend<L> {
    #[inline]
    fn hit_interaction(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_interaction(store, x, y)
    }

    #[inline]
    fn hit_painted(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.hit_test_any(store, x, y)
    }

    #[inline]
    fn hit_painted_and_interaction(
        &self,
        store: &NodeStore,
        x: f32,
        y: f32,
    ) -> (Option<NodeId>, Option<NodeId>) {
        let first_painted = core::cell::Cell::new(None);
        let hit = self.hit_test_impl(store, x, y, |id| {
            if first_painted.get().is_none() {
                first_painted.set(Some(id));
            }
            self.layout_tree.is_interaction_target(store, id)
        });
        (first_painted.get(), hit)
    }

    #[inline]
    fn overlay_contains(&self, store: &NodeStore, ro: ResolvedOverlay, x: f32, y: f32) -> bool {
        self.overlay_contains_point(store, ro, x, y)
    }

    #[inline]
    fn resolve_transform(
        &self,
        id: NodeId,
        base: Option<nativeview_tables::transform::Transform2D>,
    ) -> Option<nativeview_tables::transform::Transform2D> {
        self.frame_hooks.resolve_transform(id, base)
    }

    #[inline]
    fn resolve_rect(
        &self,
        id: NodeId,
        base: Option<nativeview_engine::LayoutRect>,
    ) -> Option<nativeview_engine::LayoutRect> {
        self.frame_hooks.resolve_rect(id, base)
    }
}

impl<L: StoreLayoutEngine> SkiaBackend<L> {
    /// Returns the shared pointer/focus interaction state tracker.
    #[inline]
    pub fn interaction_tracker(&self) -> &InteractionTracker {
        self.layout_tree.interaction_tracker()
    }

    /// Returns the active [`InteractionState`] flags for `node_id`.
    #[inline]
    pub fn interaction_state(&self, node_id: NodeId) -> InteractionState {
        self.layout_tree.interaction_state(node_id)
    }

    /// Resolves the active pointer [`CursorKind`] for the currently hovered or captured node.
    pub fn current_cursor(&self, store: &NodeStore) -> CursorKind {
        self.layout_tree.current_cursor(store)
    }

    /// Resolves the effective inherited [`CursorKind`] for `node_id`.
    pub fn effective_cursor(&self, store: &NodeStore, node_id: NodeId) -> CursorKind {
        self.layout_tree.effective_cursor(store, node_id)
    }

    /// Returns the node currently holding pointer capture, if any.
    #[inline]
    pub fn captured_node(&self) -> Option<NodeId> {
        self.layout_tree.interaction_tracker().captured_node()
    }

    /// Brings the backend up to a pointer-stage resolution: scrolled containers re-sync their
    /// painted offsets, pseudo-state changes reach the frame hooks.
    fn settle_resolution(&mut self, store: &NodeStore, r: &PointerResolution) {
        if r.scrolled {
            self.sync_scroll_physics_nodes(store, false);
            self.dismiss_text_input_focus_for_drag_scroll(store);
        }
        if r.changed {
            let _ = self.apply_interaction_change(store, r.relayout);
        }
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
        let fh = &self.frame_hooks;
        let r = self.layout_tree.scene_mut().apply_pointer_with_overrides(store, ev, &probe, EventSet::EMPTY, |id, b| fh.resolve_transform(id, b), |_, b| b, out);
        self.settle_resolution(store, &r);
        Some(r)
    }

    /// Resolves a press-drag-release scrub sample of a menu this backend paints outside the scene
    /// ([`nativeview_layout::LaidOutScene::resolve_scrub_pointer`]; the caller hit-tested it),
    /// appending the targeted events to `out` and syncing pseudo-state repaints.
    pub fn resolve_scrub_pointer(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        out: &mut EventBatchBuf,
    ) -> PointerResolution {
        let r = self.layout_tree.scene_mut().resolve_scrub_pointer(store, ev, EventSet::EMPTY, out);
        self.settle_resolution(store, &r);
        r
    }

    /// Resolves raw trackpad sample `ev` (`Magnify` / `Rotate`) through the core trackpad stage
    /// ([`nativeview_layout::LaidOutScene::apply_trackpad`]) against this backend's paint-accurate
    /// hit test, appending the gesture and targeted events to `out`.
    pub fn resolve_trackpad(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        out: &mut EventBatchBuf,
    ) -> Option<PointerResolution> {
        let probe = TrackpadProbe::new(self.layout_tree.scene(), store, ev, &*self)?;
        let r = self.layout_tree.scene_mut().apply_trackpad(store, ev, &probe, EventSet::EMPTY, out);
        self.settle_resolution(store, &r);
        Some(r)
    }

    /// Installs a gesture engine fed every raw pointer and trackpad sample
    /// ([`nativeview_layout::LaidOutScene::set_gesture_engine`]).
    #[inline]
    pub fn set_gesture_engine(&mut self, engine: Box<dyn GestureEngine>) {
        self.layout_tree.scene_mut().set_gesture_engine(engine);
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

    /// Updates interaction focus state (`:focus` / `:focus-visible`) on `node_id` and syncs repaints.
    pub fn set_interaction_focus(&mut self, store: &NodeStore, node_id: Option<NodeId>, modality: FocusModality) -> bool {
        let relayout = self.layout_tree.scene_mut().set_focus_in_store(store, node_id, modality).relayout;
        self.apply_interaction_change(store, relayout)
    }

    /// Updates the active drag-over target (`:drag-over`) and syncs affected node repaints.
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
        self.settle_resolution(store, &r);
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
        self.settle_resolution(store, &r);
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

#[cfg(test)]
mod hook_ownership_tests {
    use std::sync::Arc;

    use nativeview_layout::{LeafHitOutcome, LeafHitTestContext, LeafHitTestHook};
    use nativeview_store::{NodeId, NodeStore, NvTable, TableSlot};

    use crate::{PluginCanvas, SkiaBackend, SkiaPaintPhase, SkiaTableSystem};

    #[derive(NvTable)]
    #[nv_table(name = "test.skia.hit_owner", storage = "sparse")]
    struct CustomFgTable {
        #[effect(paint)]
        pub v: u32,
    }

    struct FgSys;
    impl crate::CompositorTableSystem for FgSys {
        fn slot(&self) -> TableSlot {
            CustomFgTable::slot()
        }
    }
    impl SkiaTableSystem for FgSys {
        fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
            true
        }
    }

    struct BgSys;
    impl crate::CompositorTableSystem for BgSys {
        fn slot(&self) -> TableSlot {
            CustomFgTable::slot()
        }
        fn paint_phase(&self) -> SkiaPaintPhase {
            SkiaPaintPhase::BeforeBorders
        }
    }
    impl SkiaTableSystem for BgSys {
        fn paint(&self, _store: &NodeStore, _node: NodeId, _target: &PluginCanvas<'_>) -> bool {
            true
        }
    }

    struct AlwaysMissHook;
    impl LeafHitTestHook for AlwaysMissHook {
        fn hit_test(&self, _ctx: &LeafHitTestContext<'_>) -> LeafHitOutcome {
            LeafHitOutcome::Miss
        }
    }

    #[test]
    fn sync_table_hit_test_hooks_never_clobbers_or_removes_custom_hooks() {
        let mut store = NodeStore::new();
        let node = {
            let mut tx = store.tx();
            let n = tx.create();
            tx.set_children(NodeId::ROOT, &[n]);
            tx.edit::<CustomFgTable>(n).v(1);
            tx.commit_into(&mut nativeview_store::ChangeSet::default());
            n
        };
        let slot = CustomFgTable::slot();

        // Case 1: custom hook registered BEFORE foreground plugin; plugin later replaced by BeforeBorders.
        let mut b1 = SkiaBackend::new();
        b1.register_hit_test_hook(slot, Arc::new(AlwaysMissHook));
        b1.register_table_system(FgSys);
        assert!(!b1.layout_tree.scene().leaf_hit_test(&store, node, 1.0, 1.0, 10.0, 10.0));
        b1.register_table_system(BgSys);
        assert!(
            !b1.layout_tree.scene().leaf_hit_test(&store, node, 1.0, 1.0, 10.0, 10.0),
            "replacing foreground plugin with BeforeBorders must NOT remove pre-existing custom hook"
        );

        // Case 2: custom hook registered AFTER foreground plugin; plugin later replaced by BeforeBorders.
        let mut b2 = SkiaBackend::new();
        b2.register_table_system(FgSys);
        assert!(b2.layout_tree.scene().leaf_hit_test(&store, node, 1.0, 1.0, 10.0, 10.0));
        b2.register_hit_test_hook(slot, Arc::new(AlwaysMissHook));
        assert!(!b2.layout_tree.scene().leaf_hit_test(&store, node, 1.0, 1.0, 10.0, 10.0));
        b2.register_table_system(BgSys);
        assert!(
            !b2.layout_tree.scene().leaf_hit_test(&store, node, 1.0, 1.0, 10.0, 10.0),
            "removing foreground plugin must NOT remove user-registered custom hook"
        );

        // Case 3: default SkiaTableHitHook IS auto-removed when no custom hook took ownership.
        let mut b3 = SkiaBackend::new();
        b3.register_table_system(FgSys);
        assert!(b3.layout_tree.scene().has_hit_test_hook(slot));
        b3.register_table_system(BgSys);
        assert!(!b3.layout_tree.scene().has_hit_test_hook(slot));
        assert_eq!(CustomFgTable { v: 1 }.v, 1);
    }
}
