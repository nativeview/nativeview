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
        Self::of(width, height, ReactiveSurface::new(SurfaceId::ROOT, root))
    }

    fn of(width: f32, height: f32, surface: ReactiveSurface) -> Self {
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
            surface,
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
mod built_again;
mod modes_and_runtime;
mod scroll_and_anchor;

fn check_prepare_at_fling_settle(y: f32, delay_ms: u64) {
    let handle = Rc::new(Cell::new(None));
    let out = handle.clone();
    let mut h = Harness::new(320.0, 200.0, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 100,
            fixed_item_size: Some(40.0),
            row_content: RowContent::Exact,
            overscan: OverscanConfig {
                base_px16: Px16::ZERO,
                trailing_px16: Px16::ZERO,
                max_leading_px16: Px16::ZERO,
                lookahead_secs: 0.0,
            },
            ..VirtualListControllerConfig::default()
        });
        out.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(200.0)
            .test_id("prepare")
            .render_item(|idx: usize| Text(idx.to_string()).into_any_view())
            .build()
    });
    let ctrl = handle.get().expect("mounted list");
    let node = h.find("prepare");
    h.dispatch_scroll(node, 0.0, 400.0, 16);
    let scroll_ms = h.ts_us / 1_000;
    h.surface.in_root_scope(|| {
        let mounted = || untrack(|| ctrl.visible_range().get());
        let prepare = |ms| ctrl.on_prepare_rect(0.0, y, 320.0, 1_000.0 - y, ms);
        assert_eq!(mounted(), 10..15);
        prepare(scroll_ms + 149);
        assert_eq!(ctrl.user_scroll_state(), UserScrollState::Flinging);
        assert_eq!(mounted(), 10..25);
        // An identical request must renew the window even if the fling expired between events.
        let now = scroll_ms + delay_ms;
        prepare(now);
        ctrl.tick(now);
        assert_eq!(ctrl.user_scroll_state(), UserScrollState::Idle);
        assert_eq!(mounted(), 10..25);
        assert_eq!(untrack(|| ctrl.scroll_offset().get()), 400.0);
        ctrl.tick(now + 499);
        assert_eq!(mounted(), 10..25);
        ctrl.tick(now + 500);
        assert_eq!(mounted(), 10..15);
    });

    // Without a fresh prepare, the next fling must still discard its own speculative rows.
    h.dispatch_scroll(node, 0.0, 440.0, delay_ms + 600);
    let scroll_ms = h.ts_us / 1_000;
    h.surface.in_root_scope(|| {
        ctrl.on_prepare_rect(0.0, y, 320.0, 1_000.0 - y, scroll_ms + 149);
        assert_eq!(untrack(|| ctrl.visible_range().get()), 11..25);
        ctrl.tick(scroll_ms + 150);
        assert_eq!(untrack(|| ctrl.visible_range().get()), 11..16);
    });
}

#[test]
fn disjoint_prepare_at_fling_settle_survives_reconcile() {
    check_prepare_at_fling_settle(680.0, 150);
}

#[test]
fn overlapping_prepare_after_fling_settle_survives_reconcile() {
    check_prepare_at_fling_settle(520.0, 350);
}
