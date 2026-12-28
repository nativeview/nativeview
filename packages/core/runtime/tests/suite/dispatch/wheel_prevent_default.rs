//! Verifies native `SurfaceRuntime` wheel dispatch ordering:
//! - When an ancestor listens to `InteractionEvent::Wheel` and calls `prevent_default()`, native
//!   `apply_scroll_chain` is skipped (no double-scroll or vertical page leak) and `Disposition`
//!   reports `ConsumedPreventDefault`.
//! - When the `Wheel` listener does NOT call `prevent_default()` (e.g. boundary chaining or 2D
//!   trackpad pass-through), native `apply_scroll_chain` runs normally and delivers resulting
//!   `ScrollEvent::Scroll` events.
//! - When NO ancestor listens to `InteractionEvent::Wheel`, Stage 0 fast-path runs directly.

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, FrameId, InteractionEvent, NodeId, NvScrollOffset,
    ScrollEvent, SurfaceId, TimestampUs, ValidatedEvents,
};
use nativeview_engine::Viewport;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{FlexDirection, Interaction, Layout, Scroll, ScrollAxes};
use nv_runtime::{AppFrame, Disposition, RuntimeApp, RuntimeBuilder, SurfaceRuntime};

struct WheelApp {
    store: NodeStore,
    changes: ChangeSet,
    rendered: bool,
    prevent: Rc<Cell<bool>>,
    wheel_count: Rc<Cell<u32>>,
    scroll_events: Rc<Cell<u32>>,
    default_prevented: bool,
}

impl RuntimeApp for WheelApp {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        if std::mem::replace(&mut self.rendered, true) {
            return AppFrame::Clean;
        }
        AppFrame::Direct {
            changes: &self.changes,
        }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut dirty = false;
        self.default_prevented = false;
        for ev in events.iter() {
            if ev.interaction() == Some(InteractionEvent::Wheel) {
                self.wheel_count.set(self.wheel_count.get() + 1);
                if self.prevent.get() {
                    self.default_prevented = true;
                    dirty = true;
                }
            } else if ev.scroll_event() == Some(ScrollEvent::Scroll) {
                self.scroll_events.set(self.scroll_events.get() + 1);
            }
        }
        dirty
    }

    fn take_default_prevented(&mut self) -> bool {
        std::mem::take(&mut self.default_prevented)
    }

    fn direct_store(&self) -> Option<&NodeStore> {
        Some(&self.store)
    }

    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
        Some(&mut self.store)
    }
}

struct WheelHarness {
    rt: SurfaceRuntime,
    v_page: NodeId,
    h_strip: NodeId,
    pill: NodeId,
    prevent: Rc<Cell<bool>>,
    wheel_count: Rc<Cell<u32>>,
    scroll_events: Rc<Cell<u32>>,
}

fn mount_nested_scrollers(listen_wheel: bool) -> WheelHarness {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (v_page, h_strip, pill) = {
        let mut tx = store.tx();
        let v_page = tx.create();
        let h_strip = tx.create();
        let pill = tx.create();
        let spacer = tx.create();

        tx.edit::<Layout>(v_page)
            .width(Length::points(300.0))
            .height(Length::points(200.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(v_page)
            .axes(ScrollAxes::Vertical)
            .listeners(EventSet::one(ScrollEvent::Scroll));

        tx.edit::<Layout>(h_strip)
            .width(Length::points(300.0))
            .height(Length::points(50.0))
            .flex_direction(FlexDirection::Row)
            .flex_shrink(0.0);
        tx.edit::<Scroll>(h_strip)
            .axes(ScrollAxes::Horizontal)
            .listeners(EventSet::one(ScrollEvent::Scroll));
        if listen_wheel {
            tx.edit::<Interaction>(h_strip)
                .listeners(EventSet::one(InteractionEvent::Wheel));
        }

        tx.edit::<Layout>(pill)
            .width(Length::points(600.0))
            .height(Length::points(40.0))
            .flex_shrink(0.0);
        tx.edit::<Layout>(spacer)
            .width(Length::points(300.0))
            .height(Length::points(600.0))
            .flex_shrink(0.0);

        tx.set_children(NodeId::ROOT, &[v_page]);
        tx.set_children(v_page, &[h_strip, spacer]);
        tx.set_children(h_strip, &[pill]);
        tx.commit_into(&mut changes);
        (v_page, h_strip, pill)
    };

    let prevent = Rc::new(Cell::new(false));
    let wheel_count = Rc::new(Cell::new(0));
    let scroll_events = Rc::new(Cell::new(0));
    let app = WheelApp {
        store,
        changes,
        rendered: false,
        prevent: Rc::clone(&prevent),
        wheel_count: Rc::clone(&wheel_count),
        scroll_events: Rc::clone(&scroll_events),
        default_prevented: false,
    };
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 300.0,
            height: 200.0,
            scale_factor: 1.0,
        })
        .app(Box::new(app))
        .build();
    let _ = rt.tick(0.0).expect("initial tick");
    // Initial frame-0 layout reports scroll viewport/content extents for both subscribed scrollers;
    // reset the counter so subsequent assertions measure only wheel-driven scroll events.
    assert_eq!(scroll_events.get(), 2);
    scroll_events.set(0);
    WheelHarness {
        rt,
        v_page,
        h_strip,
        pill,
        prevent,
        wheel_count,
        scroll_events,
    }
}

fn published_scroll_xy(rt: &SurfaceRuntime, scroller: NodeId) -> (f32, f32) {
    let g = rt.acquire_scene().expect("scene");
    let v = g.view();
    if v.scroll_count == 0 || v.scroll_offsets.is_null() {
        return (0.0, 0.0);
    }
    // SAFETY: `g` holds the scene lock for `scroll_count` entries.
    let slice = unsafe { std::slice::from_raw_parts(v.scroll_offsets, v.scroll_count as usize) };
    slice
        .iter()
        .find(|s| s.node_id == scroller.raw())
        .map_or((0.0, 0.0), |s: &NvScrollOffset| (s.x, s.y))
}

#[test]
fn wheel_listener_prevent_default_suppresses_vertical_scroll_chain_and_pass_through_chains() {
    let mut h = mount_nested_scrollers(true);

    // 1. Listener calls `prevent_default()`: vertical page MUST NOT scroll!
    h.prevent.set(true);
    let mut batch = EventBatchBuf::new();
    batch.push_wheel(
        SurfaceId::ROOT,
        h.pill,
        TimestampUs(16_000),
        0.0,
        60.0,
        EventFlags::EMPTY,
    );
    let outcome = h
        .rt
        .dispatch_events_with_outcome(batch.as_validated())
        .expect("dispatch");
    let _ = h.rt.tick(16.0).expect("tick 1");
    assert_eq!(outcome.disposition, Disposition::ConsumedPreventDefault);
    assert_eq!(h.wheel_count.get(), 1);
    assert_eq!(
        published_scroll_xy(&h.rt, h.v_page),
        (0.0, 0.0),
        "prevent_default() on Wheel must suppress native vertical scroll chaining"
    );
    assert_eq!(h.scroll_events.get(), 0);

    // 2. Listener does NOT call `prevent_default()` (e.g. boundary reached): vertical page scrolls!
    h.prevent.set(false);
    batch.clear();
    batch.push_wheel(
        SurfaceId::ROOT,
        h.pill,
        TimestampUs(32_000),
        0.0,
        60.0,
        EventFlags::EMPTY,
    );
    let outcome = h
        .rt
        .dispatch_events_with_outcome(batch.as_validated())
        .expect("dispatch");
    let _ = h.rt.tick(32.0).expect("tick 2");
    assert_eq!(outcome.disposition, Disposition::PassThrough);
    assert_eq!(h.wheel_count.get(), 2);
    assert_eq!(
        published_scroll_xy(&h.rt, h.v_page),
        (0.0, 60.0),
        "non-prevented Wheel must chain natively to ancestor vertical scroller"
    );
    assert_eq!(
        h.scroll_events.get(),
        1,
        "native scroll chain fallback must deliver ScrollEvent::Scroll"
    );

    // 3. 2D trackpad delta passed through scrolls BOTH horizontal strip and vertical page natively.
    batch.clear();
    batch.push_wheel(
        SurfaceId::ROOT,
        h.pill,
        TimestampUs(48_000),
        45.0,
        25.0,
        EventFlags::EMPTY,
    );
    let _ = h
        .rt
        .dispatch_events_with_outcome(batch.as_validated())
        .expect("dispatch");
    let _ = h.rt.tick(48.0).expect("tick 3");
    assert_eq!(published_scroll_xy(&h.rt, h.h_strip), (45.0, 0.0));
    assert_eq!(published_scroll_xy(&h.rt, h.v_page), (0.0, 85.0));
}

#[test]
fn wheel_without_listener_keeps_stage0_fast_path() {
    let mut h = mount_nested_scrollers(false);
    let mut batch = EventBatchBuf::new();
    batch.push_wheel(
        SurfaceId::ROOT,
        h.pill,
        TimestampUs(16_000),
        30.0,
        50.0,
        EventFlags::EMPTY,
    );
    let _ = h
        .rt
        .dispatch_events_with_outcome(batch.as_validated())
        .expect("dispatch");
    let _ = h.rt.tick(16.0).expect("tick 1");
    assert_eq!(h.wheel_count.get(), 0);
    assert_eq!(published_scroll_xy(&h.rt, h.h_strip), (30.0, 0.0));
    assert_eq!(published_scroll_xy(&h.rt, h.v_page), (0.0, 50.0));
    assert!(h.scroll_events.get() >= 2);
}
