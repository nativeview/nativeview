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
    batch.push_pointer_raw(
        SurfaceId::ROOT,
        TimestampUs(ts),
        InteractionEvent::PointerDown,
        x,
        y,
        1,
        1,
        NV_POINTER_TYPE_MOUSE,
        EventFlags::EMPTY,
    );
    batch.push_pointer_raw(
        SurfaceId::ROOT,
        TimestampUs(ts + 1_000),
        InteractionEvent::PointerUp,
        x,
        y,
        1,
        0,
        NV_POINTER_TYPE_MOUSE,
        EventFlags::EMPTY,
    );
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

        for (id, x, y, w, h) in [
            (t, 0.0, 0.0, 60.0, 40.0),
            (s, 0.0, 80.0, 40.0, 40.0),
            (r, 100.0, 140.0, 100.0, 40.0),
        ] {
            tx.edit::<Layout>(id)
                .position(Position::Absolute)
                .inset_left(Length::points(x))
                .inset_top(Length::points(y))
                .width(Length::points(w))
                .height(Length::points(h));
            tx.edit::<Interaction>(id)
                .listeners(EventSet::EMPTY.with(InteractionEvent::Press));
            tx.edit::<Motion>(id).transitions(Some(&Transitions::new([
                TransitionSpec::all(200).easing(EasingCurve::Linear),
            ])));
        }
        tx.edit::<Transform>(t).translate_x(0.0);
        tx.edit::<Transform>(s)
            .scale_x(1.0)
            .scale_y(1.0)
            .origin_x(0.0)
            .origin_y(0.0);
        tx.edit::<Transform>(r)
            .rotate_deg(0.0)
            .origin_x(0.5)
            .origin_y(0.5);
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
