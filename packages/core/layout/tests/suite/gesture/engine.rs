//! An installed `GestureEngine` next to the core arena: it sees every raw sample first (with the
//! hit and the pointer's core arena), arbitrates through `GestureEngineCx` requests (cancel the
//! scroll drag, cancel the long-press menu, take the pointer over), hears about core takeovers,
//! and runs frame-clock deadlines through `gesture_demand` / `tick_gestures` — all without
//! allocating once warm.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use nativeview_abi::runtime::NvGestureSettings;
use nativeview_abi::{
    DurationMs, EventBatchBuf, GestureEventInput, GestureEventKind, InteractionEvent, NodeId, NvGesturePhase,
    TimestampUs, NV_POINTER_ID_ALL, NV_TABLE_GESTURE,
};
use nativeview_engine::ext::frame::TickDemand;
use nativeview_engine::ext::gesture::{CoreRecognizer, MultiDeadline, PointerPhase, PointerSample, TrackpadSample};
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_layout::{CoreArenaView, GestureEngine, GestureEngineCx, PointerOutcomeFlags as O};
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

use InteractionEvent::{
    ContextMenu, LostPointerCapture as Lost, PointerCancel as Cancel, PointerDown as Down, PointerMove as Move,
    PointerUp as Up, Press,
};

use super::{Fx, S};

const FINGER: PointerKey = PointerKey::new(PointerType::Touch, 3);

#[derive(Debug, Clone, Copy, PartialEq)]
enum Call {
    Settings(f32),
    Pointer { phase: PointerPhase, key: PointerKey, hit: Option<NodeId>, painted: Option<NodeId>, core: Option<CoreArenaView> },
    Trackpad(TrackpadSample, Option<NodeId>),
    Tick(u64),
    Takeover(PointerKey, Option<CoreRecognizer>),
    Reset,
}

/// What the mock engine does; shared with the test through an `Arc<Mutex<_>>`.
#[derive(Default)]
struct Plan {
    cancel_scroll_on: Option<PointerPhase>,
    take_over_on: Option<PointerPhase>,
    cancel_menu_on_down: bool,
    /// Arms a long-press-like deadline on `Down`; when it fires the engine emits a `LongPress`
    /// gesture event and takes the pointer over.
    deadline_ms: Option<u32>,
    log: Vec<Call>,
}

struct Mock {
    plan: Arc<Mutex<Plan>>,
    deadlines: MultiDeadline<4>,
    last: Option<(PointerKey, NodeId, [f32; 2], TimestampUs)>,
}

impl Mock {
    fn install(f: &mut Fx) -> Arc<Mutex<Plan>> {
        let plan = Arc::new(Mutex::new(Plan { log: Vec::with_capacity(256), ..Plan::default() }));
        f.scene.set_gesture_engine(Box::new(Self { plan: Arc::clone(&plan), deadlines: MultiDeadline::new(), last: None }));
        plan
    }
}

impl GestureEngine for Mock {
    fn set_settings(&mut self, settings: NvGestureSettings) {
        lock(&self.plan).log.push(Call::Settings(settings.touch_slop_dp));
    }

    fn on_pointer(&mut self, cx: &mut GestureEngineCx<'_>, s: &PointerSample, _out: &mut EventBatchBuf) {
        let mut plan = lock(&self.plan);
        plan.log.push(Call::Pointer { phase: s.phase, key: s.key, hit: cx.hit, painted: cx.painted, core: cx.core_arena(s.key) });
        assert_eq!((cx.viewport.width, cx.viewport.height), (800.0, 600.0), "the engine sees the surface viewport");
        if plan.cancel_scroll_on == Some(s.phase) {
            cx.request_cancel_scroll();
        }
        if plan.take_over_on == Some(s.phase) {
            cx.request_take_over(s.key, s.timestamp);
        }
        if s.phase == PointerPhase::Down {
            if plan.cancel_menu_on_down {
                cx.request_cancel_context_menu(s.key);
            }
            if let (Some(ms), Some(hit)) = (plan.deadline_ms, cx.hit) {
                let _ = self.deadlines.set(s.key.id, ms);
                self.last = Some((s.key, hit, [s.x, s.y], s.timestamp));
            }
        }
        if matches!(s.phase, PointerPhase::Up | PointerPhase::Cancel) {
            let _ = self.deadlines.cancel(s.key.id);
        }
    }

    fn on_trackpad(&mut self, cx: &mut GestureEngineCx<'_>, s: &TrackpadSample, out: &mut EventBatchBuf) {
        lock(&self.plan).log.push(Call::Trackpad(*s, cx.hit));
        if let Some(node) = cx.hit {
            let input = GestureEventInput {
                surface: cx.surface,
                node,
                timestamp: s.timestamp,
                kind: GestureEventKind::Pinch,
                slot: 0,
                phase: NvGesturePhase::Update,
                pointer_count: 2,
                x: s.x,
                y: s.y,
                words: [s.delta.to_bits(), 0, 0],
                flags: s.modifiers,
            };
            out.try_push_gesture(input, None).expect("gesture event");
        }
    }

    fn tick(&mut self, cx: &mut GestureEngineCx<'_>, now_ms: u64, out: &mut EventBatchBuf) {
        lock(&self.plan).log.push(Call::Tick(now_ms));
        self.deadlines.arm(now_ms);
        while let Some((_, elapsed)) = self.deadlines.pop_due(now_ms) {
            let Some((key, node, [x, y], ts)) = self.last else { continue };
            let ts = TimestampUs(ts.0 + elapsed * 1_000);
            let input = GestureEventInput {
                surface: cx.surface,
                node,
                timestamp: ts,
                kind: GestureEventKind::LongPress,
                slot: 1,
                phase: NvGesturePhase::Active,
                pointer_count: 1,
                x,
                y,
                words: [elapsed as u32, 2, 0],
                flags: nativeview_abi::EventFlags::EMPTY,
            };
            out.try_push_gesture(input, None).expect("gesture event");
            cx.request_cancel_context_menu(key);
            cx.request_take_over(key, ts);
        }
    }

    fn demand(&self, now_ms: u64) -> TickDemand {
        self.deadlines.demand(now_ms)
    }

    fn on_core_takeover(&mut self, key: PointerKey, by: Option<CoreRecognizer>) {
        lock(&self.plan).log.push(Call::Takeover(key, by));
    }

    fn reset(&mut self) {
        lock(&self.plan).log.push(Call::Reset);
        self.deadlines = MultiDeadline::new();
        self.last = None;
    }
}

/// The plan, also after a failed assertion elsewhere poisoned it.
fn lock(plan: &Mutex<Plan>) -> MutexGuard<'_, Plan> {
    plan.lock().unwrap_or_else(PoisonError::into_inner)
}

fn drain(plan: &Arc<Mutex<Plan>>) -> Vec<Call> {
    std::mem::take(&mut lock(plan).log)
}

fn pointer_phases(calls: &[Call]) -> Vec<PointerPhase> {
    calls.iter().filter_map(|c| if let Call::Pointer { phase, .. } = c { Some(*phase) } else { None }).collect()
}

#[test]
fn settings_reach_the_engine_on_install_and_on_every_change() {
    let mut f = Fx::new();
    f.scene.set_gesture_settings(NvGestureSettings { touch_slop_dp: 12.0, ..NvGestureSettings::default() });
    let plan = Mock::install(&mut f);
    assert_eq!(drain(&plan), [Call::Settings(12.0)], "install hands over the settings in effect");
    f.scene.set_gesture_settings(NvGestureSettings::default());
    assert_eq!(drain(&plan), [Call::Settings(8.0)], "resolved against the policy");
    assert!(f.scene.clear_gesture_engine().is_some());
    f.scene.set_gesture_settings(NvGestureSettings::default());
    assert!(drain(&plan).is_empty(), "a cleared engine hears nothing");
    assert!(f.scene.gesture_engine().is_none());
}

#[test]
fn the_engine_sees_every_sample_first_with_its_hit_and_core_arena() {
    let mut f = Fx::new();
    let plan = Mock::install(&mut f);
    drain(&plan);
    f.touch(Down, 0, 50.0, 50.0);
    f.touch(Move, 16, 52.0, 52.0);
    f.touch(Up, 32, 52.0, 52.0);
    assert!(f.kinds().contains(&(Some(Press), f.button)), "the core path is unchanged: {:?}", f.kinds());
    let calls = drain(&plan);
    assert_eq!(pointer_phases(&calls), [PointerPhase::Down, PointerPhase::Move, PointerPhase::Up]);
    let Call::Pointer { key, hit, painted, core, .. } = calls[0] else { panic!("{calls:?}") };
    assert_eq!((key, hit, core), (FINGER, Some(f.button), None), "the down runs before the core opens its arena");
    assert_eq!(painted, Some(f.button));
    assert!(matches!(calls[1], Call::Pointer { painted: None, .. }), "only a down carries the painted node");
    let Call::Pointer { core: Some(view), .. } = calls[1] else { panic!("{calls:?}") };
    assert!(view.scroll_pending && !view.scrolling && !view.taken_over && !view.context_menu_pending);
    assert_eq!(view.scroll_axes, (true, true), "the list's effective touch-action");
    // A window blur reaches the engine as a cancel of every pointer.
    f.touch(Down, 100, 50.0, 50.0);
    drain(&plan);
    f.send(Cancel, nativeview_abi::NV_POINTER_TYPE_TOUCH, NV_POINTER_ID_ALL, 110, 0.0, 0.0);
    let calls = drain(&plan);
    assert!(matches!(calls[..], [Call::Pointer { phase: PointerPhase::Cancel, key: PointerKey { id: NV_POINTER_ID_ALL, .. }, .. }]), "{calls:?}");
}

#[test]
fn every_down_reports_its_painted_node_to_the_engine() {
    let mut f = Fx::new();
    let plan = Mock::install(&mut f);
    f.touch(Down, 0, 50.0, 50.0);
    drain(&plan);
    // A second finger is no primary contact, yet the engine still learns what it landed on (a
    // gesture node needs no interaction listener); the press-focus `painted` stays primary-only.
    let r = f.send(Down, nativeview_abi::NV_POINTER_TYPE_TOUCH, 4, 10, 150.0, 350.0);
    assert_eq!(r.painted, None, "hosts focus on primary presses only");
    let calls = drain(&plan);
    assert!(matches!(calls[..], [Call::Pointer { phase: PointerPhase::Down, painted: Some(n), .. }] if n == f.panx), "{calls:?}");
}

#[test]
fn cancel_scroll_keeps_a_vertical_drag_with_the_app() {
    let mut f = Fx::new();
    let plan = Mock::install(&mut f);
    lock(&plan).cancel_scroll_on = Some(PointerPhase::Move);
    f.touch(Down, 0, 50.0, 80.0);
    let r = f.touch(Move, 16, 50.0, 60.0);
    assert!(!r.outcome.contains(O::CONSUMED) && !r.scrolled, "{r:?}");
    assert_eq!(f.kinds(), [(Some(Move), f.button)], "no pointercancel: the scroll drag rejected");
    f.touch(Move, 32, 50.0, 20.0);
    assert_eq!(f.offset(f.list), (0.0, 0.0));
    f.touch(Up, 48, 50.0, 20.0);
    assert!(!f.kinds().iter().any(|k| k.0 == Some(Press)), "past the slop it is no tap: {:?}", f.kinds());
    assert!(!drain(&plan).iter().any(|c| matches!(c, Call::Takeover(..))));
}

#[test]
fn cancel_scroll_ends_a_running_scroll_drag_without_momentum() {
    let mut f = Fx::new();
    let plan = Mock::install(&mut f);
    f.touch(Down, 0, 50.0, 80.0);
    f.touch(Move, 16, 50.0, 60.0);
    f.touch(Move, 32, 50.0, 40.0);
    assert_eq!(f.offset(f.list), (0.0, 32.0));
    assert!(drain(&plan).contains(&Call::Takeover(FINGER, Some(CoreRecognizer::ScrollDrag))));
    // A second finger lands (a pinch starts): the engine stops the scroll.
    lock(&plan).cancel_scroll_on = Some(PointerPhase::Down);
    f.send(Down, nativeview_abi::NV_POINTER_TYPE_TOUCH, 4, 40, 200.0, 300.0);
    let r = f.touch(Move, 48, 50.0, 0.0);
    assert!(r.outcome.contains(O::CONSUMED), "the app already lost the first finger: {r:?}");
    assert!(f.kinds().is_empty(), "{:?}", f.kinds());
    assert_eq!(f.offset(f.list), (0.0, 32.0), "the cancelled drag no longer scrolls");
    let r = f.touch(Up, 64, 50.0, 0.0);
    assert!(!r.animating, "cancelled: no fling");
    assert_eq!(f.offset(f.list), (0.0, 32.0));
}

#[test]
fn take_over_cancels_the_app_pointer_and_drops_the_core_arena() {
    let mut f = Fx::new();
    let plan = Mock::install(&mut f);
    lock(&plan).take_over_on = Some(PointerPhase::Move);
    f.touch(Down, 0, 50.0, 80.0);
    assert!(f.active(f.button));
    let r = f.touch(Move, 16, 50.0, 78.0);
    assert!(r.outcome.contains(O::CONSUMED), "{r:?}");
    assert_eq!(f.kinds(), [(Some(Cancel), f.button), (Some(Lost), f.button)], "the engine owns the move that took it");
    assert!(!f.active(f.button));
    lock(&plan).take_over_on = None;
    drain(&plan);
    // Past the slop the (dropped) core scroll drag never starts; the engine keeps every sample.
    let r = f.touch(Move, 32, 50.0, 20.0);
    assert!(r.outcome.contains(O::CONSUMED) && f.kinds().is_empty(), "{:?}", f.kinds());
    assert_eq!(f.offset(f.list), (0.0, 0.0));
    f.touch(Up, 48, 50.0, 20.0);
    assert!(f.kinds().is_empty(), "no Press: {:?}", f.kinds());
    let calls = drain(&plan);
    assert_eq!(pointer_phases(&calls), [PointerPhase::Move, PointerPhase::Up]);
    assert!(!calls.iter().any(|c| matches!(c, Call::Takeover(..))), "its own takeover is not reported back");
    // The contact ended: the next one is the app's again.
    f.touch(Down, 500, 50.0, 50.0);
    f.touch(Up, 510, 50.0, 50.0);
    assert!(f.kinds().contains(&(Some(Press), f.button)));
}

#[test]
fn cancel_context_menu_beats_the_core_long_press() {
    let mut f = Fx::new();
    let plan = Mock::install(&mut f);
    lock(&plan).cancel_menu_on_down = true;
    f.touch(Down, 0, 50.0, 250.0);
    assert!(f.scene.gesture_demand(0).is_idle(), "the rejected long press demands no frames");
    f.tick(1_000);
    f.tick(2_000);
    assert!(!f.kinds().iter().any(|k| k.0 == Some(ContextMenu)), "{:?}", f.kinds());
    f.touch(Up, 2_000, 50.0, 250.0);
    assert!(f.kinds().contains(&(Some(Press), f.menu)), "the tap won by default: {:?}", f.kinds());
}

#[test]
fn core_and_host_takeovers_are_reported_to_the_engine() {
    let mut f = Fx::new();
    let plan = Mock::install(&mut f);
    f.touch(Down, 0, 50.0, 250.0);
    f.tick(0);
    f.tick(600);
    assert!(f.kinds().contains(&(Some(ContextMenu), f.menu)), "{:?}", f.kinds());
    assert!(drain(&plan).contains(&Call::Takeover(FINGER, Some(CoreRecognizer::ContextMenu))));
    f.touch(Up, 700, 50.0, 250.0);
    f.touch(Down, 1_000, 50.0, 50.0);
    drain(&plan);
    let r = f.scene.take_over_pointer(&f.store, FINGER, S, TimestampUs(1_010_000), &mut f.out);
    assert!(r.outcome.contains(O::CONSUMED));
    assert_eq!(drain(&plan), [Call::Takeover(FINGER, None)], "a host drag and drop");
    f.touch(Up, 1_020, 50.0, 50.0);
    // A host drag started on a long-press target drops the pending menu with the core arena.
    f.touch(Down, 2_000, 50.0, 250.0);
    f.tick(2_000);
    f.out.clear();
    f.scene.take_over_pointer(&f.store, FINGER, S, TimestampUs(2_100_000), &mut f.out);
    assert!(f.scene.gesture_demand(2_100).is_idle(), "no pending long press");
    f.tick(3_000);
    assert!(!f.kinds().iter().any(|k| k.0 == Some(ContextMenu)), "{:?}", f.kinds());
}

#[test]
fn a_take_over_on_the_slop_move_beats_the_core_scroll_drag() {
    let mut f = Fx::new();
    let plan = Mock::install(&mut f);
    f.touch(Down, 0, 50.0, 80.0);
    drain(&plan);
    lock(&plan).take_over_on = Some(PointerPhase::Move);
    // 20 dp past an 8 dp slop inside the vertical list: the core scroll drag would win here.
    let r = f.touch(Move, 16, 50.0, 60.0);
    assert!(r.outcome.contains(O::CONSUMED) && !r.scrolled && !r.animating, "{r:?}");
    assert_eq!(f.offset(f.list), (0.0, 0.0), "not even one frame of scroll");
    assert_eq!(f.kinds(), [(Some(Cancel), f.button), (Some(Lost), f.button)]);
    assert!(f.scrolls().is_empty());
    lock(&plan).take_over_on = None;
    f.touch(Move, 32, 50.0, 20.0);
    assert_eq!(f.offset(f.list), (0.0, 0.0));
    f.touch(Up, 48, 50.0, 20.0);
    assert!(f.kinds().is_empty(), "{:?}", f.kinds());
    assert!(!drain(&plan).iter().any(|c| matches!(c, Call::Takeover(..))), "the core never won: nothing to report");
}

#[test]
fn a_take_over_on_the_release_suppresses_the_press() {
    let mut f = Fx::new();
    let plan = Mock::install(&mut f);
    lock(&plan).take_over_on = Some(PointerPhase::Up);
    f.touch(Down, 0, 50.0, 50.0);
    assert!(f.active(f.button));
    let r = f.touch(Up, 10, 50.0, 50.0);
    assert!(r.outcome.contains(O::CONSUMED), "{r:?}");
    assert_eq!(f.kinds(), [(Some(Cancel), f.button), (Some(Lost), f.button)], "no Up, no Press");
    assert!(!f.active(f.button));
    // The release ended the contact: the next one is the app's again.
    lock(&plan).take_over_on = None;
    f.touch(Down, 500, 50.0, 50.0);
    f.touch(Up, 510, 50.0, 50.0);
    assert!(f.kinds().contains(&(Some(Press), f.button)), "{:?}", f.kinds());
}

#[test]
fn the_engine_never_sees_a_contact_the_modal_barrier_blocked() {
    let mut f = Fx::new();
    let plan = Mock::install(&mut f);
    f.open_modal();
    drain(&plan);
    assert_eq!(f.touch(Down, 0, 50.0, 50.0).outcome, O::MODAL_BARRIER);
    assert_eq!(f.touch(Move, 16, 50.0, 30.0).outcome, O::MODAL_BARRIER);
    assert_eq!(f.touch(Up, 32, 50.0, 30.0).outcome, O::MODAL_BARRIER);
    assert!(drain(&plan).is_empty(), "the blocked contact's samples stay away from the engine");
    f.touch(Down, 100, 650.0, 450.0);
    f.touch(Up, 110, 650.0, 450.0);
    assert_eq!(pointer_phases(&drain(&plan)), [PointerPhase::Down, PointerPhase::Up], "inside the modal it does");
}

#[test]
fn a_second_contact_or_button_behind_a_modal_never_reaches_the_engine() {
    let mut f = Fx::new();
    let plan = Mock::install(&mut f);
    f.open_modal();
    // The primary finger lands inside the modal; a second finger behind it is barred.
    f.touch(Down, 0, 650.0, 450.0);
    drain(&plan);
    let r = f.send(Down, nativeview_abi::NV_POINTER_TYPE_TOUCH, 4, 10, 150.0, 350.0);
    assert_eq!(r.outcome, O::MODAL_BARRIER, "the second finger is barred like a primary one");
    f.send(Move, nativeview_abi::NV_POINTER_TYPE_TOUCH, 4, 20, 150.0, 300.0);
    f.send(Up, nativeview_abi::NV_POINTER_TYPE_TOUCH, 4, 30, 150.0, 300.0);
    assert!(drain(&plan).is_empty(), "no sample of the barred finger reaches the engine");
    f.touch(Up, 40, 650.0, 450.0);
    drain(&plan);
    // A middle click behind the modal is barred as well; inside the modal it reaches the engine.
    let mouse = nativeview_abi::NV_POINTER_TYPE_MOUSE;
    assert_eq!(f.send_button(Down, mouse, 1, 1, 100, 50.0, 50.0).outcome, O::MODAL_BARRIER);
    f.send_button(Up, mouse, 1, 1, 110, 50.0, 50.0);
    assert!(drain(&plan).is_empty(), "the barred middle click stays away from the engine");
    f.send_button(Down, mouse, 1, 1, 200, 650.0, 450.0);
    f.send_button(Up, mouse, 1, 1, 210, 650.0, 450.0);
    assert_eq!(pointer_phases(&drain(&plan)), [PointerPhase::Down, PointerPhase::Up], "inside the modal it does");
}

#[test]
fn reset_clears_the_engine_with_the_scene() {
    let mut f = Fx::new();
    let plan = Mock::install(&mut f);
    lock(&plan).deadline_ms = Some(300);
    f.touch(Down, 0, 50.0, 50.0);
    f.tick(0);
    assert!(!f.scene.gesture_demand(100).is_idle());
    drain(&plan);
    f.scene.reset();
    assert_eq!(drain(&plan), [Call::Reset]);
    assert!(f.scene.gesture_demand(1_000).is_idle(), "no deadline survives the reset");
    f.tick(1_000);
    assert!(f.out.is_empty(), "nothing fires after the reset");
}

#[test]
fn an_engine_deadline_due_with_the_core_long_press_goes_first() {
    let mut f = Fx::new();
    let plan = Mock::install(&mut f);
    let long_press = u64::from(f.scene.gesture_settings().long_press_ms.0);
    lock(&plan).deadline_ms = Some(long_press as u32);
    f.touch(Down, 0, 50.0, 250.0);
    f.tick(1_000);
    drain(&plan);
    let r = f.tick(1_000 + long_press);
    assert!(r.outcome.contains(O::CONSUMED), "{r:?}");
    let v = f.out.as_validated();
    assert!(v.iter().any(|e| e.gesture_event() == Some(GestureEventKind::LongPress)));
    assert!(!f.kinds().iter().any(|k| k.0 == Some(ContextMenu)), "the core menu lost: {:?}", f.kinds());
    assert!(!drain(&plan).iter().any(|c| matches!(c, Call::Takeover(..))), "no core takeover to report");
}

#[test]
fn engine_deadlines_drive_the_frame_clock_and_take_the_pointer_over() {
    let mut f = Fx::new();
    let plan = Mock::install(&mut f);
    lock(&plan).deadline_ms = Some(300);
    assert!(f.scene.gesture_demand(0).is_idle());
    f.touch(Down, 0, 50.0, 50.0);
    assert_eq!(f.scene.gesture_demand(0), TickDemand::NextFrame, "the engine deadline needs a frame to arm");
    f.tick(1_000);
    assert_eq!(f.scene.gesture_demand(1_100), TickDemand::AfterMs(200));
    let r = f.tick(1_300);
    assert!(r.outcome.contains(O::CONSUMED), "{r:?}");
    let v = f.out.as_validated();
    let gesture = v.iter().find(|e| e.table() == NV_TABLE_GESTURE).expect("LongPress gesture event");
    assert_eq!((gesture.gesture_event(), gesture.node(), gesture.gesture_slot()), (Some(GestureEventKind::LongPress), f.button, Some(1)));
    assert_eq!(gesture.timestamp(), TimestampUs(300_000), "event clock advanced by the frame-clock wait");
    assert_eq!(f.kinds(), [(Some(Cancel), f.button), (Some(Lost), f.button)], "the app's pointer is cancelled");
    assert!(f.scene.gesture_demand(1_300).is_idle());
    f.touch(Up, 1_400, 50.0, 50.0);
    assert!(f.kinds().is_empty(), "no Press after the takeover: {:?}", f.kinds());
    assert!(drain(&plan).iter().any(|c| matches!(c, Call::Tick(1_300))));
}

#[test]
fn warm_engine_cycles_do_not_allocate() {
    let mut f = Fx::new();
    let plan = Mock::install(&mut f);
    lock(&plan).deadline_ms = Some(100);
    f.scene.set_gesture_settings(NvGestureSettings { long_press_ms: DurationMs(400), ..NvGestureSettings::default() });
    let cycle = |f: &mut Fx, t: u64| {
        // Tap, scroll drag, engine long press and a trackpad pinch.
        f.touch(Down, t, 50.0, 50.0);
        f.touch(Up, t + 10, 50.0, 50.0);
        f.touch(Down, t + 100, 50.0, 80.0);
        f.touch(Move, t + 116, 50.0, 60.0);
        f.touch(Up, t + 132, 50.0, 60.0);
        f.touch(Down, t + 200, 50.0, 250.0);
        f.tick(t + 200);
        f.tick(t + 400);
        f.touch(Up, t + 450, 50.0, 250.0);
        f.trackpad(InteractionEvent::Magnify, t + 500, 50.0, 250.0, 1.1, nativeview_abi::NvTrackpadPhase::Changed);
        lock(&plan).log.clear();
    };
    for i in 0..3 {
        cycle(&mut f, i * 1_000);
    }
    let ((), allocs) = count_allocs(|| {
        for i in 3..11 {
            cycle(&mut f, i * 1_000);
        }
    });
    assert_counts_only_this_thread();
    assert_eq!(allocs, 0, "warm cycles through an installed engine allocate");
}
