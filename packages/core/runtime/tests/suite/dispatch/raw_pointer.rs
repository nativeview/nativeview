//! Rank 5 P5a through `SurfaceRuntime::dispatch_events_with_outcome` (the C-ABI
//! `rt_dispatch_events_ex` path): untargeted `RAW_POINTER` samples resolve against the laid-out
//! scene (stage 0), the app sees W3C-targeted events with `isPrimary`, app capture requests become
//! pending captures (stage 5), `NvGestureSettings::max_pointers` bounds the `PointerTable`, and
//! steady-state raw moves allocate nothing.

use std::sync::{Arc, Mutex};

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, FrameId, InteractionEvent, NvPointerExt, SurfaceId,
    TimestampUs, ValidatedEvents, NV_POINTER_ID_ALL, NV_POINTER_TYPE_MOUSE, NV_POINTER_TYPE_TOUCH,
};
use nativeview_engine::tracker::{PointerCaptureRequest, PointerKey, PointerType};
use nativeview_engine::Viewport;
use nativeview_layout::PointerOutcomeFlags;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    register_core_tables, FlexDirection, Interaction, Layout, PointerCaptureMode,
};
use nativeview_test_support::count_allocs;
use nv_runtime::{AppFrame, RuntimeApp, RuntimeBuilder, SurfaceRuntime};


/// `(kind, node, pointer_id, primary, captured, pressure)`.
type Row = (InteractionEvent, NodeId, u32, bool, bool, Option<f32>);
type Log = Arc<Mutex<Vec<Row>>>;

const TRACK: NodeId = NodeId::new(2, 0);
const THUMB: NodeId = NodeId::new(3, 0);
const PLAIN: NodeId = NodeId::new(4, 0);

struct App {
    frame: Option<Vec<u8>>,
    buf: Vec<u8>,
    log: Log,
    /// Requested once, on the first `PointerDown` delivered to `PLAIN`.
    capture_on_plain_down: bool,
    /// When true, `KeyDown` returns `dirty = true` with a consumed `KeyOutcome`.
    consume_keys: bool,
    requests: Vec<PointerCaptureRequest>,
}

fn keyframe() -> Vec<u8> {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let all = EventSet::one(InteractionEvent::PointerDown)
        .with(InteractionEvent::PointerMove)
        .with(InteractionEvent::PointerUp)
        .with(InteractionEvent::PointerCancel)
        .with(InteractionEvent::GotPointerCapture)
        .with(InteractionEvent::LostPointerCapture);
    // ROOT column: TRACK (0,0 200x40, thumb 20x20 inside), PLAIN (0,40 200x40).
    for (id, w, h) in [(TRACK, 200.0, 40.0), (THUMB, 20.0, 20.0), (PLAIN, 200.0, 40.0)] {
        let _ = tx.create_at(id);
        tx.edit::<Layout>(id).width(Length::points(w)).height(Length::points(h));
    }
    tx.edit::<Interaction>(TRACK).listeners(all).capture_mode(PointerCaptureMode::OnPrimaryDown);
    tx.edit::<Interaction>(PLAIN).listeners(all.with(InteractionEvent::ContextMenu));
    tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);
    tx.set_children(TRACK, &[THUMB]);
    tx.set_children(NodeId::ROOT, &[TRACK, PLAIN]);
    tx.commit_into(&mut changes);
    let mut out = Vec::new();
    WireEncoder::default().encode(&store, &changes, &mut out);
    out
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
        for ev in events.iter() {
            let Some(kind) = ev.interaction() else { continue };
            assert!(!ev.is_raw_pointer(), "the app never sees a raw sample");
            log.push((
                kind,
                ev.node(),
                ev.pointer_id(),
                ev.is_primary(),
                ev.flags().contains(EventFlags::CAPTURE),
                ev.pointer_ext().map(|x| x.pressure),
            ));
            if self.capture_on_plain_down && kind == InteractionEvent::PointerDown && ev.node() == PLAIN {
                self.capture_on_plain_down = false;
                let key = PointerKey::new(PointerType::Mouse, ev.pointer_id());
                self.requests.push(PointerCaptureRequest { key, node: PLAIN, capture: true, after_down: false });
            }
        }
        self.consume_keys && events.iter().any(|ev| ev.interaction() == Some(InteractionEvent::KeyDown))
    }

    fn drain_pointer_capture_requests(&mut self, sink: &mut dyn FnMut(PointerCaptureRequest)) {
        for r in self.requests.drain(..) {
            sink(r);
        }
    }
}

fn runtime_with(capture_on_plain_down: bool, consume_keys: bool) -> (SurfaceRuntime, Log) {
    register_core_tables();
    let log: Log = Arc::default();
    let app = App {
        frame: Some(keyframe()),
        buf: Vec::new(),
        log: Arc::clone(&log),
        capture_on_plain_down,
        consume_keys,
        requests: Vec::new(),
    };
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .app(Box::new(app))
        .build();
    let _ = rt.tick(0.0).expect("layout tick");
    (rt, log)
}

fn runtime(capture_on_plain_down: bool) -> (SurfaceRuntime, Log) {
    runtime_with(capture_on_plain_down, false)
}

fn raw(
    rt: &mut SurfaceRuntime,
    kind: InteractionEvent,
    ty: u8,
    id: u32,
    x: f32,
    y: f32,
) -> PointerOutcomeFlags {
    let mut buf = EventBatchBuf::new();
    let buttons = u16::from(matches!(kind, InteractionEvent::PointerDown | InteractionEvent::PointerMove));
    buf.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(1), event: kind, x, y, pointer_id: id, buttons, pointer_type: ty, flags: EventFlags::EMPTY });
    rt.dispatch_events_with_outcome(buf.as_validated()).expect("dispatch").pointer
}

fn take(log: &Log) -> Vec<(InteractionEvent, NodeId, u32, bool, bool)> {
    log.lock().expect("log").drain(..).map(|r| (r.0, r.1, r.2, r.3, r.4)).collect()
}

use InteractionEvent::{
    GotPointerCapture as Got, LostPointerCapture as Lost, PointerCancel as Cancel, PointerDown as Down,
    PointerMove as Move, PointerUp as Up,
};

#[test]
fn declarative_capture_owner_receives_the_whole_drag_and_reports_claimed() {
    let (mut rt, log) = runtime(false);
    // Down on the listener-less thumb: TRACK owns `OnPrimaryDown` capture.
    let o = raw(&mut rt, Down, NV_POINTER_TYPE_MOUSE, 1, 10.0, 10.0);
    assert!(o.contains(PointerOutcomeFlags::TARGETED), "{o:?}");
    assert!(o.contains(PointerOutcomeFlags::CAPTURED), "{o:?}");
    assert!(o.contains(PointerOutcomeFlags::CLAIMED), "{o:?}");
    assert_eq!(take(&log), [(Down, TRACK, 1, true, true), (Got, TRACK, 1, true, false)]);

    // A move far over PLAIN still goes to the capture owner.
    let o = raw(&mut rt, Move, NV_POINTER_TYPE_MOUSE, 1, 50.0, 60.0);
    assert!(o.contains(PointerOutcomeFlags::CAPTURED), "{o:?}");
    assert_eq!(take(&log), [(Move, TRACK, 1, true, true)]);

    let _ = raw(&mut rt, Up, NV_POINTER_TYPE_MOUSE, 1, 50.0, 60.0);
    let rows = take(&log);
    assert_eq!(rows[..2], [(Up, TRACK, 1, true, true), (Lost, TRACK, 1, true, false)], "{rows:?}");

    // Released: hit testing again.
    let o = raw(&mut rt, Move, NV_POINTER_TYPE_MOUSE, 1, 50.0, 60.0);
    assert!(!o.contains(PointerOutcomeFlags::CAPTURED), "{o:?}");
    assert_eq!(take(&log), [(Move, PLAIN, 1, true, false)]);
}

#[test]
fn app_capture_request_is_applied_before_the_next_sample() {
    let (mut rt, log) = runtime(true);
    let _ = raw(&mut rt, Down, NV_POINTER_TYPE_MOUSE, 1, 50.0, 60.0);
    assert_eq!(take(&log), [(Down, PLAIN, 1, true, false)]);
    // Pending capture takes effect at the next sample: Got first, then the captured move.
    let o = raw(&mut rt, Move, NV_POINTER_TYPE_MOUSE, 1, 50.0, 10.0);
    assert!(o.contains(PointerOutcomeFlags::CAPTURED | PointerOutcomeFlags::CLAIMED), "{o:?}");
    assert_eq!(take(&log), [(Got, PLAIN, 1, true, false), (Move, PLAIN, 1, true, true)]);
}

#[test]
fn a_capture_requested_in_a_down_listener_routes_the_same_batchs_next_move() {
    let (mut rt, log) = runtime(true);
    let mut buf = EventBatchBuf::new();
    buf.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(1), event: Down, x: 50.0, y: 60.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    buf.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(2), event: Move, x: 50.0, y: 10.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    let o = rt.dispatch_events_with_outcome(buf.as_validated()).expect("dispatch").pointer;
    assert!(o.contains(PointerOutcomeFlags::CAPTURED | PointerOutcomeFlags::CLAIMED), "{o:?}");
    // W3C: the pending capture is processed before the pointer's next event, also within one
    // host batch (the move over TRACK goes to PLAIN).
    assert_eq!(take(&log), [(Down, PLAIN, 1, true, false), (Got, PLAIN, 1, true, false), (Move, PLAIN, 1, true, true)]);
}

#[test]
fn second_touch_is_not_primary_and_gesture_settings_bound_the_table() {
    let (mut rt, log) = runtime(false);
    let _ = raw(&mut rt, Down, NV_POINTER_TYPE_TOUCH, 7, 50.0, 60.0);
    let _ = raw(&mut rt, Down, NV_POINTER_TYPE_TOUCH, 8, 60.0, 60.0);
    let rows = take(&log);
    assert!(rows.contains(&(Down, PLAIN, 7, true, true)), "touch captures implicitly: {rows:?}");
    assert!(rows.contains(&(Down, PLAIN, 8, false, true)), "{rows:?}");
    let _ = raw(&mut rt, Cancel, NV_POINTER_TYPE_TOUCH, NV_POINTER_ID_ALL, 0.0, 0.0);
    let rows = take(&log);
    assert!(rows.contains(&(Cancel, PLAIN, 7, true, true)), "{rows:?}");
    assert!(rows.contains(&(Cancel, PLAIN, 8, false, true)), "{rows:?}");

    rt.set_gesture_settings(Some(NvGestureSettings { max_pointers: 1, ..NvGestureSettings::default() }))
        .expect("settings");
    assert_eq!(rt.gesture_settings().expect("settings").max_pointers, 1);
    assert!(!raw(&mut rt, Down, NV_POINTER_TYPE_TOUCH, 9, 50.0, 60.0).contains(PointerOutcomeFlags::REFUSED));
    let o = raw(&mut rt, Down, NV_POINTER_TYPE_TOUCH, 10, 60.0, 60.0);
    assert!(o.contains(PointerOutcomeFlags::REFUSED), "{o:?}");
    let refused: Vec<_> = take(&log).into_iter().filter(|r| r.2 == 10).collect();
    assert_eq!(refused, [(Cancel, PLAIN, 10, false, false)], "a refused contact only sees its cancel");
}

#[test]
fn extension_record_reaches_the_app_and_raw_moves_allocate_nothing() {
    let (mut rt, log) = runtime(false);
    let mut buf = EventBatchBuf::with_capacity(1, 64);
    let ext = NvPointerExt { pressure: 0.5, ..NvPointerExt::default() };
    buf.try_push_pointer_raw_ext(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(1), event: Down, x: 50.0, y: 60.0, pointer_id: 3, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY }, Some(ext), &[])
    .expect("ext sample");
    let _ = rt.dispatch_events_with_outcome(buf.as_validated()).expect("dispatch");
    assert_eq!(log.lock().expect("log").first().map(|r| r.5), Some(Some(0.5)));

    let mut moves = EventBatchBuf::with_capacity(1, 0);
    moves.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(2), event: Move, x: 55.0, y: 61.0, pointer_id: 3, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    for _ in 0..4 {
        let _ = rt.dispatch_events_with_outcome(moves.as_validated()).expect("warm");
    }
    log.lock().expect("log").reserve(64);
    let (_, allocs) = count_allocs(|| {
        for _ in 0..32 {
            let _ = rt.dispatch_events_with_outcome(moves.as_validated()).expect("move");
        }
    });
    assert_eq!(allocs, 0, "steady-state raw pointer moves through the runtime must not allocate");
}

/// One frame of 10 touches (5 captured by `TRACK`, 5 on `PLAIN`) down → move → up, an 11th
/// refused contact, and a cancel-all: every capture transition, overflow and cancel path.
fn ten_pointer_cycle() -> EventBatchBuf {
    let mut buf = EventBatchBuf::with_capacity(64, 0);
    let y = |id: u32| if id < 5 { 10.0 } else { 60.0 };
    let mut push = |kind, id: u32, x: f32, y: f32, buttons| {
        buf.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(1), event: kind, x, y, pointer_id: id, buttons, pointer_type: NV_POINTER_TYPE_TOUCH, flags: EventFlags::EMPTY });
    };
    for id in 0..10 {
        push(Down, id, 10.0 + id as f32, y(id), 1);
    }
    push(Down, 10, 150.0, 60.0, 1);
    for id in 0..10 {
        push(Move, id, 30.0 + id as f32, y(id) + 1.0, 1);
    }
    for id in 0..5 {
        push(Up, id, 30.0 + id as f32, y(id) + 1.0, 0);
    }
    push(Cancel, NV_POINTER_ID_ALL, 0.0, 0.0, 0);
    buf
}

#[test]
fn ten_pointer_down_move_up_cancel_overflow_and_capture_allocate_nothing() {
    let (mut rt, log) = runtime(false);
    let cycle = ten_pointer_cycle();
    let o = rt.dispatch_events_with_outcome(cycle.as_validated()).expect("cycle").pointer;
    assert!(o.contains(PointerOutcomeFlags::REFUSED), "the 11th contact is refused: {o:?}");
    let rows = take(&log);
    let count = |k: InteractionEvent| rows.iter().filter(|r| r.0 == k).count();
    assert_eq!((count(Down), count(Move), count(Up)), (10, 10, 5), "{rows:?}");
    assert_eq!(count(Got), 10, "touch is implicitly captured (TRACK by claim, PLAIN implicitly): {rows:?}");
    assert_eq!(count(Lost), 10, "up and cancel release every capture: {rows:?}");
    assert_eq!(count(InteractionEvent::Press), 1, "Press is primary-only");
    assert_eq!(count(Cancel), 6, "five live contacts and the refused one are cancelled: {rows:?}");
    assert_eq!(rows.iter().filter(|r| r.0 == Down && r.3).count(), 1, "only the first touch is primary");
    assert!(rows.iter().filter(|r| r.0 == Move && r.2 < 5).all(|r| r.1 == TRACK && r.4), "captured moves");

    for _ in 0..3 {
        let _ = rt.dispatch_events_with_outcome(cycle.as_validated()).expect("warm");
        log.lock().expect("log").clear();
    }
    log.lock().expect("log").reserve(512);
    let (_, allocs) = count_allocs(|| {
        for _ in 0..8 {
            let _ = rt.dispatch_events_with_outcome(cycle.as_validated()).expect("cycle");
            log.lock().expect("log").clear();
        }
    });
    assert_eq!(allocs, 0, "10-pointer capture / overflow / cancel cycles must not allocate");
}

#[test]
fn runtime_synthesizes_context_menu_for_unconsumed_menu_and_shift_f10_keys() {
    let (mut rt, log) = runtime(false);
    // Focus PLAIN by clicking it, then press Shift+F10 and ContextMenu.
    let _ = raw(&mut rt, Down, NV_POINTER_TYPE_MOUSE, 1, 50.0, 60.0);
    let _ = raw(&mut rt, Up, NV_POINTER_TYPE_MOUSE, 1, 50.0, 60.0);
    let _ = take(&log);

    let mut focus = EventBatchBuf::with_capacity(1, 0);
    focus.push_focus(SurfaceId::ROOT, PLAIN, TimestampUs(10));
    let _ = rt.dispatch_events_with_outcome(focus.as_validated()).expect("focus");
    let _ = take(&log);

    let mut keys = EventBatchBuf::with_capacity(2, 32);
    keys.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(20), key: "F10", code: "F10", flags: EventFlags::MOD_SHIFT, key_code: 0 });
    let out = rt.dispatch_events_with_outcome(keys.as_validated()).expect("shift+f10");
    assert!(out.disposition.is_consumed());
    let rows = take(&log);
    assert!(rows.iter().any(|r| r.0 == InteractionEvent::ContextMenu && r.1 == PLAIN), "expected ContextMenu on PLAIN: {rows:?}");

    keys.clear();
    keys.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(30), key: "ContextMenu", code: "ContextMenu", flags: EventFlags::EMPTY, key_code: 0 });
    let out2 = rt.dispatch_events_with_outcome(keys.as_validated()).expect("menu key");
    assert!(out2.disposition.is_consumed());
    let rows2 = take(&log);
    assert!(rows2.iter().any(|r| r.0 == InteractionEvent::ContextMenu && r.1 == PLAIN), "expected ContextMenu on PLAIN: {rows2:?}");

    // Consumed ContextMenu / Shift+F10 KeyDown must NOT synthesize ContextMenu.
    let (mut rt_consumed, log_consumed) = runtime_with(false, true);
    let mut focus2 = EventBatchBuf::with_capacity(1, 0);
    focus2.push_focus(SurfaceId::ROOT, PLAIN, TimestampUs(10));
    let _ = rt_consumed.dispatch_events_with_outcome(focus2.as_validated()).expect("focus");
    let _ = take(&log_consumed);
    for (k, fl) in [("ContextMenu", EventFlags::EMPTY), ("F10", EventFlags::MOD_SHIFT)] {
        keys.clear();
        keys.push_key_down(nativeview_abi::KeyEventInput { surface: SurfaceId::ROOT, node: NodeId::ROOT, timestamp: TimestampUs(40), key: k, code: k, flags: fl, key_code: 0 });
        let out_c = rt_consumed.dispatch_events_with_outcome(keys.as_validated()).expect("consumed key");
        assert!(out_c.disposition.is_consumed());
        let rows_c = take(&log_consumed);
        assert!(
            rows_c.iter().all(|r| r.0 != InteractionEvent::ContextMenu),
            "consumed {k} key must not synthesize ContextMenu: {rows_c:?}"
        );
    }
}
