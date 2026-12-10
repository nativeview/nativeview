//! The custom recognizer seam: the two built-in consumers (`EdgeSwipeRecognizer`,
//! `TwoFingerTapRecognizer`), an app-registered kind, registry limits, and `Manual` recognizers
//! driven by `GestureCommand`s.

use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::{PointerPhase as Ph, PointerSample};
use nativeview_engine::tracker::PointerKey;
use nativeview_gestures::{
    CUSTOM_INSTANCES_PER_KIND, CommandAction, CustomConfig, CustomGesturePayload,
    EdgeSwipeRecognizer, GestureAction, GestureEngineState, GestureEvent, GestureRecognizer,
    GestureSpec, GestureState, GestureStateManager, LongPressConfig, MAX_CUSTOM_KINDS,
    ManualConfig, NodeGestures, PointerFilter, RecognizerCx, RecognizerKindId, RecognizerRegistry,
    RegistryError, ScreenEdge, TwoFingerTapRecognizer,
};
use nativeview_store::NodeId;

use super::fixture::{Direct, Down, Fx, Move, P, Up};

fn customs(log: &[(NodeId, u16, GestureEvent)]) -> Vec<(P, CustomGesturePayload)> {
    log.iter()
        .filter_map(|(_, _, e)| {
            if let GestureEvent::Custom(c) = e {
                Some((c.common.phase, c.payload))
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn an_edge_swipe_starts_at_the_left_edge_and_moves_inwards() {
    let mut f = Fx::new();
    f.one(
        NodeId::ROOT,
        EdgeSwipeRecognizer::config(ScreenEdge::LEFT | ScreenEdge::RIGHT, 0.0, 0.0),
    );
    f.touch(Down, 1, 0, 6.0, 300.0);
    f.drag(1, 0, [6.0, 300.0], [66.0, 304.0], 4);
    f.touch(Up, 1, 80, 66.0, 304.0);
    let c = customs(&f.take());
    let phases: Vec<_> = c.iter().map(|(p, _)| *p).collect();
    assert_eq!(phases.first(), Some(&P::Began));
    assert_eq!(phases.iter().filter(|&&p| p == P::Active).count(), 1);
    assert_eq!(phases.last(), Some(&P::End));
    let (_, end) = c.last().unwrap();
    assert_eq!(end.0[0], ScreenEdge::LEFT.bits() as u32);
    assert_eq!(end.f32(1), 60.0, "inward travel");
    assert!(end.f32(2) > 500.0, "inward velocity: {}", end.f32(2));
}

#[test]
fn an_edge_swipe_from_the_right_edge_uses_the_viewport() {
    let mut f = Fx::new();
    f.one(
        NodeId::ROOT,
        EdgeSwipeRecognizer::config(ScreenEdge::RIGHT, 30.0, 40.0),
    );
    f.touch(Down, 1, 0, 780.0, 450.0);
    f.drag(1, 0, [780.0, 450.0], [750.0, 450.0], 2);
    assert_eq!(
        customs(&f.take())
            .iter()
            .map(|(p, _)| *p)
            .collect::<Vec<_>>(),
        [P::Began],
        "40 dp activation not reached"
    );
    f.drag(1, 32, [750.0, 450.0], [730.0, 450.0], 2);
    let c = customs(&f.take());
    assert_eq!(c[0].0, P::Active);
    assert_eq!(
        (c[0].1.0[0], c[0].1.f32(1)),
        (ScreenEdge::RIGHT.bits() as u32, 40.0)
    );
}

#[test]
fn an_edge_swipe_fails_away_from_the_edge_or_sideways() {
    let mut f = Fx::new();
    f.one(
        NodeId::ROOT,
        EdgeSwipeRecognizer::config(ScreenEdge::LEFT, 0.0, 0.0),
    );
    f.touch(Down, 1, 0, 350.0, 300.0);
    f.touch(Up, 1, 20, 350.0, 300.0);
    assert!(
        f.take().is_empty(),
        "a contact away from the edge never begins"
    );
    f.touch(Down, 1, 100, 5.0, 300.0);
    f.touch(Move, 1, 116, 8.0, 330.0);
    assert_eq!(
        customs(&f.take())
            .iter()
            .map(|(p, _)| *p)
            .collect::<Vec<_>>(),
        [P::Began, P::Failed]
    );
}

#[test]
fn a_two_finger_tap_completes_with_its_focal_point() {
    let mut f = Fx::new();
    f.one(f.canvas, TwoFingerTapRecognizer::config(0, 0.0));
    f.touch(Down, 1, 0, 500.0, 100.0);
    f.touch(Down, 2, 20, 700.0, 200.0);
    f.touch(Up, 1, 120, 500.0, 100.0);
    f.touch(Up, 2, 140, 700.0, 200.0);
    let c = customs(&f.take());
    assert_eq!(
        c.iter().map(|(p, _)| *p).collect::<Vec<_>>(),
        [P::Began, P::Active, P::End]
    );
    assert_eq!(
        (c[2].1.f32(0), c[2].1.f32(1), c[2].1.f32(2)),
        (600.0, 150.0, 140.0)
    );
}

#[test]
fn a_two_finger_tap_fails_when_slow_moved_crowded_or_staggered() {
    let mut f = Fx::new();
    f.one(f.canvas, TwoFingerTapRecognizer::config(200, 0.0));
    let failed = |f: &mut Fx| {
        customs(&f.take())
            .iter()
            .map(|(p, _)| *p)
            .collect::<Vec<_>>()
            == [P::Began, P::Failed]
    };
    f.touch(Down, 1, 0, 500.0, 100.0);
    f.touch(Down, 2, 10, 700.0, 100.0);
    f.touch(Up, 1, 150, 500.0, 100.0);
    f.touch(Up, 2, 250, 700.0, 100.0);
    assert!(failed(&mut f), "too slow");
    f.touch(Down, 1, 1_000, 500.0, 100.0);
    f.touch(Down, 2, 1_010, 700.0, 100.0);
    f.touch(Move, 2, 1_020, 720.0, 100.0);
    assert!(failed(&mut f), "moved");
    f.touch(Up, 1, 1_030, 500.0, 100.0);
    f.touch(Up, 2, 1_040, 720.0, 100.0);
    f.touch(Down, 1, 2_000, 500.0, 100.0);
    f.touch(Down, 2, 2_010, 600.0, 100.0);
    f.touch(Down, 3, 2_020, 700.0, 100.0);
    assert!(failed(&mut f), "three fingers");
    for id in 1..=3 {
        f.touch(Up, id, 2_030, 500.0, 100.0);
    }
    f.touch(Down, 1, 3_000, 500.0, 100.0);
    f.touch(Up, 1, 3_010, 500.0, 100.0);
    assert!(
        failed(&mut f),
        "the first finger lifted before a second one came"
    );
}

/// Activates once three contacts are down, ends when all lift.
#[derive(Default)]
struct ThreeFinger {
    down: u8,
}

impl ThreeFinger {
    const KIND: RecognizerKindId = RecognizerKindId::of("test.three_finger");
}

impl GestureRecognizer for ThreeFinger {
    fn kind_id(&self) -> RecognizerKindId {
        Self::KIND
    }
    fn reset(&mut self) {
        *self = Self::default();
    }
    fn on_pointer_down(&mut self, cx: &mut RecognizerCx, _s: &PointerSample) -> GestureAction {
        self.down += 1;
        match self.down {
            1 => GestureAction::Begin,
            3 => GestureAction::Activate(CustomGesturePayload([
                cx.pointer_count as u32,
                cx.params[0],
                0,
            ])),
            _ => GestureAction::None,
        }
    }
    fn on_pointer_move(&mut self, cx: &mut RecognizerCx, _s: &PointerSample) -> GestureAction {
        if cx.state == GestureState::Active {
            GestureAction::Update(CustomGesturePayload([9, 9, 9]))
        } else {
            GestureAction::None
        }
    }
    fn on_pointer_up(&mut self, cx: &mut RecognizerCx, _s: &PointerSample) -> GestureAction {
        match (cx.pointer_count, cx.state == GestureState::Active) {
            (0, true) => GestureAction::End(CustomGesturePayload::default()),
            (0, false) => GestureAction::Fail,
            _ => GestureAction::None,
        }
    }
    fn on_pointer_cancel(&mut self, _cx: &mut RecognizerCx, _key: PointerKey) -> GestureAction {
        GestureAction::Cancel
    }
}

fn three_finger_config() -> CustomConfig {
    CustomConfig {
        kind_id: ThreeFinger::KIND,
        params: [7, 0, 0, 0],
        pointers: PointerFilter::DEFAULT,
    }
}

#[test]
fn an_app_registered_recognizer_runs_through_the_engine() {
    let mut d = Direct::new();
    assert_eq!(
        d.engine
            .registry_mut()
            .register(|| Box::new(ThreeFinger::default())),
        Ok(ThreeFinger::KIND)
    );
    d.set(d.a, NodeGestures::new().gesture(three_finger_config()));
    for id in 1..=3 {
        d.touch(Ph::Down, id, id as u64, [id as f32, 0.0], d.a);
    }
    d.touch(Ph::Move, 1, 10, [5.0, 5.0], d.a);
    for id in 1..=3 {
        d.touch(Ph::Up, id, 20 + id as u64, [0.0, 0.0], d.a);
    }
    let c = customs(&std::mem::take(&mut d.log));
    assert_eq!(
        c.iter().map(|(p, _)| *p).collect::<Vec<_>>(),
        [P::Began, P::Active, P::Update, P::End]
    );
    assert_eq!(
        c[1].1,
        CustomGesturePayload([3, 7, 0]),
        "the recognizer sees its contact count and parameters"
    );
    assert!(d.engine.is_idle());
    // An OS-cancelled contact reaches the recognizer, which decides to cancel.
    for id in 1..=3 {
        d.touch(Ph::Down, id, 100 + id as u64, [id as f32, 0.0], d.a);
    }
    d.sample(
        Ph::Cancel,
        nativeview_engine::tracker::PointerType::Touch,
        2,
        110,
        [0.0, 0.0],
        None,
    );
    let c = customs(&std::mem::take(&mut d.log));
    assert_eq!(
        c.iter().map(|(p, _)| *p).collect::<Vec<_>>(),
        [P::Began, P::Active, P::Cancelled]
    );
}

#[test]
fn registry_limits_and_unregistered_kinds() {
    let mut r = RecognizerRegistry::empty();
    assert_eq!(
        r.register(|| Box::new(ThreeFinger::default())),
        Ok(ThreeFinger::KIND)
    );
    assert_eq!(
        r.register(|| Box::new(ThreeFinger::default())),
        Err(RegistryError::Duplicate(ThreeFinger::KIND))
    );
    assert!(r.contains(ThreeFinger::KIND) && !r.contains(EdgeSwipeRecognizer::KIND));
    let defaults = RecognizerRegistry::default();
    assert!(
        defaults.contains(EdgeSwipeRecognizer::KIND)
            && defaults.contains(TwoFingerTapRecognizer::KIND)
    );
    macro_rules! kinds {
        ($($n:literal),*) => {[$({
            #[derive(Default)]
            struct K;
            impl GestureRecognizer for K {
                fn kind_id(&self) -> RecognizerKindId { RecognizerKindId::of($n) }
                fn reset(&mut self) {}
                fn on_pointer_down(&mut self, _: &mut RecognizerCx, _: &PointerSample) -> GestureAction { GestureAction::None }
                fn on_pointer_move(&mut self, _: &mut RecognizerCx, _: &PointerSample) -> GestureAction { GestureAction::None }
                fn on_pointer_up(&mut self, _: &mut RecognizerCx, _: &PointerSample) -> GestureAction { GestureAction::None }
                fn on_pointer_cancel(&mut self, _: &mut RecognizerCx, _: PointerKey) -> GestureAction { GestureAction::None }
            }
            (|| Box::new(K)) as nativeview_gestures::RecognizerFactory
        }),*]};
    }
    let extra = kinds!("k.1", "k.2", "k.3", "k.4", "k.5", "k.6", "k.7", "k.8");
    let results: Vec<_> = extra.into_iter().map(|f| r.register(f)).collect();
    assert_eq!(
        results.iter().filter(|x| x.is_ok()).count(),
        MAX_CUSTOM_KINDS - 1
    );
    assert_eq!(results.last(), Some(&Err(RegistryError::Full)));
    // A graph using an unregistered kind recognizes nothing (and does not panic).
    let mut d = Direct::new();
    d.engine = GestureEngineState::with_registry(RecognizerRegistry::empty());
    d.set(d.a, NodeGestures::new().gesture(three_finger_config()));
    d.touch(Ph::Down, 1, 0, [0.0, 0.0], d.a);
    d.touch(Ph::Up, 1, 10, [0.0, 0.0], d.a);
    assert!(d.log.is_empty());
}

#[test]
fn each_kind_runs_a_bounded_number_of_gestures_at_once() {
    let mut d = Direct::new();
    let mut tx = d.store.tx();
    let mut chain = vec![d.b];
    for _ in 0..CUSTOM_INSTANCES_PER_KIND + 1 {
        let n = tx.create();
        tx.set_children(*chain.last().unwrap(), &[n]);
        chain.push(n);
    }
    tx.commit_into(&mut nativeview_store::ChangeSet::default());
    for &n in &chain[1..] {
        d.set(
            n,
            NodeGestures::new().simultaneous_gesture(TwoFingerTapRecognizer::config(0, 0.0)),
        );
    }
    let leaf = *chain.last().unwrap();
    d.touch(Ph::Down, 1, 0, [0.0, 0.0], leaf);
    let began = d
        .log
        .iter()
        .filter(|(.., e)| e.common().phase == P::Began)
        .count();
    assert_eq!(
        began, CUSTOM_INSTANCES_PER_KIND,
        "the innermost nodes get the preallocated objects"
    );
}

#[test]
fn a_manual_recognizer_reports_touches_and_follows_commands() {
    let mut d = Direct::new();
    d.set(
        d.a,
        NodeGestures::new().gesture(GestureSpec::manual(ManualConfig::default())),
    );
    d.touch(Ph::Down, 1, 0, [10.0, 20.0], d.a);
    d.touch(Ph::Move, 1, 16, [14.0, 20.0], d.a);
    let snap = d.engine.touch_snapshot(d.a, 0).unwrap();
    assert_eq!(snap.touches().len(), 1);
    assert_eq!((snap.touches()[0].x, snap.touches()[0].y), (14.0, 20.0));
    let log = std::mem::take(&mut d.log);
    let states: Vec<_> = log
        .iter()
        .map(|(.., e)| match e {
            GestureEvent::StateChange(s) => (s.common.phase, s.from, s.to),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        states,
        [
            (P::Began, P::Undetermined, P::Began),
            (P::Update, P::Began, P::Began)
        ]
    );
    let q = d.engine.commands();
    let m = GestureStateManager::new(q.clone(), d.a, 0);
    assert!(m.activate());
    assert!(q.is_pending());
    assert!(!d.engine.demand(0).is_idle());
    d.tick(0);
    d.touch(Ph::Up, 1, 40, [14.0, 20.0], d.a);
    let states: Vec<_> = std::mem::take(&mut d.log)
        .iter()
        .map(|(.., e)| match e {
            GestureEvent::StateChange(s) => (s.common.phase, s.from, s.to),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        states,
        [
            (P::Active, P::Began, P::Active),
            (P::End, P::Active, P::End)
        ]
    );
    assert_eq!(d.requests.take_over, 1, "activation claims the contact");
    // Commands for unknown nodes / slots, or overflowing the queue, are harmless.
    for _ in 0..nativeview_gestures::MAX_PENDING_COMMANDS {
        assert!(GestureStateManager::new(q.clone(), d.b, 3).end());
    }
    assert!(!m.fail(), "the queue is bounded");
    assert!(!q.push(nativeview_gestures::GestureCommand {
        node: m.node(),
        slot: m.slot(),
        action: CommandAction::Begin
    }));
    d.tick(10);
    assert!(d.engine.is_idle() && !q.is_pending());
}

#[test]
fn an_edge_swipe_needs_a_surface_and_a_start_inside_it() {
    let mut d = Direct::new();
    d.set(
        d.a,
        NodeGestures::new().gesture(EdgeSwipeRecognizer::config(
            ScreenEdge::LEFT | ScreenEdge::RIGHT | ScreenEdge::TOP | ScreenEdge::BOTTOM,
            0.0,
            0.0,
        )),
    );
    d.viewport = [0.0, 0.0];
    d.touch(Ph::Down, 1, 0, [5.0, 5.0], d.a);
    d.touch(Ph::Up, 1, 20, [5.0, 5.0], d.a);
    assert!(d.phases(d.a).is_empty(), "no surface size, no edge");
    d.viewport = [800.0, 600.0];
    d.touch(Ph::Down, 1, 100, [-4.0, 300.0], d.a);
    d.touch(Ph::Up, 1, 120, [-4.0, 300.0], d.a);
    assert!(d.phases(d.a).is_empty(), "a contact outside the surface");
    d.touch(Ph::Down, 1, 200, [804.0, 300.0], d.a);
    d.touch(Ph::Up, 1, 220, [804.0, 300.0], d.a);
    assert!(d.phases(d.a).is_empty());
    d.touch(Ph::Down, 1, 300, [796.0, 300.0], d.a);
    assert_eq!(d.phases(d.a), [(0, P::Began)]);
}

#[test]
fn a_custom_recognizer_sees_whether_its_activation_won() {
    // The edge swipe wants to activate while a long press it yields to still decides: it stays
    // `Began`, so a second contact still fails it.
    let mut f = Fx::new();
    f.one(
        NodeId::ROOT,
        GestureSpec::exclusive([
            GestureSpec::long_press(
                LongPressConfig::new()
                    .min_duration_ms(1_000)
                    .max_distance_dp(500.0),
            ),
            GestureSpec::custom(EdgeSwipeRecognizer::config(ScreenEdge::LEFT, 0.0, 0.0)),
        ]),
    );
    f.touch(Down, 1, 0, 6.0, 300.0);
    f.drag(1, 0, [6.0, 300.0], [66.0, 300.0], 4);
    assert_eq!(f.phases(NodeId::ROOT), [(0, P::Began), (1, P::Began)]);
    f.touch(Down, 2, 100, 200.0, 300.0);
    assert_eq!(
        f.phases(NodeId::ROOT),
        [(1, P::Failed)],
        "the second contact fails the swipe that never activated"
    );
}

/// Activates 100 ms (frame clock) after the first frame following its down, through its own
/// frame demand alone (no deadline); a callback before that fails it.
#[derive(Default)]
struct Delayed {
    began: bool,
    due_ms: Option<u64>,
}

impl Delayed {
    const KIND: RecognizerKindId = RecognizerKindId::of("test.delayed");
}

impl GestureRecognizer for Delayed {
    fn kind_id(&self) -> RecognizerKindId {
        Self::KIND
    }
    fn reset(&mut self) {
        *self = Self::default();
    }
    fn on_pointer_down(&mut self, _cx: &mut RecognizerCx, _s: &PointerSample) -> GestureAction {
        self.began = true;
        GestureAction::Begin
    }
    fn on_pointer_move(&mut self, _cx: &mut RecognizerCx, _s: &PointerSample) -> GestureAction {
        GestureAction::None
    }
    fn on_pointer_up(&mut self, _cx: &mut RecognizerCx, _s: &PointerSample) -> GestureAction {
        GestureAction::Fail
    }
    fn on_pointer_cancel(&mut self, _cx: &mut RecognizerCx, _key: PointerKey) -> GestureAction {
        GestureAction::Cancel
    }
    fn on_deadline(&mut self, cx: &mut RecognizerCx, now_ms: u64) -> GestureAction {
        match self.due_ms {
            None => {
                self.due_ms = Some(now_ms + 100);
                GestureAction::None
            }
            Some(due) if now_ms >= due && cx.state == GestureState::Began => {
                GestureAction::Activate(CustomGesturePayload::default())
            }
            Some(_) => GestureAction::Fail,
        }
    }
    fn demand(&self, now_ms: u64) -> TickDemand {
        match (self.began, self.due_ms) {
            (false, _) => TickDemand::Idle,
            (true, Some(due)) if now_ms < due => TickDemand::AfterMs((due - now_ms) as u32),
            (true, _) => TickDemand::NextFrame,
        }
    }
}

#[test]
fn a_custom_frame_demand_calls_back_only_when_due() {
    let mut d = Direct::new();
    d.engine
        .registry_mut()
        .register(|| Box::new(Delayed::default()))
        .unwrap();
    d.set(
        d.a,
        NodeGestures::new().gesture(CustomConfig {
            kind_id: Delayed::KIND,
            params: [0; 4],
            pointers: PointerFilter::DEFAULT,
        }),
    );
    d.touch(Ph::Down, 1, 5, [10.0, 10.0], d.a);
    assert_eq!(d.phases(d.a), [(0, P::Began)]);
    assert_eq!(d.engine.demand(1_000), TickDemand::NextFrame);
    d.tick(1_000);
    assert_eq!(d.engine.demand(1_050), TickDemand::AfterMs(50));
    d.tick(1_050);
    assert!(d.phases(d.a).is_empty(), "scheduled, not due: no callback");
    d.tick(1_100);
    let log = std::mem::take(&mut d.log);
    let [(_, 0, GestureEvent::Custom(c))] = log[..] else {
        panic!("{log:?}")
    };
    assert_eq!(c.common.phase, P::Active);
    assert_eq!(
        c.common.timestamp.0,
        5_000 + 100_000,
        "event time: the down plus the frame time since the first frame after it"
    );
}

#[test]
fn a_held_two_finger_tap_fails_on_time() {
    let mut f = Fx::new();
    f.one(
        f.canvas,
        GestureSpec::exclusive([
            GestureSpec::custom(TwoFingerTapRecognizer::config(200, 0.0)),
            GestureSpec::pinch(nativeview_gestures::PinchConfig::new()),
        ]),
    );
    f.touch(Down, 1, 0, 550.0, 150.0);
    f.touch(Down, 2, 10, 650.0, 150.0);
    f.take();
    f.tick(10);
    f.tick(199);
    assert!(f.phases(f.canvas).is_empty());
    f.tick(210);
    assert_eq!(f.phases(f.canvas), [(0, P::Failed)]);
}
