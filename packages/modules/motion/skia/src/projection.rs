//! Layout projection for [`crate::MotionDriver`]: the shared
//! [`nativeview_motion::ProjectionEngine`] fed from Skia commits, `after_layout` rects, and scroll
//! callbacks, with its poses applied at paint time (transform, radius, opacity, top-layer
//! promotion, clip).

use nativeview_abi::NvScrollContainer;
use nativeview_engine::LayoutRect;
use nativeview_motion::projection::{authored_transform, ProjectionHandle, ProjectionLayout};
use nativeview_motion::{Motion, MotionPreference, ProjectionEngine};
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable};
use nativeview_tables::snapshots::VisualSnapshot;
use nativeview_tables::transform::Transform2D;

struct SkiaLayout<'a> {
    store: &'a NodeStore,
    layout_of: &'a dyn Fn(NodeId) -> Option<LayoutRect>,
    scroll_of: &'a dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>,
}

impl ProjectionLayout for SkiaLayout<'_> {
    #[inline]
    fn rect(&self, id: NodeId) -> Option<LayoutRect> {
        (self.layout_of)(id)
    }

    #[inline]
    fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.store.parent(id)
    }

    #[inline]
    fn transform(&self, id: NodeId) -> Option<Transform2D> {
        authored_transform(self.store, id)
    }

    #[inline]
    fn scroll_offset(&self, id: NodeId) -> Option<[f32; 2]> {
        (self.scroll_of)(id).map(|(_, (x, y))| [x, y])
    }
}

/// The driver's projection engine plus its command queue.
#[derive(Debug, Clone, Default)]
pub(crate) struct Projection {
    engine: ProjectionEngine,
    handle: ProjectionHandle,
    /// The promoted set changed: the backend must rebuild its stacking plan.
    full_sync: bool,
}

impl Projection {
    /// A fresh engine fed by an existing command queue (backend reset keeps app handles valid).
    pub(crate) fn with_handle(handle: ProjectionHandle) -> Self {
        Self { engine: ProjectionEngine::new(), handle, full_sync: false }
    }

    #[inline]
    pub(crate) fn take_needs_full_sync(&mut self) -> bool {
        core::mem::take(&mut self.full_sync)
    }

    #[inline]
    pub(crate) fn handle(&self) -> ProjectionHandle {
        self.handle.clone()
    }

    pub(crate) fn after_commit(&mut self, store: &NodeStore, changes: &ChangeSet) {
        let detached = changes.table(Motion::slot()).map_or(&[][..], |t| t.detached.as_slice());
        self.engine.on_commit(store, &changes.created, &changes.touched, &changes.removed, detached);
        // Poses that changed without a layout pass (an unmount revealing a covered owner) have
        // no dirty list here: rebuild once.
        let mut any = false;
        self.full_sync |= self.engine.drain_changed(|_| any = true) | any;
        self.engine.drain_settled(|_| {});
    }

    pub(crate) fn after_layout(
        &mut self,
        store: &NodeStore,
        layout_of: &dyn Fn(NodeId) -> Option<LayoutRect>,
        scroll_of: &dyn Fn(NodeId) -> Option<(NvScrollContainer, (f32, f32))>,
        scroll_only: bool,
        composite_dirty: &mut Vec<NodeId>,
        paint_dirty: &mut Vec<NodeId>,
    ) {
        if self.engine.tracked_len() == 0 {
            return;
        }
        self.engine.on_layout(&SkiaLayout { store, layout_of, scroll_of }, scroll_only);
        self.handle.apply_to(&mut self.engine);
        self.flush(composite_dirty, paint_dirty);
    }

    pub(crate) fn on_scroll(&mut self, id: NodeId, x: f32, y: f32, composite_dirty: &mut Vec<NodeId>, paint_dirty: &mut Vec<NodeId>) {
        if self.engine.set_scroll_offset(id, x, y) {
            self.flush(composite_dirty, paint_dirty);
        }
    }

    /// Steps flights, pushing changed nodes; returns whether anything changed.
    pub(crate) fn advance(&mut self, dt_s: f32, composite_dirty: Option<&mut Vec<NodeId>>, paint_dirty: Option<&mut Vec<NodeId>>) -> bool {
        // Owners revealed since the last layout match first, so a command addresses the flight
        // their match starts (the native hook does the same in `projection_tick`).
        let mut changed = !self.engine.needs_layout() && self.engine.match_revealed();
        changed |= self.handle.apply_to(&mut self.engine);
        changed |= self.engine.tick(dt_s);
        let (mut c, mut p) = (composite_dirty, paint_dirty);
        let mut any = false;
        let promoted = self.engine.drain_changed(|id| {
            any = true;
            if let Some(out) = c.as_deref_mut() {
                out.push(id);
            }
            if let Some(out) = p.as_deref_mut() {
                out.push(id);
            }
        });
        self.full_sync |= promoted;
        self.engine.drain_settled(|_| {});
        changed || any || promoted
    }

    fn flush(&mut self, composite_dirty: &mut Vec<NodeId>, paint_dirty: &mut Vec<NodeId>) {
        self.full_sync |= self.engine.drain_changed(|id| {
            composite_dirty.push(id);
            paint_dirty.push(id);
        });
        self.engine.drain_settled(|_| {});
    }

    #[inline]
    pub(crate) fn needs_next_frame(&self) -> bool {
        self.engine.needs_tick() || self.handle.has_pending()
    }

    pub(crate) fn set_preference(&mut self, pref: MotionPreference) -> bool {
        self.engine.set_preference(pref);
        let mut any = false;
        let promoted = self.engine.drain_changed(|_| any = true);
        self.engine.drain_settled(|_| {});
        // Snapped poses may touch any node: rebuild once.
        self.full_sync |= any || promoted;
        any || promoted
    }

    #[inline]
    pub(crate) fn apply_visual(&self, node: NodeId, style: &mut VisualSnapshot) {
        if let Some(p) = self.engine.pose(node) {
            if let Some(r) = p.radius {
                style.border_radius = r;
            }
            style.opacity = p.opacity_of(style.opacity);
        }
    }

    #[inline]
    pub(crate) fn resolve_transform(&self, node: NodeId, base: Option<Transform2D>) -> Option<Transform2D> {
        match self.engine.pose(node) {
            Some(p) => p.transform(base),
            None => base,
        }
    }

    #[inline]
    pub(crate) fn has_promotions(&self) -> bool {
        self.engine.has_promotions()
    }

    #[inline]
    pub(crate) fn is_promoted(&self, node: NodeId) -> bool {
        self.engine.pose(node).is_some_and(|p| p.promote)
    }

    #[inline]
    pub(crate) fn clip(&self, node: NodeId) -> Option<(LayoutRect, f32)> {
        self.engine.pose(node).and_then(|p| p.clip)
    }
}
