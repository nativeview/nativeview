//! Rank 5 P5b through `SurfaceRuntime::dispatch_events_with_outcome` (the C-ABI
//! `rt_dispatch_events_ex` path) and `tick_ex`: a touch scroll drag reports
//! `NV_POINTER_OUTCOME_CONSUMED`, the app sees `pointercancel` then `Scroll` events (never a
//! `Press`), a long press runs on the tick clock (`AfterMs` demand, `ContextMenu` from `tick_ex`,
//! `Idle` without a pending gesture), and gesture settings reach the arena.

use std::sync::{Arc, Mutex};

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{
    DurationMs, EventBatchBuf, EventFlags, EventSet, FrameId, InteractionEvent, ScrollEvent, SurfaceId, TimestampUs,
    ValidatedEvents, NV_POINTER_TYPE_TOUCH,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::tracker::{PointerCaptureRequest, PointerKey, PointerType};
use nativeview_engine::Viewport;
use nativeview_layout::PointerOutcomeFlags as O;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{register_core_tables, FlexDirection, Interaction, Layout, Scroll, ScrollAxes};
use nv_runtime::{AppFrame, InputDispatchOutcome, RuntimeApp, RuntimeBuilder, SurfaceRuntime};

/// `Some(kind)` for interaction events, `None` for a `Scroll` (`y` offset in the second field).
type Log = Arc<Mutex<Vec<(Option<InteractionEvent>, NodeId, f32)>>>;

const LIST: NodeId = NodeId::new(2, 0);
const ITEM: NodeId = NodeId::new(3, 0);

struct App {
    frame: Option<Vec<u8>>,
    buf: Vec<u8>,
    log: Log,
    claim_on: Option<InteractionEvent>,
    remove_on_move: Option<Vec<u8>>,
    claim: Option<PointerCaptureRequest>,
}

fn keyframe(remove_on_move: bool) -> (Vec<u8>, Option<Vec<u8>>) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let listens = [
        InteractionEvent::PointerDown,
        InteractionEvent::PointerMove,
        InteractionEvent::PointerUp,
        InteractionEvent::PointerCancel,
        InteractionEvent::LostPointerCapture,
        InteractionEvent::Press,
        InteractionEvent::ContextMenu,
    ]
    .into_iter()
    .fold(EventSet::default(), EventSet::with);
    // ROOT ── LIST (400×300 vertical scroll) ── ITEM (400×2000).
    let _ = tx.create_at(LIST);
    let _ = tx.create_at(ITEM);
    tx.edit::<Layout>(NodeId::ROOT).width(Length::points(400.0)).height(Length::points(300.0));
    tx.edit::<Layout>(LIST).width(Length::points(400.0)).height(Length::points(300.0)).flex_direction(FlexDirection::Column);
    tx.edit::<Scroll>(LIST).axes(ScrollAxes::Vertical).listeners(EventSet::default().with(ScrollEvent::Scroll));
    tx.edit::<Layout>(ITEM).width(Length::points(400.0)).height(Length::points(2_000.0)).flex_shrink(0.0);
    tx.edit::<Interaction>(ITEM).listeners(listens);
    tx.set_children(LIST, &[ITEM]);
    tx.set_children(NodeId::ROOT, &[LIST]);
    tx.commit_into(&mut changes);
    let mut out = Vec::new();
    let mut encoder = WireEncoder::default();
    encoder.encode(&store, &changes, &mut out);
    let removal = remove_on_move.then(|| {
        let mut tx = store.tx();
        tx.remove(ITEM);
        tx.commit_into(&mut changes);
        let mut delta = Vec::new();
        encoder.encode(&store, &changes, &mut delta);
        delta
    });
    (out, removal)
}

impl RuntimeApp for App {
    fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
        match self.frame.take() {
            Some(frame) => {
                self.buf = frame;
                AppFrame::Wire(&self.buf)
            }
            None => AppFrame::Clean,
        }
    }

    fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let mut log = self.log.lock().expect("log");
        for ev in events.iter().filter(|ev| !ev.is_viewport()) {
            assert!(!ev.is_raw_pointer(), "the app never sees a raw sample");
            if self.claim_on.is_some() && self.claim_on == ev.interaction() {
                self.claim = Some(PointerCaptureRequest {
                    key: PointerKey::new(PointerType::Touch, ev.pointer_id()),
                    node: ev.node(),
                    capture: true,
                    after_down: ev.interaction() != Some(InteractionEvent::PointerDown),
                });
            }
            if ev.interaction() == Some(InteractionEvent::PointerMove)
                && let Some(delta) = self.remove_on_move.take()
            {
                self.frame = Some(delta);
            }
            match ev.interaction() {
                Some(kind) => log.push((Some(kind), ev.node(), 0.0)),
                None => log.push((None, ev.node(), ev.y())),
            }
        }
        self.frame.is_some()
    }

    fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        if let Some(claim) = self.claim.take() {
            sink(claim);
        }
    }
}

fn runtime(claim_on: Option<InteractionEvent>) -> (SurfaceRuntime, Log) {
    runtime_with_removal(claim_on, false)
}

fn runtime_with_removal(claim_on: Option<InteractionEvent>, remove_on_move: bool) -> (SurfaceRuntime, Log) {
    register_core_tables();
    let log: Log = Arc::default();
    let (frame, remove_on_move) = keyframe(remove_on_move);
    let app = App { frame: Some(frame), buf: Vec::new(), log: Arc::clone(&log), claim_on, remove_on_move, claim: None };
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .app(Box::new(app))
        .build();
    let _ = rt.tick(0.0).expect("layout tick");
    // Drain the initial scroll-snapshot event emitted when LIST subscribes to ScrollEvent::Scroll.
    log.lock().expect("log").clear();
    (rt, log)
}

fn touch(rt: &mut SurfaceRuntime, kind: InteractionEvent, ms: u64, y: f32) -> InputDispatchOutcome {
    let mut buf = EventBatchBuf::new();
    buf.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(ms * 1_000), event: kind, x: 100.0, y, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    rt.dispatch_events_with_outcome(buf.as_validated()).expect("dispatch")
}

fn drain(log: &Log) -> Vec<(Option<InteractionEvent>, NodeId, f32)> {
    std::mem::take(&mut *log.lock().expect("log"))
}

#[test]
fn touch_drag_scrolls_through_the_runtime_and_reports_consumed() {
    let (mut rt, log) = runtime(None);
    let o = touch(&mut rt, InteractionEvent::PointerDown, 0, 200.0);
    assert!(o.pointer.contains(O::TARGETED) && !o.pointer.contains(O::CONSUMED));
    assert!(o.gesture_pending, "ITEM listens for ContextMenu: the long press needs a frame to arm");
    let o = touch(&mut rt, InteractionEvent::PointerMove, 16, 150.0);
    assert!(o.pointer.contains(O::CONSUMED) && o.scene_dirty, "{o:?}");
    let o = touch(&mut rt, InteractionEvent::PointerMove, 32, 100.0);
    assert!(o.pointer.contains(O::CONSUMED));
    let o = touch(&mut rt, InteractionEvent::PointerUp, 48, 100.0);
    assert!(o.pointer.contains(O::CONSUMED));
    let log = drain(&log);
    let kinds: Vec<_> = log.iter().map(|e| (e.0, e.1)).collect();
    assert_eq!(
        kinds,
        [
            (Some(InteractionEvent::PointerDown), ITEM),
            (Some(InteractionEvent::PointerCancel), ITEM),
            (Some(InteractionEvent::LostPointerCapture), ITEM),
            (None, LIST),
            (None, LIST),
        ]
    );
    assert_eq!(log[3].2, 42.0, "50 px past the 8 px slop");
    assert_eq!(log[4].2, 92.0);
}

#[test]
fn an_app_claim_beats_scrolling_on_the_very_next_sample_in_the_batch() {
    use InteractionEvent::{LostPointerCapture, PointerDown, PointerMove, PointerUp};
    let (mut rt, log) = runtime(Some(InteractionEvent::PointerDown));
    let mut batch = EventBatchBuf::new();
    for (event, ms, y) in [(PointerDown, 0, 200.0), (PointerMove, 16, 70.0), (PointerUp, 32, 70.0)] {
        batch.push_pointer_raw(nativeview_abi::RawPointerInput {
            surface: SurfaceId::ROOT, timestamp: TimestampUs(ms * 1_000), event, x: 100.0, y,
            pointer_id: 1, buttons: u16::from(event != PointerUp), pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY,
        });
    }
    let outcome = rt.dispatch_events_with_outcome(batch.as_validated()).expect("drag");
    let kinds: Vec<_> = drain(&log).into_iter().map(|e| (e.0, e.1)).collect();
    assert_eq!(kinds, [PointerDown, PointerMove, PointerUp, LostPointerCapture].map(|event| (Some(event), ITEM)));
    assert!(outcome.pointer.contains(O::CLAIMED) && !outcome.pointer.contains(O::CONSUMED));
}

#[test]
fn long_press_runs_on_the_tick_clock() {
    let (mut rt, log) = runtime(None);
    rt.set_gesture_settings(Some(NvGestureSettings { long_press_ms: DurationMs(400), ..NvGestureSettings::default() }))
        .expect("settings");
    assert_eq!(rt.tick_ex(0.016, 10_000).expect("tick").demand, TickDemand::Idle, "idle: no frames");
    let o = touch(&mut rt, InteractionEvent::PointerDown, 7, 200.0);
    assert!(o.gesture_pending, "the host must tick to arm the long press");
    assert_eq!(rt.tick_ex(0.016, 10_016).expect("tick").demand, TickDemand::AfterMs(400));
    assert_eq!(rt.tick_ex(0.016, 10_200).expect("tick").demand, TickDemand::AfterMs(216));
    let _ = drain(&log);
    let t = rt.tick_ex(0.016, 10_416).expect("tick");
    assert_eq!(t.demand, TickDemand::Idle);
    let kinds: Vec<_> = drain(&log).iter().map(|e| (e.0, e.1)).collect();
    assert_eq!(
        kinds,
        [
            (Some(InteractionEvent::PointerCancel), ITEM),
            (Some(InteractionEvent::LostPointerCapture), ITEM),
            (Some(InteractionEvent::ContextMenu), ITEM),
        ]
    );
    let o = touch(&mut rt, InteractionEvent::PointerUp, 900, 200.0);
    assert!(o.pointer.contains(O::CONSUMED));
    assert!(drain(&log).is_empty(), "no Press after the context menu");
}

#[test]
fn a_quick_tap_still_presses_and_disarms_the_long_press() {
    let (mut rt, log) = runtime(None);
    touch(&mut rt, InteractionEvent::PointerDown, 0, 200.0);
    let _ = rt.tick_ex(0.016, 100).expect("tick");
    touch(&mut rt, InteractionEvent::PointerUp, 80, 202.0);
    assert_eq!(rt.tick_ex(0.016, 116).expect("tick").demand, TickDemand::Idle);
    let kinds: Vec<_> = drain(&log).iter().filter_map(|e| e.0).collect();
    assert_eq!(kinds, [InteractionEvent::PointerDown, InteractionEvent::PointerUp, InteractionEvent::LostPointerCapture, InteractionEvent::Press]);
}

#[test]
fn a_drag_claim_on_a_small_move_keeps_the_finger_past_the_menu_deadline() {
    use InteractionEvent::{LostPointerCapture, PointerDown, PointerMove, PointerUp};
    let (mut rt, log) = runtime(Some(PointerMove));
    touch(&mut rt, PointerDown, 0, 200.);
    rt.tick_ex(0.016, 100).expect("arm the menu");
    touch(&mut rt, PointerMove, 320, 201.);
    rt.tick_ex(0.016, 700).expect("past the menu deadline");
    touch(&mut rt, PointerUp, 700, 100.);
    let events: Vec<_> = drain(&log).into_iter().filter_map(|e| e.0).collect();
    assert_eq!(events, [PointerDown, PointerMove, PointerUp, LostPointerCapture]);
}

#[test]
fn the_surface_hears_capture_loss_after_a_drag_cleared_the_active_chain() {
    use InteractionEvent::{LostPointerCapture, PointerDown, PointerMove, PointerUp};
    let (mut rt, log) = runtime_with_removal(Some(PointerDown), true);
    touch(&mut rt, PointerDown, 0, 200.);
    let moved = touch(&mut rt, PointerMove, 16, 150.);
    assert!(moved.pointer.contains(O::CLAIMED));
    rt.tick_ex(0.016, 32).expect("unmount the captured item");
    let _ = drain(&log);
    touch(&mut rt, PointerMove, 48, 400.);
    touch(&mut rt, PointerUp, 64, 400.);
    let events: Vec<_> = drain(&log).into_iter().filter_map(|(k, node, _)| k.map(|kind| (kind, node))).collect();
    assert_eq!(events, [(LostPointerCapture, NodeId::ROOT)]);
}
