//! End-to-end tests proving `SurfaceRuntime` press / pointer hit-testing and `hit_test*`
//! queries follow live `nv.motion` publish-time transform overrides (translate, scale, rotate),
//! including mid-animation frames, without using stale base layout coordinates (RN #59392).

use std::sync::{Arc, Mutex};

use super::common::{make_runtime, submit_delta};
use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, FrameId, InteractionEvent, NodeId, SurfaceId, TimestampUs,
    ValidatedEvents, NV_POINTER_TYPE_MOUSE,
};
use nativeview_motion::{
    DeclarativeMotionTickHook, EasingCurve, Motion, TransitionSpec, Transitions,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeStore};
use nativeview_tables::tables::{Interaction, Layout, Position, Transform};
use nv_runtime::{AppFrame, RuntimeApp, SurfaceRuntime, TickDemand, TickPriority};

fn push_raw_click(rt: &mut SurfaceRuntime, x: f32, y: f32, ts: u64) {
    let mut batch = EventBatchBuf::new();
    batch.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(ts), event: InteractionEvent::PointerDown, x, y, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    batch.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(ts + 1_000), event: InteractionEvent::PointerUp, x, y, pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    let _ = rt.dispatch_events(batch.as_validated()).expect("dispatch click");
}

#[test]
fn mid_animation_motion_translate_scale_rotate_hits_accurately() {
    let mut rt = make_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let _ = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add motion hook");

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    // 1. Translated button: base rect (0..60, 0..40), animates translate_x 0 -> 200 over 200ms.
    // 2. Scaled button: base rect (0..40, 80..120), origin (0.0, 0.0), animates scale 1 -> 2 over 200ms.
    // 3. Rotated button: base rect (100..200, 140..180) (100x40), origin (0.5, 0.5) center=(150, 160),
    //    animates rotate_deg 0 -> 90 over 200ms.
    let (btn_translate, btn_scale, btn_rotate) = {
        let mut tx = src.tx();
        let t = tx.create();
        let s = tx.create();
        let r = tx.create();
        tx.set_children(NodeId::ROOT, &[t, s, r]);

        for (id, x, y, w, h) in [(t, 0.0, 0.0, 60.0, 40.0), (s, 0.0, 80.0, 40.0, 40.0), (r, 100.0, 140.0, 100.0, 40.0)] {
            tx.edit::<Layout>(id).position(Position::Absolute).inset_left(Length::points(x)).inset_top(Length::points(y)).width(Length::points(w)).height(Length::points(h));
            tx.edit::<Interaction>(id).listeners(EventSet::EMPTY.with(InteractionEvent::Press));
            tx.edit::<Motion>(id).transitions(Some(&Transitions::new([TransitionSpec::all(200).easing(EasingCurve::Linear)])));
        }
        tx.edit::<Transform>(t).translate_x(0.0);
        tx.edit::<Transform>(s).scale_x(1.0).scale_y(1.0).origin_x(0.0).origin_y(0.0);
        tx.edit::<Transform>(r).rotate_deg(0.0).origin_x(0.5).origin_y(0.5);
        tx.commit_into(&mut changes);
        (t, s, r)
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let _ = rt.tick_ex(1.0 / 60.0, 0).expect("seed tick");

    // Mutate targets to start 200ms linear transitions.
    {
        let mut tx = src.tx();
        tx.edit::<Transform>(btn_translate).translate_x(200.0);
        tx.edit::<Transform>(btn_scale).scale_x(2.0).scale_y(2.0);
        tx.edit::<Transform>(btn_rotate).rotate_deg(90.0);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // Advance 100ms (exact 50% midpoint: translate_x=100, scale=1.5, rotate=45deg).
    let mid = rt.tick_ex(0.1, 100).expect("mid tick");
    assert_eq!(mid.demand, TickDemand::NextFrame);

    // Translated button now sits visually at x = 100..160, y = 0..40 (NOT base 0..60 or target 200..260).
    assert_eq!(rt.hit_test(130.0, 20.0).expect("hit"), Some(btn_translate));
    assert_eq!(rt.hit_test_painted(130.0, 20.0).expect("painted"), Some(btn_translate));
    assert_eq!(rt.hit_test_interaction(130.0, 20.0).expect("inter"), Some(btn_translate));
    assert_eq!(rt.hit_test(20.0, 20.0).expect("stale base miss"), None);
    assert_eq!(rt.hit_test(230.0, 20.0).expect("unreached target miss"), None);

    // Scaled button (origin 0,0, base 40x40 at y=80) now spans x = 0..60, y = 80..140.
    assert_eq!(rt.hit_test(55.0, 130.0).expect("mid scaled hit"), Some(btn_scale));
    assert_eq!(rt.hit_test(75.0, 150.0).expect("unreached 2x miss"), None);

    // Rotated button (100x40 centered at (150, 160), rotated 45deg):
    // Center and 45-degree diagonal lie inside rotated bar; unrotated far edge (195, 160) misses.
    assert_eq!(rt.hit_test(150.0, 160.0).expect("rotate center hit"), Some(btn_rotate));
    assert_eq!(rt.hit_test(175.0, 185.0).expect("rotate 45deg diagonal hit"), Some(btn_rotate));
    assert_eq!(rt.hit_test(195.0, 160.0).expect("stale unrotated edge miss"), None);

    // Advance another 100ms to settle at final targets (translate_x=200, scale=2, rotate=90deg).
    let end = rt.tick_ex(0.1, 200).expect("end tick");
    assert_eq!(end.demand, TickDemand::Idle);
    assert_eq!(rt.hit_test(230.0, 20.0).expect("settled translate hit"), Some(btn_translate));
    assert_eq!(rt.hit_test(130.0, 20.0).expect("old midpoint miss"), None);
    assert_eq!(rt.hit_test(75.0, 150.0).expect("settled 2x scale hit"), Some(btn_scale));
    // At 90deg around (150, 160), the 100x40 bar becomes 40x100 spanning x=130..170, y=110..210.
    assert_eq!(rt.hit_test(150.0, 200.0).expect("settled 90deg vertical hit"), Some(btn_rotate));
    assert_eq!(rt.hit_test(195.0, 160.0).expect("settled 90deg horizontal miss"), None);
}

#[test]
fn raw_pointer_press_hits_motion_translated_button_mid_animation() {
    struct AnimatingPressApp {
        store: NodeStore,
        changes: ChangeSet,
        btn: NodeId,
        moved: bool,
        dirty: bool,
        press_hits: Arc<Mutex<Vec<NodeId>>>,
    }
    impl RuntimeApp for AnimatingPressApp {
        fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
            if !self.dirty {
                return AppFrame::Clean;
            }
            self.dirty = false;
            AppFrame::Direct {
                changes: &self.changes,
            }
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            let mut changed = false;
            for ev in events.iter() {
                if ev.interaction() == Some(InteractionEvent::Press) && ev.node() == self.btn {
                    self.press_hits.lock().expect("lock").push(ev.node());
                    if !self.moved {
                        self.moved = true;
                        let mut tx = self.store.tx();
                        tx.edit::<Transform>(self.btn).translate_x(200.0);
                        tx.commit_into(&mut self.changes);
                        self.dirty = true;
                        changed = true;
                    }
                }
            }
            changed
        }
        fn direct_store(&self) -> Option<&NodeStore> {
            Some(&self.store)
        }
        fn direct_store_mut(&mut self) -> Option<&mut NodeStore> {
            Some(&mut self.store)
        }
    }

    let mut rt = make_runtime();
    let hook = DeclarativeMotionTickHook::new();
    let _ = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add motion hook");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let btn = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(50.0))
            .height(Length::points(40.0));
        tx.edit::<Interaction>(n)
            .listeners(EventSet::EMPTY.with(InteractionEvent::Press));
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::all(200).easing(EasingCurve::Linear),
        ])));
        tx.edit::<Transform>(n).translate_x(0.0);
        tx.commit_into(&mut changes);
        n
    };
    let hits = Arc::new(Mutex::new(Vec::new()));
    rt.attach_app(Box::new(AnimatingPressApp {
        store,
        changes,
        btn,
        moved: false,
        dirty: true,
        press_hits: Arc::clone(&hits),
    }))
    .expect("attach animating app");
    let _ = rt.tick_ex(1.0 / 60.0, 0).expect("seed");

    // Press at base position (35, 30) triggers transition translate_x: 0 -> 200 over 200ms.
    push_raw_click(&mut rt, 35.0, 30.0, 20_000);
    assert_eq!(*hits.lock().expect("lock"), vec![btn]);
    let _ = rt.tick_ex(1.0 / 60.0, 16).expect("commit frame");
    // Step 100ms -> midpoint translate_x = 100 => visual box is (110..160, 10..50).
    let mid = rt.tick_ex(0.1, 116).expect("mid frame");
    assert_eq!(mid.demand, TickDemand::NextFrame);

    // Click at stale base (35, 30) MUST miss (no Press delivered).
    push_raw_click(&mut rt, 35.0, 30.0, 30_000);
    assert_eq!(hits.lock().expect("lock").len(), 1, "stale base position must not receive Press");

    // Click at unreached target (235, 30) MUST miss.
    push_raw_click(&mut rt, 235.0, 30.0, 40_000);
    assert_eq!(hits.lock().expect("lock").len(), 1, "unreached target position must not receive Press");

    // Click at live animated midpoint (135, 30) MUST deliver Press!
    push_raw_click(&mut rt, 135.0, 30.0, 50_000);
    assert_eq!(
        hits.lock().expect("lock").len(),
        2,
        "live mid-animation translated bounds must receive Press"
    );
}

#[test]
fn nested_transformed_ancestors_and_singular_scale_zero() {
    let mut rt = make_runtime();
    let _ = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(DeclarativeMotionTickHook::new()))
        .expect("add motion hook");

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    // Parent at (0..100, 0..100) animates translate_x 0 -> 100.
    // Child inside parent at (10..50, 10..50) (origin 0,0) animates scale 1 -> 2.
    // Collapse sibling at (0..40, 150..190) animates scale 1 -> 0 (singular at t=1).
    let (parent, child, collapse) = {
        let mut tx = src.tx();
        let p = tx.create();
        let c = tx.create();
        let z = tx.create();
        tx.set_children(NodeId::ROOT, &[p, z]);
        tx.set_children(p, &[c]);

        tx.edit::<Layout>(p).position(Position::Absolute).inset_left(Length::points(0.0)).inset_top(Length::points(0.0)).width(Length::points(100.0)).height(Length::points(100.0));
        tx.edit::<Motion>(p).transitions(Some(&Transitions::new([TransitionSpec::all(200).easing(EasingCurve::Linear)])));
        tx.edit::<Transform>(p).translate_x(0.0);

        tx.edit::<Layout>(c).position(Position::Absolute).inset_left(Length::points(10.0)).inset_top(Length::points(10.0)).width(Length::points(40.0)).height(Length::points(40.0));
        tx.edit::<Interaction>(c).listeners(EventSet::EMPTY.with(InteractionEvent::Press));
        tx.edit::<Motion>(c).transitions(Some(&Transitions::new([TransitionSpec::all(200).easing(EasingCurve::Linear)])));
        tx.edit::<Transform>(c).scale_x(1.0).scale_y(1.0).origin_x(0.0).origin_y(0.0);

        tx.edit::<Layout>(z).position(Position::Absolute).inset_left(Length::points(0.0)).inset_top(Length::points(150.0)).width(Length::points(40.0)).height(Length::points(40.0));
        tx.edit::<Interaction>(z).listeners(EventSet::EMPTY.with(InteractionEvent::Press));
        tx.edit::<Motion>(z).transitions(Some(&Transitions::new([TransitionSpec::all(200).easing(EasingCurve::Linear)])));
        tx.edit::<Transform>(z).scale_x(1.0).scale_y(1.0);

        tx.commit_into(&mut changes);
        (p, c, z)
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let _ = rt.tick_ex(1.0 / 60.0, 0).expect("seed");

    {
        let mut tx = src.tx();
        tx.edit::<Transform>(parent).translate_x(100.0);
        tx.edit::<Transform>(child).scale_x(2.0).scale_y(2.0);
        tx.edit::<Transform>(collapse).scale_x(0.0).scale_y(0.0);
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);

    // At t = 100ms: parent translate_x = 50, child scale = 1.5 around (10,10) -> child covers x=60..120, y=10..70.
    let _ = rt.tick_ex(0.1, 100).expect("mid");
    assert_eq!(rt.hit_test(110.0, 60.0).expect("nested mid hit"), Some(child));
    assert_eq!(rt.hit_test(30.0, 30.0).expect("nested stale base miss"), None);
    // Collapse at scale=0.5 around center (20, 170) covers (10..30, 160..180).
    assert_eq!(rt.hit_test(20.0, 170.0).expect("collapse mid center hit"), Some(collapse));

    // At t = 200ms: collapse reaches singular scale = 0 -> must cleanly miss everywhere without panicking.
    let _ = rt.tick_ex(0.1, 200).expect("end");
    assert_eq!(rt.hit_test(20.0, 170.0).expect("singular scale=0 miss"), None);
    assert_eq!(rt.hit_test(180.0, 80.0).expect("nested settled hit"), Some(child));
}

#[test]
fn hover_pointer_move_and_capture_during_motion() {
    struct HoverCaptureApp {
        store: NodeStore,
        changes: ChangeSet,
        dirty: bool,
        start_motion: Arc<std::sync::atomic::AtomicBool>,
        events: Arc<Mutex<Vec<(InteractionEvent, NodeId)>>>,
        capture_btn: NodeId,
        pending_capture: bool,
    }
    impl RuntimeApp for HoverCaptureApp {
        fn render_frame(&mut self, _frame_id: FrameId) -> AppFrame<'_> {
            if self.start_motion.swap(false, std::sync::atomic::Ordering::AcqRel) {
                let mut tx = self.store.tx();
                tx.edit::<Transform>(self.capture_btn).translate_x(200.0);
                tx.commit_into(&mut self.changes);
                return AppFrame::Direct { changes: &self.changes };
            }
            if !self.dirty {
                return AppFrame::Clean;
            }
            self.dirty = false;
            AppFrame::Direct { changes: &self.changes }
        }
        fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
            let mut log = self.events.lock().expect("lock");
            let mut changed = false;
            for ev in events.iter() {
                if let Some(kind) = ev.interaction() {
                    log.push((kind, ev.node()));
                    if kind == InteractionEvent::PointerDown && ev.node() == self.capture_btn {
                        self.pending_capture = true;
                    }
                    if kind == InteractionEvent::PointerMove
                        && self.start_motion.swap(false, std::sync::atomic::Ordering::AcqRel)
                    {
                        let mut tx = self.store.tx();
                        tx.edit::<Transform>(self.capture_btn).translate_x(200.0);
                        tx.commit_into(&mut self.changes);
                        self.dirty = true;
                        changed = true;
                    }
                }
            }
            changed
        }
        fn drain_pointer_capture_requests(
            &mut self,
            sink: &mut dyn FnMut(nativeview_engine::tracker::PointerCaptureRequest),
        ) {
            if self.pending_capture {
                self.pending_capture = false;
                sink(nativeview_engine::tracker::PointerCaptureRequest {
                    key: nativeview_engine::tracker::PointerKey::new(
                        nativeview_engine::tracker::PointerType::Mouse,
                        1,
                    ),
                    node: self.capture_btn,
                    capture: true,
                    after_down: false,
                });
            }
        }
        fn direct_store(&self) -> Option<&NodeStore> { Some(&self.store) }
        fn direct_store_mut(&mut self) -> Option<&mut NodeStore> { Some(&mut self.store) }
    }

    let mut rt = make_runtime();
    let _ = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(DeclarativeMotionTickHook::new()))
        .expect("add motion hook");

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let btn = {
        let mut tx = store.tx();
        let n = tx.create();
        tx.set_children(NodeId::ROOT, &[n]);
        tx.edit::<Layout>(n)
            .position(Position::Absolute)
            .inset_left(Length::points(10.0))
            .inset_top(Length::points(10.0))
            .width(Length::points(50.0))
            .height(Length::points(40.0));
        tx.edit::<Interaction>(n).listeners(
            EventSet::EMPTY
                .with(InteractionEvent::PointerEnter)
                .with(InteractionEvent::PointerLeave)
                .with(InteractionEvent::PointerMove)
                .with(InteractionEvent::PointerDown)
                .with(InteractionEvent::PointerUp)
                .with(InteractionEvent::GotPointerCapture),
        );
        tx.edit::<Motion>(n).transitions(Some(&Transitions::new([
            TransitionSpec::all(200).easing(EasingCurve::Linear),
        ])));
        tx.edit::<Transform>(n).translate_x(0.0);
        tx.commit_into(&mut changes);
        n
    };
    let events = Arc::new(Mutex::new(Vec::new()));
    let start_motion = Arc::new(std::sync::atomic::AtomicBool::new(false));
    rt.attach_app(Box::new(HoverCaptureApp {
        store,
        changes,
        dirty: true,
        start_motion: Arc::clone(&start_motion),
        events: Arc::clone(&events),
        capture_btn: btn,
        pending_capture: false,
    }))
    .expect("attach");
    let _ = rt.tick_ex(1.0 / 60.0, 0).expect("seed");

    // Start translate_x 0 -> 200 via initial hover at base (35, 30), then step to midpoint (110..160, 10..50).
    start_motion.store(true, std::sync::atomic::Ordering::Release);
    let mut b0 = EventBatchBuf::new();
    b0.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(1_000), event: InteractionEvent::PointerMove, x: 35.0, y: 30.0, pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    let _ = rt.dispatch_events(b0.as_validated()).expect("trigger motion");
    let _ = rt.tick_ex(1.0 / 60.0, 16).expect("commit translate target");
    let _ = rt.tick_ex(0.1, 116).expect("mid");

    // Move at stale base (35, 30): node moved away -> must emit PointerLeave!
    let mut b_leave = EventBatchBuf::new();
    b_leave.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(5_000), event: InteractionEvent::PointerMove, x: 35.0, y: 30.0, pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    let _ = rt.dispatch_events(b_leave.as_validated()).expect("leave stale base");
    assert!(
        events.lock().expect("lock").contains(&(InteractionEvent::PointerLeave, btn)),
        "moving at stale base must leave moved node"
    );
    events.lock().expect("lock").clear();

    // PointerMove at midpoint enters + moves on `btn`; PointerDown requests capture;
    // subsequent PointerMove far outside box still routes to `btn` while captured.
    let mut b1 = EventBatchBuf::new();
    b1.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(10_000), event: InteractionEvent::PointerMove, x: 135.0, y: 30.0, pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    b1.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(11_000), event: InteractionEvent::PointerDown, x: 135.0, y: 30.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    let _ = rt.dispatch_events(b1.as_validated()).expect("move+down");

    let mut b2 = EventBatchBuf::new();
    b2.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(12_000), event: InteractionEvent::PointerMove, x: 350.0, y: 250.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    b2.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(13_000), event: InteractionEvent::PointerUp, x: 350.0, y: 250.0, pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    let _ = rt.dispatch_events(b2.as_validated()).expect("captured move+up");

    let log = events.lock().expect("lock");
    assert!(log.contains(&(InteractionEvent::PointerEnter, btn)), "expected PointerEnter at live midpoint: {log:?}");
    assert!(log.contains(&(InteractionEvent::GotPointerCapture, btn)), "expected GotPointerCapture: {log:?}");
    assert!(
        log.iter().filter(|&&(k, n)| k == InteractionEvent::PointerMove && n == btn).count() >= 2,
        "expected both hover and captured PointerMove on btn: {log:?}"
    );
}

#[test]
fn overlay_scrollbar_thumb_drag_follows_transformed_scroller() {
    use nativeview_engine::Viewport;
    use nativeview_tables::tables::{Overflow, Scroll, ScrollAxes, Scrollbars, Visual};
    use nv_runtime::RuntimeBuilder;

    struct ScrollApp {
        store: NodeStore,
        changes: ChangeSet,
        scroller: NodeId,
        step: u8,
    }
    impl RuntimeApp for ScrollApp {
        fn render_frame(&mut self, _: FrameId) -> AppFrame<'_> {
            match self.step {
                0 => { self.step = 1; AppFrame::Direct { changes: &self.changes } }
                1 => {
                    self.step = 2;
                    let mut tx = self.store.tx();
                    tx.edit::<Transform>(self.scroller).translate_x(200.0).scale_y(2.0);
                    tx.commit_into(&mut self.changes);
                    AppFrame::Direct { changes: &self.changes }
                }
                _ => AppFrame::Clean,
            }
        }
        fn dispatch_events(&mut self, _: ValidatedEvents<'_>) -> bool { self.step == 1 }
        fn direct_store(&self) -> Option<&NodeStore> { Some(&self.store) }
        fn direct_store_mut(&mut self) -> Option<&mut NodeStore> { Some(&mut self.store) }
    }

    nativeview_tables::tables::register_core_tables();
    let _ = <Motion as nativeview_store::NvTable>::slot();
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let scroller = {
        let mut tx = store.tx();
        let sc = tx.create();
        let content = tx.create();
        tx.set_children(NodeId::ROOT, &[sc]);
        tx.set_children(sc, &[content]);
        tx.edit::<Layout>(sc)
            .position(Position::Absolute)
            .flex_direction(nativeview_abi::FlexDirection::Column)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(100.0))
            .height(Length::points(100.0));
        tx.edit::<Visual>(sc).overflow_y(Overflow::Scroll);
        tx.edit::<Scroll>(sc).axes(ScrollAxes::Vertical).scrollbars(Scrollbars::Always);
        tx.edit::<Motion>(sc).transitions(Some(&Transitions::new([TransitionSpec::all(200).easing(EasingCurve::Linear)])));
        tx.edit::<Transform>(sc).translate_x(0.0).scale_y(1.0).origin_x(0.0).origin_y(0.0);
        tx.edit::<Layout>(content).width(Length::points(100.0)).height(Length::points(500.0)).flex_shrink(0.0);
        tx.commit_into(&mut changes);
        sc
    };
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 1.0 })
        .overlay_scrollbars(true)
        .app(Box::new(ScrollApp { store, changes, scroller, step: 0 }))
        .build();
    let _ = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(DeclarativeMotionTickHook::new()))
        .expect("add motion hook");
    let _ = rt.tick_ex(1.0 / 60.0, 0).expect("seed");
    // Trigger step 1 via a custom event so render_frame commits the transform target.
    let mut wake = EventBatchBuf::new();
    wake.push_custom(SurfaceId::ROOT, NodeId::ROOT, TimestampUs(500), "go", &[]);
    let _ = rt.dispatch_events(wake.as_validated()).expect("trigger step 1");
    let _ = rt.tick_ex(1.0 / 60.0, 16).expect("commit target");
    // At t = 116ms (+100ms), scroller is visually at x = 100..200, y = 0..150 (scale_y = 1.5, right-edge thumb near x=196).
    let _ = rt.tick_ex(0.1, 116).expect("mid");
    assert!(rt.hit_test_painted(196.0, 15.0).expect("hit transformed scroller").is_some());

    // Drag thumb down by 60px in surface space = 40px in local space (thumb travel=80px, max_scroll=400 -> +200px).
    // With stale base transform (scale_y=1.0), 60px surface drag would overshoot to ~300px!
    let mut drag = EventBatchBuf::new();
    drag.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(1_000), event: InteractionEvent::PointerDown, x: 196.0, y: 15.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    drag.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(2_000), event: InteractionEvent::PointerMove, x: 196.0, y: 75.0, pointer_id: 1, buttons: 1, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    drag.push_pointer_raw(nativeview_abi::RawPointerInput { surface: SurfaceId::ROOT, timestamp: TimestampUs(3_000), event: InteractionEvent::PointerUp, x: 196.0, y: 75.0, pointer_id: 1, buttons: 0, pointer_type: NV_POINTER_TYPE_MOUSE, flags: EventFlags::EMPTY });
    let _ = rt.dispatch_events(drag.as_validated()).expect("dispatch scrollbar drag");

    // Verify scroll_by(0, 0) reports the exact transformed-space scroll offset (~200px, NOT stale ~300px).
    let (_, sy) = rt.scroll_by(scroller, 0.0, 0.0).expect("query scroll");
    assert!(
        (170.0..=235.0).contains(&sy),
        "expected vertical scrollbar thumb drag in scale_y=1.5 local space (~200px), got sy={sy}"
    );
}

#[test]
fn anchor_fill_override_rect_glide_hits_and_focus_scrolls_accurately() {
    use nativeview_abi::{FlexDirection, FocusMove};
    use nv_runtime::FocusTraverseFlags;
    use nativeview_motion::TransitionProperty;
    use nativeview_tables::tables::{AnchorPlacement, AnchorSizeMatch, Responsive};

    let mut rt = make_runtime();
    let _ = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(DeclarativeMotionTickHook::new()))
        .expect("add hook");

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut enc = WireEncoder::default();
    let mut buf = Vec::new();

    let (pill, badge) = {
        let mut tx = src.tx();
        let bar = tx.create();
        let t0 = tx.create();
        let t1 = tx.create();
        let pill = tx.create();
        let badge = tx.create();
        tx.set_children(NodeId::ROOT, &[bar, pill]);
        tx.set_children(bar, &[t0, t1]);
        tx.set_children(pill, &[badge]);

        tx.edit::<Layout>(bar)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(300.0))
            .height(Length::points(40.0));
        tx.edit::<Layout>(t0).width(Length::points(80.0)).height(Length::points(40.0));
        tx.edit::<Responsive>(t0).anchor_name("tab-0");
        tx.edit::<Layout>(t1).width(Length::points(120.0)).height(Length::points(40.0));
        tx.edit::<Responsive>(t1).anchor_name("tab-1");

        tx.edit::<Layout>(pill)
            .position(Position::Absolute)
            .padding_left(Length::points(6.0))
            .padding_top(Length::points(4.0));
        tx.edit::<Responsive>(pill)
            .anchor_target("tab-0")
            .anchor_placement(AnchorPlacement::Inset)
            .anchor_size_match(AnchorSizeMatch::Both);
        tx.edit::<Interaction>(pill)
            .listeners(EventSet::EMPTY.with(InteractionEvent::Press))
            .focusable(true);
        tx.edit::<Motion>(pill).transitions(Some(&Transitions::new([
            TransitionSpec::inset(200).easing(EasingCurve::Linear),
            TransitionSpec::new(TransitionProperty::Width, 200).easing(EasingCurve::Linear),
            TransitionSpec::new(TransitionProperty::Height, 200).easing(EasingCurve::Linear),
        ])));

        tx.edit::<Layout>(badge).width(Length::points(12.0)).height(Length::points(12.0));
        tx.edit::<Interaction>(badge).listeners(EventSet::EMPTY.with(InteractionEvent::Press));
        tx.commit_into(&mut changes);
        (pill, badge)
    };
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let _ = rt.tick_ex(1.0 / 60.0, 0).expect("seed");

    // Retarget pill from tab-0 (x=0..80) to tab-1 (x=80..200) -> midpoint x=40..140, width=100.
    // Badge base offset inside pill is (6, 4), so at midpoint badge is at x=46..58, y=4..16.
    {
        let mut tx = src.tx();
        tx.edit::<Responsive>(pill).anchor_target("tab-1");
        tx.commit_into(&mut changes);
    }
    submit_delta(&src, &changes, &mut enc, &mut buf, &mut rt);
    let mid = rt.tick_ex(0.1, 100).expect("mid glide");
    assert_eq!(mid.demand, TickDemand::NextFrame);

    // Hit-test must match live NV_OVERRIDE_RECT (x=40..140) and its lockstep-translated child badge,
    // NOT stale tab-0 (x=10) or unreached tab-1 tail (x=180).
    assert_eq!(rt.hit_test(10.0, 20.0).expect("stale tab-0 miss"), None);
    assert_eq!(rt.hit_test(180.0, 20.0).expect("unreached tab-1 tail miss"), None);
    assert_eq!(rt.hit_test(100.0, 20.0).expect("gliding pill hit"), Some(pill));
    assert_eq!(rt.hit_test(52.0, 10.0).expect("gliding badge child hit"), Some(badge));

    let focus_res = rt
        .traverse_focus(None, FocusMove::Next, FocusTraverseFlags::SCROLL_INTO_VIEW)
        .expect("traverse focus during glide");
    assert_eq!(focus_res.target, Some(pill));
}
