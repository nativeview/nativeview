//! End-to-end arbitration, edge-case, factory, and zero-alloc regression tests for
//! [`nv_runtime::DefaultGestureEngine`].

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, FrameId, InteractionEvent, NodeId, NvTrackpadPhase,
    RawPointerInput, RawTrackpadInput, ScrollEvent, SurfaceId, TimestampUs, ValidatedEvents,
    NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::{CoreRecognizer, PointerSample, TrackpadSample};
use nativeview_engine::tracker::PointerKey;
use nativeview_engine::Viewport;
use nativeview_layout::{GestureEngine, GestureEngineCx};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore, NvTable};
use nativeview_tables::tables::{
    register_core_tables, FlexDirection, Interaction, Layout, Scroll, ScrollAxes, TouchAction,
};
use nativeview_test_support::count_allocs;
use nv_runtime::{
    clear_default_gesture_engine, register_default_gesture_engine, AppFrame, RuntimeApp,
    RuntimeBuilder, SurfaceRuntime,
};

/// Minimal 2-word sparse `nv.gesture` table matching `GestureTable::DESC` (`NV_TABLE_GESTURE`).
#[derive(NvTable)]
#[nv_table(name = "nv.gesture", storage = "sparse", flags = "publish")]
struct TestGestureRow {
    #[effect(events)]
    flags: u32,
    #[effect(events)]
    graph: u32,
}

type ScrollLog = Arc<Mutex<Vec<(NodeId, f32)>>>;
type PendingFrame = Arc<Mutex<Option<Vec<u8>>>>;

struct DynamicSceneApp {
    pending: PendingFrame,
    buf: Vec<u8>,
    scrolled: ScrollLog,
}

impl DynamicSceneApp {
    fn new(initial: Vec<u8>) -> (Self, ScrollLog, PendingFrame) {
        let scrolled = Arc::new(Mutex::new(Vec::new()));
        let pending = Arc::new(Mutex::new(Some(initial)));
        (
            Self {
                pending: Arc::clone(&pending),
                buf: Vec::new(),
                scrolled: Arc::clone(&scrolled),
            },
            scrolled,
            pending,
        )
    }
}

impl RuntimeApp for DynamicSceneApp {
    fn poll_async_work(&mut self) -> bool {
        self.pending.lock().expect("pending lock").is_some()
    }

    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        match self.pending.lock().expect("pending lock").take() {
            Some(frame) => {
                self.buf = frame;
                AppFrame::Wire(&self.buf)
            }
            None => AppFrame::Clean,
        }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut g = self.scrolled.lock().expect("scroll log");
        for ev in events.iter() {
            if ev.scroll_event() == Some(ScrollEvent::Scroll) {
                g.push((ev.node(), ev.y()));
            }
        }
        false
    }
}

fn encode_store(store: &NodeStore, changes: &ChangeSet) -> Vec<u8> {
    let mut out = Vec::new();
    WireEncoder::default().encode(store, changes, &mut out);
    out
}

fn push_touch(
    batch: &mut EventBatchBuf,
    ts_us: u64,
    event: InteractionEvent,
    id: u32,
    x: f32,
    y: f32,
) {
    batch.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(ts_us),
        event,
        x,
        y,
        pointer_id: id,
        buttons: u16::from(matches!(
            event,
            InteractionEvent::PointerDown | InteractionEvent::PointerMove
        )),
        pointer_type: NV_POINTER_TYPE_TOUCH,
        flags: EventFlags::default(),
    });
}

fn build_scroll_tree(gesture_on_outer: bool, gesture_on_inner: bool) -> (NodeStore, Vec<u8>, NodeId, NodeId, NodeId) {
    register_core_tables();
    let _ = TestGestureRow::slot();
    let mut store = NodeStore::new();
    let mut ch = ChangeSet::default();
    let (outer, list, item) = {
        let mut tx = store.tx();
        let outer = tx.create();
        let list = tx.create();
        let item = tx.create();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(400.0))
            .height(Length::points(300.0));
        tx.edit::<Layout>(outer)
            .width(Length::points(400.0))
            .height(Length::points(300.0));
        if gesture_on_outer {
            tx.edit::<TestGestureRow>(outer).flags(1);
        }
        tx.edit::<Layout>(list)
            .width(Length::points(400.0))
            .height(Length::points(300.0))
            .flex_direction(FlexDirection::Column);
        tx.edit::<Scroll>(list)
            .axes(ScrollAxes::Vertical)
            .listeners(EventSet::default().with(ScrollEvent::Scroll));
        tx.edit::<Layout>(item)
            .width(Length::points(400.0))
            .height(Length::points(2_000.0))
            .flex_shrink(0.0);
        tx.edit::<Interaction>(item).listeners(
            EventSet::default()
                .with(InteractionEvent::PointerDown)
                .with(InteractionEvent::PointerMove)
                .with(InteractionEvent::PointerUp)
                .with(InteractionEvent::PointerCancel),
        );
        if gesture_on_inner {
            tx.edit::<TestGestureRow>(item).flags(1);
        }
        tx.set_children(list, &[item]);
        tx.set_children(outer, &[list]);
        tx.set_children(NodeId::ROOT, &[outer]);
        tx.commit_into(&mut ch);
        (outer, list, item)
    };
    let wire = encode_store(&store, &ch);
    (store, wire, outer, list, item)
}

fn make_rt(wire: Vec<u8>) -> (SurfaceRuntime, ScrollLog, PendingFrame) {
    let (app, scrolled, pending) = DynamicSceneApp::new(wire);
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .app(Box::new(app))
        .build();
    let _ = rt.tick(0.0).expect("initial layout");
    scrolled.lock().expect("clear initial scroll").clear();
    (rt, scrolled, pending)
}

#[test]
fn outer_gesture_ancestor_does_not_cancel_inner_scroll_on_touch_move() {
    let (_store, wire, _outer, list, _item) = build_scroll_tree(true, false);
    let (mut rt, scrolled, _) = make_rt(wire);

    let mut b = EventBatchBuf::new();
    push_touch(&mut b, 1_000, InteractionEvent::PointerDown, 1, 100.0, 200.0);
    let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("down");

    b.clear();
    push_touch(&mut b, 16_000, InteractionEvent::PointerMove, 1, 100.0, 120.0);
    let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("move");

    let events = scrolled.lock().expect("scroll log");
    assert!(
        events.iter().any(|&(id, y)| id == list && y > 0.0),
        "outer nv.gesture ancestor must NOT cancel inner ScrollView on touch move; events={events:?}"
    );
}

#[test]
fn a_quick_swipe_over_a_gesture_row_scrolls_only_past_slop() {
    let (_store, wire, _outer, list, _item) = build_scroll_tree(false, true);
    let (mut rt, scrolled, _) = make_rt(wire);
    let slop = NvGestureSettings::DEFAULT.touch_slop_dp;

    let mut b = EventBatchBuf::new();
    push_touch(&mut b, 1_000, InteractionEvent::PointerDown, 1, 100.0, 200.0);
    let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("down");

    // NaN move must not trigger arbitration or poison contact.
    b.clear();
    push_touch(&mut b, 8_000, InteractionEvent::PointerMove, 1, f32::NAN, 100.0);
    let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("nan move");

    // Exact slop distance (`<= slop * slop`) does not trigger yet.
    b.clear();
    push_touch(&mut b, 12_000, InteractionEvent::PointerMove, 1, 100.0, 200.0 - slop);
    let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("at slop");

    assert!(scrolled.lock().expect("scroll log").is_empty());
    // The presence of an unfired gesture does not claim a single finger.
    b.clear();
    push_touch(&mut b, 24_000, InteractionEvent::PointerMove, 1, 100.0, 120.0);
    let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("past slop");

    let events = scrolled.lock().expect("scroll log");
    assert_eq!(&*events, &[(list, 80.0 - slop)]);
}

#[test]
fn a_pending_swipe_obeys_live_touch_action_through_the_scroller_only() {
    for (action, on_list, on_outer, allowed) in [
        (TouchAction::NONE, false, false, false),
        (TouchAction::PAN_X, false, false, false),
        (TouchAction::PAN_X, true, false, false),
        (TouchAction::PAN_Y, false, false, true),
        (TouchAction::MANIPULATION, false, false, true),
        (TouchAction::NONE, false, true, true),
    ] {
        let (mut store, wire, outer, list, item) = build_scroll_tree(false, true);
        let (mut rt, scrolled, pending) = make_rt(wire);
        let mut b = EventBatchBuf::new();
        push_touch(&mut b, 1_000, InteractionEvent::PointerDown, 1, 100.0, 200.0);
        rt.dispatch_events_with_outcome(b.as_validated()).expect("down");
        let target = if on_list { list } else if on_outer { outer } else { item };
        let mut ch = ChangeSet::default();
        let mut tx = store.tx();
        tx.edit::<Interaction>(target).touch_action(action);
        tx.commit_into(&mut ch);
        *pending.lock().expect("queue action") = Some(encode_store(&store, &ch));
        rt.tick(0.0).expect("commit before slop");
        scrolled.lock().expect("clear").clear();
        b.clear();
        push_touch(&mut b, 16_000, InteractionEvent::PointerMove, 1, 102.0, 120.0);
        rt.dispatch_events_with_outcome(b.as_validated()).expect("swipe");
        let events = scrolled.lock().expect("scroll log");
        assert_eq!(
            events.iter().any(|&(id, y)| id == list && y > 0.0),
            allowed,
            "{action:?} on {target:?}, events={events:?}"
        );
    }
}

#[test]
fn multi_touch_and_trackpad_magnify_rotate_cancel_pending_scroll() {
    // 1. Multi-touch on outer gesture cancels inner scroll immediately.
    let (_store, wire, _outer, list, _item) = build_scroll_tree(true, false);
    let (mut rt, scrolled, _) = make_rt(wire);

    let mut b = EventBatchBuf::new();
    push_touch(&mut b, 1_000, InteractionEvent::PointerDown, 1, 100.0, 200.0);
    push_touch(&mut b, 2_000, InteractionEvent::PointerDown, 2, 160.0, 200.0);
    let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("multi down");
    b.clear();
    push_touch(&mut b, 16_000, InteractionEvent::PointerMove, 1, 100.0, 110.0);
    let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("multi move");
    assert!(
        !scrolled.lock().expect("log").iter().any(|&(id, y)| id == list && y > 0.0),
        "multi-touch on gesture target must cancel scroll drag"
    );

    // 2. Trackpad Magnify/Rotate over gesture node cancels pending scroll.
    let (_store2, wire2, _outer2, list2, _item2) = build_scroll_tree(true, false);
    let (mut rt2, scrolled2, _) = make_rt(wire2);
    b.clear();
    push_touch(&mut b, 1_000, InteractionEvent::PointerDown, 1, 100.0, 200.0);
    let _ = rt2.dispatch_events_with_outcome(b.as_validated()).expect("down2");
    b.clear();
    b.push_magnify_raw(RawTrackpadInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(10_000),
        x: 100.0,
        y: 200.0,
        delta: 1.25,
        phase: NvTrackpadPhase::Began,
        flags: EventFlags::default(),
    });
    b.push_rotate_raw(RawTrackpadInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(12_000),
        x: 100.0,
        y: 200.0,
        delta: 0.2,
        phase: NvTrackpadPhase::Changed,
        flags: EventFlags::default(),
    });
    let _ = rt2.dispatch_events_with_outcome(b.as_validated()).expect("trackpad");
    b.clear();
    push_touch(&mut b, 24_000, InteractionEvent::PointerMove, 1, 100.0, 110.0);
    let _ = rt2.dispatch_events_with_outcome(b.as_validated()).expect("move2");
    assert!(
        !scrolled2.lock().expect("log2").iter().any(|&(id, y)| id == list2 && y > 0.0),
        "trackpad Magnify/Rotate over gesture node must cancel pending scroll"
    );
}

#[test]
fn unmounted_gesture_node_is_pruned_before_multi_touch_arbitration() {
    // Part A: Dead `gesture_node` (`!store.is_live`) is pruned before `active_count()`.
    // Mouse presses on `item` (with nv.gesture), `item` is unmounted and replaced by a plain
    // child while `outer` carries nv.gesture. A primary Touch drag inside `list` must NOT see
    // the dead Mouse contact as a second active contact (`active_count >= 2`).
    let (mut store, wire, outer, list, item) = build_scroll_tree(false, true);
    let (mut rt, scrolled, pending) = make_rt(wire);

    let mut b = EventBatchBuf::new();
    b.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(1_000),
        event: InteractionEvent::PointerDown,
        x: 100.0,
        y: 200.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::default(),
    });
    let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("mouse down");

    let mut ch = ChangeSet::default();
    let new_item = {
        let mut tx = store.tx();
        let new_item = tx.create();
        tx.edit::<Layout>(new_item)
            .width(Length::points(400.0))
            .height(Length::points(2_000.0))
            .flex_shrink(0.0);
        tx.edit::<TestGestureRow>(outer).flags(1);
        tx.set_children(list, &[new_item]);
        tx.remove(item);
        tx.commit_into(&mut ch);
        new_item
    };
    *pending.lock().expect("queue unmount") = Some(encode_store(&store, &ch));
    let _ = rt.tick(0.0).expect("layout after unmount");
    scrolled.lock().expect("clear").clear();

    b.clear();
    push_touch(&mut b, 10_000, InteractionEvent::PointerDown, 2, 100.0, 200.0);
    let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("touch down");
    b.clear();
    push_touch(&mut b, 24_000, InteractionEvent::PointerMove, 2, 100.0, 120.0);
    let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("touch move");

    assert!(
        scrolled.lock().expect("log").iter().any(|&(id, y)| id == list && y > 0.0),
        "dead gesture_node contact must be pruned and not trigger phantom multi-touch cancel"
    );

    // Part B: Detached `nv.gesture` row (`!store.has_slot`) on a live node is also pruned!
    b.clear();
    push_touch(&mut b, 30_000, InteractionEvent::PointerUp, 2, 100.0, 120.0);
    let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("touch up");

    let mut ch2 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.detach::<TestGestureRow>(outer);
        tx.edit::<TestGestureRow>(new_item).flags(1);
        tx.commit_into(&mut ch2);
    }
    *pending.lock().expect("queue attach") = Some(encode_store(&store, &ch2));
    let _ = rt.tick(0.0).expect("layout attach");

    b.clear();
    push_touch(&mut b, 40_000, InteractionEvent::PointerDown, 3, 100.0, 200.0);
    let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("touch3 down");

    let mut ch3 = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.detach::<TestGestureRow>(new_item);
        tx.commit_into(&mut ch3);
    }
    *pending.lock().expect("queue detach") = Some(encode_store(&store, &ch3));
    let _ = rt.tick(0.0).expect("layout detach");
    scrolled.lock().expect("clear 2").clear();

    b.clear();
    push_touch(&mut b, 54_000, InteractionEvent::PointerMove, 3, 100.0, 120.0);
    let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("touch3 move");
    assert!(
        scrolled.lock().expect("log 2").iter().any(|&(id, y)| id == list && y > 0.0),
        "detached nv.gesture row must prune contact and allow inner scroll"
    );
}

#[test]
fn mouse_chorded_buttons_preserve_origin_and_active_gesture_dispatch_is_zero_alloc() {
    let (_store, wire, _outer, _list, _item) = build_scroll_tree(false, true);
    let (mut rt, _, _) = make_rt(wire);

    let mut down_primary = EventBatchBuf::new();
    down_primary.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(1_000),
        event: InteractionEvent::PointerDown,
        x: 50.0,
        y: 50.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::default(),
    });
    let mut down_secondary = EventBatchBuf::new();
    down_secondary.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(2_000),
        event: InteractionEvent::PointerDown,
        x: 200.0,
        y: 200.0,
        pointer_id: 1,
        buttons: 3,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::default(),
    });
    let mut up_secondary = EventBatchBuf::new();
    up_secondary.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(3_000),
        event: InteractionEvent::PointerUp,
        x: 200.0,
        y: 200.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::default(),
    });
    let mut move_primary = EventBatchBuf::new();
    move_primary.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(4_000),
        event: InteractionEvent::PointerMove,
        x: 80.0,
        y: 50.0,
        pointer_id: 1,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::default(),
    });
    let mut up_primary = EventBatchBuf::new();
    up_primary.push_pointer_raw(RawPointerInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(5_000),
        event: InteractionEvent::PointerUp,
        x: 80.0,
        y: 50.0,
        pointer_id: 1,
        buttons: 0,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::default(),
    });

    // Warm buffers once.
    for b in [&down_primary, &down_secondary, &up_secondary, &move_primary, &up_primary] {
        let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("warm");
    }

    let (_, probe) = count_allocs(|| {
        let b = Box::new(99u64);
        std::hint::black_box(&*b);
    });
    assert!(probe >= 1);

    // Steady-state dispatch with ACTIVE nv.gesture rows must allocate 0 bytes.
    let (_, allocs) = count_allocs(|| {
        for b in [&down_primary, &down_secondary, &up_secondary, &move_primary, &up_primary] {
            let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("hot");
        }
    });
    assert_eq!(allocs, 0, "DefaultGestureEngine with active nv.gesture rows must allocate 0 bytes");
}

#[test]
fn register_default_gesture_engine_overrides_builder_default_and_clears_cleanly() {
    static FACTORY_HITS: AtomicUsize = AtomicUsize::new(0);
    struct FactoryEngine;
    impl GestureEngine for FactoryEngine {
        fn set_settings(&mut self, _: NvGestureSettings) {}
        fn on_pointer(&mut self, _: &mut GestureEngineCx<'_>, _: &PointerSample, _: &mut EventBatchBuf) {
            FACTORY_HITS.fetch_add(1, Ordering::Relaxed);
        }
        fn on_trackpad(&mut self, _: &mut GestureEngineCx<'_>, _: &TrackpadSample, _: &mut EventBatchBuf) {}
        fn tick(&mut self, _: &mut GestureEngineCx<'_>, _: u64, _: &mut EventBatchBuf) {}
        fn demand(&self, _: u64) -> TickDemand { TickDemand::Idle }
        fn on_core_takeover(&mut self, _: PointerKey, _: Option<CoreRecognizer>) {}
        fn reset(&mut self) {}
    }

    struct ResetGuard;
    impl Drop for ResetGuard {
        fn drop(&mut self) {
            clear_default_gesture_engine();
        }
    }
    let _guard = ResetGuard;
    FACTORY_HITS.store(0, Ordering::Relaxed);
    register_default_gesture_engine(|| Box::new(FactoryEngine));

    let (_store, wire, _, _, _) = build_scroll_tree(false, false);
    let (mut rt, _, _) = make_rt(wire);
    let mut b = EventBatchBuf::new();
    push_touch(&mut b, 1_000, InteractionEvent::PointerDown, 1, 50.0, 50.0);
    let _ = rt.dispatch_events_with_outcome(b.as_validated()).expect("down");
    assert_eq!(FACTORY_HITS.load(Ordering::Relaxed), 1);

    clear_default_gesture_engine();
    let (_store2, wire2, _, _, _) = build_scroll_tree(false, false);
    let (mut rt2, _, _) = make_rt(wire2);
    let _ = rt2.dispatch_events_with_outcome(b.as_validated()).expect("down after clear");
    assert_eq!(FACTORY_HITS.load(Ordering::Relaxed), 1, "clear must restore DefaultGestureEngine");
}
