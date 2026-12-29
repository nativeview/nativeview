//! Headless integration tests for `nativeview-virtual-list` (`view` feature) over real
//! `ReactiveSurface` + `HeadlessBackend` (`TaffyStoreLayout`) and live `SurfaceRuntime` 2-pass
//! pre-publish relayout.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    EventBatchBuf, EventFlags, FrameId, KeyEventInput, NodeId, NvLayoutRect, ScrollEventInput,
    SurfaceId, TimestampUs,
};
use nativeview_accessibility::SetSemantics;
use nativeview_app::ReactiveRuntimeApp;
use nativeview_backend_headless::{HeadlessBackend, HeadlessMutation};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_reactive::{LocalSignal, untrack};
use nv_runtime::{FrameTickHook, RuntimeBuilder, TickDemand};
use nativeview_store::{NodeStore, Transaction};
use nativeview_style::TypedStyle;
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{
    Accessibility, Direction as LayoutDirection, Layout, Scroll, ScrollAxes, Transform,
};
use nativeview_view::{IntoAnyView, Node, ReactiveSurface, Text, View};
use nativeview_virtual_list::{
    AnchorConfig, AriaConfig, Axis, InlineDirection, InitialAnchor, ItemKey, ItemLoadState,
    OverscanConfig, PositioningMode, PrefetchConfig, Px16, RowContent,
    RecycledSlot, RevealPhase, ScrollAlign, StickToEndConfig, StickyHeaderPlacement, StickyMode, StickySpec,
    UserScrollState, VirtualList, VirtualListController, VirtualListControllerConfig,
    sticky_specs_from_indices, use_recycling_state,
};

struct Harness {
    surface: ReactiveSurface,
    backend: HeadlessBackend,
    frame_id: FrameId,
    ts_us: u64,
    layout_buf: EventBatchBuf,
}

impl Harness {
    fn new<V: View + 'static>(width: f32, height: f32, root: impl FnOnce() -> V + 'static) -> Self {
        let mut backend = HeadlessBackend::new();
        backend.set_viewport(
            SurfaceId::ROOT,
            Viewport {
                width,
                height,
                scale_factor: 1.0,
            },
        );
        let mut h = Self {
            surface: ReactiveSurface::new(SurfaceId::ROOT, root),
            backend,
            frame_id: FrameId::ZERO,
            ts_us: 16_000,
            layout_buf: EventBatchBuf::new(),
        };
        h.render();
        h
    }

    fn render(&mut self) {
        self.frame_id = self.frame_id.next();
        self.surface
            .commit_to(self.frame_id, &mut self.backend)
            .expect("commit_to succeeded");
    }

    /// Commits layout and delivers changed `LayoutEvent::Layout` rects back into `ReactiveSurface`,
    /// iterating up to `max_passes` until layout converges (simulating host layout feedback).
    fn pump_layout(&mut self, max_passes: usize) {
        for _ in 0..max_passes {
            self.ts_us += 16_000;
            self.layout_buf.clear();
            let pushed = self.backend.scene_mut().push_changed_layout_events(
                self.surface.store(),
                self.surface.last_changes(),
                SurfaceId::ROOT,
                TimestampUs(self.ts_us),
                &mut self.layout_buf,
            );
            if pushed == 0 {
                break;
            }
            let events = self.layout_buf.as_validated();
            let dirty = self.surface.dispatch_events(events);
            if dirty || self.surface.has_dirty_work() {
                self.render();
            } else {
                break;
            }
        }
    }

    fn dispatch_scroll(&mut self, node: NodeId, x: f32, y: f32, dt_ms: u64) {
        self.ts_us += dt_ms.max(1) * 1_000;
        let mut buf = EventBatchBuf::new();
        buf.push_scroll(ScrollEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(self.ts_us),
            x,
            y,
            content_width: 400.0,
            content_height: 10_000.0,
        });
        let _ = self.surface.dispatch_events(buf.as_validated());
        self.render();
    }

    fn dispatch_key(&mut self, node: NodeId, key: &str) {
        self.ts_us += 16_000;
        let mut buf = EventBatchBuf::new();
        buf.push_key_down(KeyEventInput {
            surface: SurfaceId::ROOT,
            node,
            timestamp: TimestampUs(self.ts_us),
            key_code: 0,
            key,
            code: key,
            flags: EventFlags::default(),
        });
        let _ = self.surface.dispatch_events(buf.as_validated());
        self.render();
    }

    fn find(&self, tid: &str) -> NodeId {
        let found = self.surface.store().find_by_test_id(tid);
        assert!(found.is_some(), "missing test_id '{tid}'");
        found.expect("test_id verified present")
    }

    fn maybe_find(&self, tid: &str) -> Option<NodeId> {
        self.surface.store().find_by_test_id(tid)
    }

    fn scroll_row(&self, id: NodeId) -> nativeview_tables::tables::ScrollRef<'_> {
        self.surface
            .store()
            .try_row::<Scroll>(id)
            .expect("node has Scroll row")
    }
}


mod back_scroll_restore;
mod modes_and_runtime;
mod scroll_and_anchor;
