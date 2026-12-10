//! The gesture-engine vocabulary: [`Deadline`], [`MultiDeadline`], [`GestureState`], the typed
//! samples and engine-driven arena rejection.

use nativeview_abi::{
    EventBatchBuf, EventFlags, InteractionEvent, NvGesturePhase, NvPointerExt, NvTrackpadPhase, RawPointerInput,
    RawTrackpadInput, SurfaceId, TimestampUs, NV_POINTER_TYPE_TOUCH,
};

use super::{
    CoreRecognizer as R, Deadline, GestureArenas, GestureState as S, MultiDeadline, PointerPhase, PointerSample,
    TrackpadGestureKind, TrackpadSample,
};
use crate::ext::frame::TickDemand;
use crate::tracker::{PointerKey, PointerType};

#[test]
fn deadline_arms_lazily_on_the_frame_clock() {
    let mut d = Deadline::after(300);
    assert!(d.is_pending());
    assert_eq!(d.demand(1_000), TickDemand::NextFrame, "unarmed: needs a frame to arm");
    assert!(!d.is_due(u64::MAX), "an unarmed deadline never fires");
    assert_eq!(d.take_due(u64::MAX), None);
    d.arm(1_000);
    d.arm(5_000);
    assert_eq!(d, Deadline::At { arm_ms: 1_000, fire_ms: 1_300 }, "re-arming keeps the first arm");
    assert_eq!(d.demand(1_100), TickDemand::AfterMs(200));
    assert_eq!(d.demand(1_300), TickDemand::NextFrame, "AfterMs(0) normalizes");
    assert_eq!(d.take_due(1_299), None);
    assert_eq!(d.take_due(1_350), Some(350));
    assert_eq!(d, Deadline::None);
    assert_eq!(d.demand(0), TickDemand::Idle);
    let mut far = Deadline::after(u32::MAX);
    far.arm(u64::MAX - 1);
    assert_eq!(far, Deadline::At { arm_ms: u64::MAX - 1, fire_ms: u64::MAX }, "saturates");
    let mut huge = Deadline::At { arm_ms: 0, fire_ms: u64::MAX };
    assert_eq!(huge.demand(0), TickDemand::AfterMs(u32::MAX), "clamps the wait");
    assert_eq!(huge.take_due(0), None);
}

#[test]
fn multi_deadline_tracks_ids_fires_earliest_first_and_returns_to_idle() {
    let mut t = MultiDeadline::<3>::new();
    assert!(t.is_empty() && t.demand(0).is_idle());
    assert!(t.set(10, 500) && t.set(20, 100) && t.set(30, 300));
    assert!(!t.set(40, 1), "full");
    assert!(t.set(10, 200), "an existing id is replaced, not duplicated");
    assert_eq!(t.len(), 3);
    assert_eq!(t.demand(0), TickDemand::NextFrame);
    t.arm(1_000);
    assert_eq!(t.get(10), Some(Deadline::At { arm_ms: 1_000, fire_ms: 1_200 }));
    assert_eq!(t.demand(1_050), TickDemand::AfterMs(50));
    assert_eq!(t.pop_due(1_099), None);
    // Everything due at once fires in deadline order, not slot order.
    assert_eq!(t.pop_due(2_000), Some((20, 1_000)));
    assert_eq!(t.pop_due(2_000), Some((10, 1_000)));
    assert_eq!(t.pop_due(2_000), Some((30, 1_000)));
    assert_eq!(t.pop_due(2_000), None);
    assert!(t.is_empty() && t.demand(2_000).is_idle());
    // Cancel and clear free slots for reuse.
    assert!(t.set(1, 5) && t.set(2, 5) && t.set(3, 5));
    assert!(t.cancel(2) && !t.cancel(2) && !t.cancel(99));
    assert!(t.set(4, 5), "the cancelled slot is reused");
    assert_eq!(t.get(2), None);
    t.clear();
    assert!(t.is_empty());
    // A zero-capacity table is valid and always idle.
    let mut z = MultiDeadline::<0>::default();
    assert!(!z.set(1, 1) && z.is_empty() && z.pop_due(u64::MAX).is_none());
}

#[test]
fn multi_deadline_ties_fire_lowest_slot_first() {
    let mut t = MultiDeadline::<4>::new();
    for id in [7, 3, 9] {
        assert!(t.set(id, 50));
    }
    t.arm(0);
    let order: Vec<u32> = core::iter::from_fn(|| t.pop_due(50).map(|(id, _)| id)).collect();
    assert_eq!(order, [7, 3, 9]);
}

#[test]
fn gesture_state_follows_the_six_state_machine() {
    let all = [S::Undetermined, S::Began, S::Active, S::End, S::Failed, S::Cancelled];
    let allowed = [
        (S::Undetermined, S::Began),
        (S::Undetermined, S::Failed),
        (S::Began, S::Active),
        (S::Began, S::Failed),
        (S::Began, S::Cancelled),
        (S::Active, S::End),
        (S::Active, S::Cancelled),
        (S::End, S::Undetermined),
        (S::Failed, S::Undetermined),
        (S::Cancelled, S::Undetermined),
    ];
    for from in all {
        for to in all {
            let ok = allowed.contains(&(from, to));
            assert_eq!(from.can_transition(to), ok, "{from:?} -> {to:?}");
            let mut s = from;
            assert_eq!(s.transition(to).is_some(), ok);
            assert_eq!(s, if ok { to } else { from }, "an illegal move leaves the state alone");
        }
        assert_eq!(from.phase() as u8, from as u8);
    }
    assert_eq!(S::Active.phase(), NvGesturePhase::Active);
}

#[test]
fn leaving_a_live_state_always_finalizes() {
    let mut s = S::Undetermined;
    assert_eq!(s.transition(S::Began).map(|t| t.finalize()), Some(None));
    let t = s.transition(S::Active).expect("activate");
    assert!(t.activates() && t.finalize().is_none());
    assert_eq!(s.transition(S::End).and_then(|t| t.finalize()), Some(true));
    assert_eq!(s.reset().map(|t| t.to), Some(S::Undetermined));
    assert_eq!(s.reset(), None, "only terminal states reset");
    // Failing before activation finalizes with `false`; failing before beginning does not.
    let mut f = S::Began;
    assert_eq!(f.transition(S::Failed).and_then(|t| t.finalize()), Some(false));
    let mut never = S::Undetermined;
    assert_eq!(never.transition(S::Failed).and_then(|t| t.finalize()), None);
    // `cancel` interrupts live recognizers only.
    for (from, fin) in [(S::Began, Some(false)), (S::Active, Some(false))] {
        let mut c = from;
        assert_eq!(c.cancel().and_then(|t| t.finalize()), fin);
        assert_eq!(c, S::Cancelled);
    }
    for idle in [S::Undetermined, S::End, S::Failed, S::Cancelled] {
        let mut c = idle;
        assert_eq!(c.cancel(), None);
        assert_eq!(c, idle);
    }
}

#[test]
fn samples_decode_from_validated_raw_events() {
    let mut b = EventBatchBuf::new();
    let ext = NvPointerExt { pressure: 0.5, ..NvPointerExt::default() };
    let input = RawPointerInput {
        pointer_id: 4,
        buttons: 1,
        pointer_type: NV_POINTER_TYPE_TOUCH,
        flags: EventFlags::MOD_SHIFT.with_pointer_button(0).union(EventFlags::NO_BUBBLE),
        ..RawPointerInput::at(SurfaceId::ROOT, TimestampUs(7), InteractionEvent::PointerDown, 1.0, 2.0)
    };
    b.try_push_pointer_raw_ext(input, Some(ext), &[]).expect("pointer");
    b.push_magnify_raw(RawTrackpadInput {
        surface: SurfaceId::ROOT,
        timestamp: TimestampUs(8),
        x: 5.0,
        y: 6.0,
        delta: 0.5,
        phase: NvTrackpadPhase::Changed,
        flags: EventFlags::MOD_META,
    });
    let v = b.as_validated();
    let (p, m) = (v.get(0).expect("p"), v.get(1).expect("m"));
    let ps = PointerSample::from_event(&p, true).expect("pointer sample");
    assert_eq!(ps.key, PointerKey::new(PointerType::Touch, 4));
    assert_eq!((ps.phase, ps.button, ps.buttons, ps.x, ps.y, ps.primary), (PointerPhase::Down, 0, 1, 1.0, 2.0, true));
    assert_eq!(ps.modifiers, EventFlags::MOD_SHIFT, "only modifier bits");
    assert_eq!((ps.timestamp, ps.ext.map(|e| e.pressure)), (TimestampUs(7), Some(0.5)));
    assert!(PointerSample::from_event(&m, false).is_none(), "a trackpad sample is not a pointer sample");
    let ts = TrackpadSample::from_event(&m).expect("trackpad sample");
    assert_eq!((ts.kind, ts.phase, ts.x, ts.y, ts.delta), (TrackpadGestureKind::Magnify, NvTrackpadPhase::Changed, 5.0, 6.0, 0.5));
    assert_eq!((ts.modifiers, ts.timestamp), (EventFlags::MOD_META, TimestampUs(8)));
    assert!(TrackpadSample::from_event(&p).is_none());
    assert_eq!(TrackpadGestureKind::from_interaction(InteractionEvent::Magnify), Some(TrackpadGestureKind::Magnify));
    assert_eq!(TrackpadGestureKind::from_interaction(InteractionEvent::Rotate), Some(TrackpadGestureKind::Rotate));
    assert_eq!(TrackpadGestureKind::from_interaction(InteractionEvent::Wheel), None);
    for &k in InteractionEvent::ALL {
        let phase = PointerPhase::from_interaction(k);
        assert_eq!(phase.is_some(), nativeview_abi::is_raw_pointer_kind(k), "{k:?}");
        assert!(phase.is_none_or(|p| p as u8 == k as u8));
    }
}

#[test]
fn engine_rejection_lets_the_tap_win_and_stops_the_long_press() {
    let key = PointerKey::new(PointerType::Touch, 1);
    let node = nativeview_abi::NodeId::new(2, 0);
    let mut arenas = GestureArenas::default();
    let a = arenas.begin(key, [0.0, 0.0], TimestampUs(0), 8.0, (false, true)).expect("arena");
    a.add(R::Tap, node, 0);
    a.add(R::ContextMenu, node, 1);
    a.add(R::ScrollDrag, node, 2);
    a.start_long_press(500);
    assert!(a.close().won.is_none());
    assert!(a.reject_kind(R::ScrollDrag).won.is_none(), "two members still stand");
    assert!(a.reject_kind(R::ScrollDrag).won.is_none(), "rejecting twice is a no-op");
    let d = a.reject_kind(R::ContextMenu);
    assert_eq!(d.won.map(|m| m.kind), Some(R::Tap), "the last member standing wins by default");
    assert!(!a.taken_over());
    assert!(arenas.demand(0).is_idle(), "the rejected long press no longer demands frames");
    arenas.arm(0);
    assert!(arenas.fire_due(u64::MAX).is_none());
}
