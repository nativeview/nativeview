//! P1.7: `SurfaceRuntime::dispatch_events` (the C-ABI `rt_dispatch_events` path of Apple / Android
//! hosts) attaches capture-owner `TARGET_LOCAL_NORM`s against the laid-out scene once for every
//! NV-layout host; host-provided norms (Web DOM rects) pass through untouched.

use std::sync::{Arc, Mutex};

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, FrameId, InteractionEvent, SurfaceId, TimestampUs,
    ValidatedEvents, NV_POINTER_TYPE_MOUSE,
};
use nativeview_engine::Viewport;
use nv_runtime::{AppFrame, RuntimeApp, RuntimeBuilder};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{
    register_core_tables, FlexDirection, Interaction, Layout, PointerCaptureMode,
};

type Log = Arc<Mutex<Vec<(NodeId, Option<(f32, f32)>)>>>;

const SPACER: NodeId = NodeId::new(2, 0);
const TRACK: NodeId = NodeId::new(3, 0);
const THUMB: NodeId = NodeId::new(4, 0);
const PLAIN: NodeId = NodeId::new(5, 0);

struct TrackApp {
    frame: Option<Vec<u8>>,
    buf: Vec<u8>,
    log: Log,
}

fn keyframe() -> Vec<u8> {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    for (id, w, h) in [(SPACER, 200.0, 20.0), (TRACK, 200.0, 40.0), (THUMB, 20.0, 20.0), (PLAIN, 50.0, 10.0)] {
        let _ = tx.create_at(id);
        tx.edit::<Layout>(id).width(Length::points(w)).height(Length::points(h));
    }
    tx.edit::<Interaction>(TRACK)
        .listeners(EventSet::one(InteractionEvent::PointerDown).with(InteractionEvent::PointerMove))
        .capture_mode(PointerCaptureMode::OnPrimaryDown);
    tx.edit::<Interaction>(PLAIN).listeners(EventSet::one(InteractionEvent::PointerDown));
    tx.edit::<Layout>(NodeId::ROOT).flex_direction(FlexDirection::Column);
    tx.set_children(TRACK, &[THUMB]);
    tx.set_children(NodeId::ROOT, &[SPACER, TRACK, PLAIN]);
    tx.commit_into(&mut changes);
    let mut out = Vec::new();
    WireEncoder::default().encode(&store, &changes, &mut out);
    out
}

impl RuntimeApp for TrackApp {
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
            log.push((ev.node(), ev.target_norm_x().zip(ev.target_norm_y())));
        }
        false
    }
}

fn pointer(buf: &mut EventBatchBuf, node: NodeId, kind: InteractionEvent, x: f32, y: f32, flags: EventFlags) {
    buf.push_pointer(nativeview_abi::PointerEventInput { pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags, ..nativeview_abi::PointerEventInput::at(SurfaceId::ROOT, node, TimestampUs(1), kind, x, y) });
}

#[test]
fn runtime_dispatch_attaches_capture_owner_norms_from_the_laid_out_scene() {
    register_core_tables();
    let log: Log = Arc::default();
    let app = TrackApp { frame: Some(keyframe()), buf: Vec::new(), log: Arc::clone(&log) };
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .app(Box::new(app))
        .build();
    let _ = rt.tick(0.0).expect("layout tick");

    let mut buf = EventBatchBuf::new();
    // Press on the listener-less thumb child: owner = capturing TRACK (0,20 200x40).
    pointer(&mut buf, THUMB, InteractionEvent::PointerDown, 10.0, 30.0, EventFlags::EMPTY);
    // Captured move outside the track keeps the TRACK box.
    pointer(&mut buf, TRACK, InteractionEvent::PointerMove, 300.0, 100.0, EventFlags::CAPTURE);
    // Non-capturing target: relative to itself (PLAIN at 0,60 50x10).
    pointer(&mut buf, PLAIN, InteractionEvent::PointerDown, 25.0, 65.0, EventFlags::EMPTY);
    // A host-provided norm (Web DOM rect) is never overwritten.
    buf.push_pointer(nativeview_abi::PointerEventInput { surface: SurfaceId::ROOT, node: TRACK, timestamp: TimestampUs(1), event: InteractionEvent::PointerMove, x: 0.0, y: 0.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, primary: true, flags: EventFlags::CAPTURE, norm: Some((0.75, 0.25)) });
    // Non-positioned events are copied verbatim.
    pointer(&mut buf, TRACK, InteractionEvent::PointerEnter, 5.0, 25.0, EventFlags::NO_BUBBLE);
    let _ = rt.dispatch_events(buf.as_validated()).expect("dispatch");

    let log = log.lock().expect("log");
    let near = |a: Option<(f32, f32)>, b: (f32, f32)| {
        a.is_some_and(|a| (a.0 - b.0).abs() < 1e-4 && (a.1 - b.1).abs() < 1e-4)
    };
    assert_eq!(log.len(), 5, "{log:?}");
    assert!(near(log[0].1, (0.05, 0.25)), "{log:?}");
    assert!(near(log[1].1, (1.5, 2.0)), "{log:?}");
    assert!(near(log[2].1, (0.5, 0.5)), "{log:?}");
    assert!(near(log[3].1, (0.75, 0.25)), "{log:?}");
    assert_eq!(log[4].1, None, "{log:?}");
    assert_eq!(log[0].0, THUMB, "targets are never rewritten");
}

#[test]
fn runtime_dispatch_emits_layout_before_pointer_down_for_layout_listening_node() {
    type DispatchLog = Arc<Mutex<Vec<(NodeId, &'static str, (f32, f32))>>>;
    register_core_tables();
    let log: DispatchLog = Arc::default();
    let log_app = Arc::clone(&log);

    struct LayoutOrderApp {
        frame: Option<Vec<u8>>,
        buf: Vec<u8>,
        log: DispatchLog,
    }
    impl RuntimeApp for LayoutOrderApp {
        fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
            match self.frame.take() {
                Some(frame) => { self.buf = frame; AppFrame::Wire(&self.buf) }
                None => AppFrame::Clean,
            }
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            let mut l = self.log.lock().expect("log");
            for ev in events.iter() {
                if ev.layout_event() == Some(nativeview_abi::LayoutEvent::Layout) && !ev.is_viewport() {
                    l.push((ev.node(), "layout", (ev.width(), ev.height())));
                } else if ev.interaction() == Some(InteractionEvent::PointerDown) {
                    l.push((ev.node(), "pointerdown", ev.target_norm_x().zip(ev.target_norm_y()).unwrap_or((-1.0, -1.0))));
                }
            }
            false
        }
    }

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut tx = store.tx();
    let _ = tx.create_at(PLAIN);
    tx.edit::<Layout>(PLAIN)
        .width(Length::points(320.0))
        .height(Length::points(180.0))
        .listeners(EventSet::one(nativeview_abi::LayoutEvent::Layout));
    tx.edit::<Interaction>(PLAIN).listeners(EventSet::one(InteractionEvent::PointerDown));
    tx.set_children(NodeId::ROOT, &[PLAIN]);
    tx.commit_into(&mut changes);
    let mut wire = Vec::new();
    WireEncoder::default().encode(&store, &changes, &mut wire);

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .app(Box::new(LayoutOrderApp { frame: Some(wire), buf: Vec::new(), log: log_app }))
        .build();
    let _ = rt.tick(0.0).expect("layout tick");
    {
        let mut entries = log.lock().expect("log");
        assert_eq!(*entries, vec![(PLAIN, "layout", (320.0, 180.0))]);
        entries.clear();
    }

    let mut buf = EventBatchBuf::new();
    pointer(&mut buf, PLAIN, InteractionEvent::PointerDown, 160.0, 90.0, EventFlags::EMPTY);
    let _ = rt.dispatch_events(buf.as_validated()).expect("dispatch");

    let entries = log.lock().expect("log");
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert_eq!(entries[0], (PLAIN, "layout", (320.0, 180.0)));
    assert_eq!(entries[1].0, PLAIN);
    assert_eq!(entries[1].1, "pointerdown");
    assert!((entries[1].2.0 - 0.5).abs() < 1e-4 && (entries[1].2.1 - 0.5).abs() < 1e-4);
}

#[test]
fn promoted_capture_owner_escapes_its_ancestor_transform_for_norms() {
    use nativeview_engine::ext::frame::{
        FrameTickHook, NodePublishOverride, ScenePublishOverrides, TickDemand,
        OVERRIDE_TOP_LAYER_PROMOTE, OVERRIDE_TRANSLATE_X,
    };
    struct Flight;
    impl FrameTickHook for Flight {
        fn tick(&mut self, _: &mut nativeview_store::Transaction<'_>, _: f32, _: u64) -> TickDemand {
            TickDemand::Idle
        }
        fn has_publish_overrides(&self) -> bool { true }
        fn collect_publish_overrides(&mut self, out: &mut ScenePublishOverrides) {
            let mut parent = NodePublishOverride::new(NodeId::ROOT);
            parent.mask = OVERRIDE_TRANSLATE_X;
            parent.transform.translate_x = 80.0;
            out.entries.push(parent);
            let mut child = NodePublishOverride::new(TRACK);
            child.mask = OVERRIDE_TOP_LAYER_PROMOTE | OVERRIDE_TRANSLATE_X;
            child.transform.translate_x = 10.0;
            out.entries.push(child);
        }
    }
    register_core_tables();
    let log: Log = Arc::default();
    let app = TrackApp { frame: Some(keyframe()), buf: Vec::new(), log: Arc::clone(&log) };
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .app(Box::new(app))
        .build();
    let _hook = rt.add_tick_hook(Box::new(Flight)).unwrap();
    rt.tick(0.0).unwrap();
    log.lock().unwrap().clear();
    let mut buf = EventBatchBuf::new();
    pointer(&mut buf, THUMB, InteractionEvent::PointerDown, 110.0, 40.0, EventFlags::EMPTY);
    rt.dispatch_events(buf.as_validated()).unwrap();
    assert_eq!(log.lock().unwrap()[0].1, Some((0.5, 0.5)));
}
