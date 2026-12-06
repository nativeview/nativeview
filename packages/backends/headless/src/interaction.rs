//! Interactive pseudo-state tracking and cursor resolution forwarding to [`nativeview_layout::LaidOutScene`].

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, SurfaceId, TimestampUs, ValidatedEvent,
    NV_POINTER_TYPE_MOUSE,
};
use nativeview_engine::InteractionTracker;
use nativeview_layout::{PointerResolution, StoreLayoutEngine};
use nativeview_store::{NodeId, NodeStore, RowPatchView};
use nativeview_tables::interaction::{CursorKind, FocusModality, InteractionState};
use nativeview_tables::snapshots::{LayoutSnapshot, VisualSnapshot};

use crate::HeadlessBackend;

impl<L: StoreLayoutEngine> HeadlessBackend<L> {
    #[inline]
    pub fn interaction_tracker(&self) -> &InteractionTracker {
        self.scene.interaction_tracker()
    }

    #[inline]
    pub fn interaction_state(&self, node_id: NodeId) -> InteractionState {
        self.scene.interaction_state(node_id)
    }

    #[inline]
    pub fn set_node_disabled(&mut self, id: NodeId, disabled: bool) -> &[NodeId] {
        self.scene.set_node_disabled(id, disabled)
    }

    #[inline]
    pub fn is_interaction_target(&self, store: &NodeStore, id: NodeId) -> bool {
        self.scene.is_interaction_target(store, id)
    }

    #[inline]
    pub fn hit_test_interaction(&self, store: &NodeStore, x: f32, y: f32) -> Option<NodeId> {
        self.scene.hit_test_interaction(store, x, y)
    }

    #[inline]
    pub fn visit_effective_patches<'a>(
        &self,
        store: &'a NodeStore,
        id: NodeId,
        f: impl FnMut(RowPatchView<'a>),
    ) {
        self.scene.visit_effective_patches(store, id, f);
    }

    #[inline]
    pub fn effective_visual(&self, store: &NodeStore, id: NodeId) -> VisualSnapshot {
        self.scene.effective_visual(store, id)
    }

    #[inline]
    pub fn effective_layout_and_visual(
        &self,
        store: &NodeStore,
        id: NodeId,
    ) -> (LayoutSnapshot, VisualSnapshot) {
        self.scene.effective_layout_and_visual(store, id)
    }

    #[inline]
    pub fn effective_cursor(&self, store: &NodeStore, id: NodeId) -> CursorKind {
        self.scene.effective_cursor(store, id)
    }

    #[inline]
    pub fn current_cursor(&self, store: &NodeStore) -> CursorKind {
        self.scene.current_cursor(store)
    }

    #[inline]
    pub fn interaction_tracker_mut(&mut self) -> &mut InteractionTracker {
        self.scene.interaction_tracker_mut()
    }

    /// Moves the mouse's `:hover` to `target` directly (no hit test, no events).
    #[inline]
    pub fn hover_node(&mut self, store: &NodeStore, target: Option<NodeId>) -> &[NodeId] {
        self.scene.pointer_move_in_store(store, target).dirty
    }

    /// Resolves raw pointer sample `ev` through the core pointer stage
    /// ([`nativeview_layout::LaidOutScene::resolve_pointer`]), appending the targeted events to
    /// `out`.
    #[inline]
    pub fn dispatch_pointer(
        &mut self,
        store: &NodeStore,
        ev: &ValidatedEvent<'_>,
        out: &mut EventBatchBuf,
    ) -> Option<PointerResolution> {
        self.scene.resolve_pointer(store, ev, out)
    }

    /// Test driver: resolves a primary-button mouse sample of `kind` at `(x, y)`, returning the
    /// resolution and the targeted events.
    pub fn dispatch_mouse(
        &mut self,
        store: &NodeStore,
        kind: InteractionEvent,
        x: f32,
        y: f32,
    ) -> (PointerResolution, EventBatchBuf) {
        let mut raw = EventBatchBuf::with_capacity(1, 0);
        raw.push_pointer_raw(SurfaceId::ROOT, TimestampUs::ZERO, kind, x, y, 1, 0, NV_POINTER_TYPE_MOUSE, EventFlags::EMPTY);
        let mut out = EventBatchBuf::new();
        let ev = raw.as_validated().get(0).expect("one raw sample");
        let r = self.scene.resolve_pointer(store, &ev, &mut out).unwrap_or_default();
        (r, out)
    }

    /// Moves focus to `node_id` under `modality`, returning the dirty nodes.
    #[inline]
    pub fn set_focus(
        &mut self,
        store: &NodeStore,
        node_id: Option<NodeId>,
        modality: FocusModality,
    ) -> &[NodeId] {
        self.scene.set_focus_in_store(store, node_id, modality).dirty
    }
}
