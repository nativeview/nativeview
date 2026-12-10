//! Raw trackpad `Magnify` / `Rotate` samples through `LaidOutScene::resolve_trackpad`: hit-tested
//! at the focal point, delivered to listening hits (bubbling) as targeted interaction events,
//! never mistaken for pointer samples, and allocation-free once warm.

use nativeview_abi::{
    EventBatchBuf, EventFlags, EventSet, InteractionEvent, NvTrackpadPhase, RawTrackpadInput, TimestampUs,
};
use nativeview_layout::PointerOutcomeFlags as O;
use nativeview_test_support::{assert_counts_only_this_thread, count_allocs};

use InteractionEvent::{Magnify, Rotate};

use super::{Fx, S};

#[test]
fn a_listening_hit_receives_the_targeted_sample() {
    let mut f = Fx::new();
    let r = f.trackpad(Magnify, 5, 50.0, 250.0, 1.25, NvTrackpadPhase::Began).expect("raw trackpad sample");
    assert!(r.outcome.contains(O::TARGETED) && !r.truncated && !r.changed, "{r:?}");
    let v = f.out.as_validated();
    assert_eq!(v.len(), 1);
    let ev = v.get(0).expect("magnify");
    assert_eq!((ev.interaction(), ev.node()), (Some(Magnify), f.menu));
    assert!(!ev.is_raw_pointer() && !ev.is_raw_trackpad());
    assert_eq!((ev.x(), ev.y(), ev.trackpad_scale_delta(), ev.trackpad_phase()), (50.0, 250.0, Some(1.25), Some(NvTrackpadPhase::Began)));
    assert_eq!(ev.timestamp(), TimestampUs(5_000));
    let r = f.trackpad(Rotate, 6, 450.0, 50.0, -0.25, NvTrackpadPhase::Ended).expect("raw trackpad sample");
    assert!(r.outcome.contains(O::TARGETED));
    let ev = f.out.as_validated().get(0).expect("rotate");
    assert_eq!((ev.interaction(), ev.node(), ev.trackpad_rotation_delta()), (Some(Rotate), f.outside, Some(-0.25)));
}

#[test]
fn a_hit_nobody_listens_on_gets_nothing_unless_an_interceptor_asks() {
    let mut f = Fx::new();
    // The button listens for presses only; neither it nor its ancestors listen for Magnify.
    let r = f.trackpad(Magnify, 1, 50.0, 50.0, 1.1, NvTrackpadPhase::Changed).expect("raw trackpad sample");
    assert!(!r.outcome.contains(O::TARGETED) && f.out.is_empty(), "{r:?}");
    // Empty space: no hit at all.
    let r = f.trackpad(Rotate, 2, 700.0, 500.0, 0.1, NvTrackpadPhase::Changed).expect("raw trackpad sample");
    assert!(r.outcome.is_empty() && f.out.is_empty() && r.painted.is_some(), "{r:?}");
    // A pre-dispatch interceptor watching Magnify gets the button's sample anyway.
    f.raw.clear();
    f.out.clear();
    let input = RawTrackpadInput { surface: S, timestamp: TimestampUs(3_000), x: 50.0, y: 50.0, delta: 0.9, phase: NvTrackpadPhase::Ended, flags: EventFlags::MOD_META };
    f.raw.push_magnify_raw(input);
    let ev = f.raw.as_validated().get(0).expect("raw");
    let r = f.scene.resolve_trackpad(&f.store, &ev, EventSet::EMPTY.with(Magnify), &mut f.out).expect("resolved");
    assert!(r.outcome.contains(O::TARGETED));
    let got = f.out.as_validated().get(0).expect("magnify");
    assert_eq!((got.node(), got.meta()), (f.button, true));
}

#[test]
fn trackpad_and_pointer_stages_never_take_each_others_samples() {
    let mut f = Fx::new();
    let mut raw = EventBatchBuf::new();
    raw.push_rotate_raw(RawTrackpadInput { surface: S, timestamp: TimestampUs(1), x: 50.0, y: 250.0, delta: 0.5, phase: NvTrackpadPhase::Began, flags: EventFlags::EMPTY });
    let ev = raw.as_validated().get(0).expect("raw");
    assert!(f.scene.resolve_pointer(&f.store, &ev, &mut f.out).is_none(), "the pointer stage ignores trackpad samples");
    assert!(f.out.is_empty());
    f.touch(InteractionEvent::PointerDown, 0, 50.0, 50.0);
    raw.clear();
    raw.push_pointer_raw(nativeview_abi::RawPointerInput::at(S, TimestampUs(2), InteractionEvent::PointerUp, 50.0, 50.0));
    let ev = raw.as_validated().get(0).expect("raw");
    assert!(f.scene.resolve_trackpad(&f.store, &ev, EventSet::EMPTY, &mut f.out).is_none(), "the trackpad stage ignores pointers");
    // A targeted (already resolved) sample is not raw: nothing to resolve.
    raw.clear();
    let mut resolved = EventBatchBuf::new();
    raw.push_magnify_raw(RawTrackpadInput { surface: S, timestamp: TimestampUs(3), x: 1.0, y: 1.0, delta: 2.0, phase: NvTrackpadPhase::Began, flags: EventFlags::EMPTY });
    let ev = raw.as_validated().get(0).expect("raw");
    resolved.try_push_resolved_trackpad(&ev, f.menu, EventFlags::EMPTY).expect("resolved");
    let ev = resolved.as_validated().get(0).expect("targeted");
    assert!(f.scene.resolve_trackpad(&f.store, &ev, EventSet::EMPTY, &mut f.out).is_none());
}

#[test]
fn a_trackpad_gesture_leaves_running_touch_contacts_alone() {
    let mut f = Fx::new();
    f.touch(InteractionEvent::PointerDown, 0, 50.0, 80.0);
    f.touch(InteractionEvent::PointerMove, 16, 50.0, 60.0);
    assert_eq!(f.offset(f.list), (0.0, 12.0));
    f.trackpad(Magnify, 20, 50.0, 250.0, 1.5, NvTrackpadPhase::Began).expect("raw trackpad sample");
    f.touch(InteractionEvent::PointerMove, 32, 50.0, 40.0);
    assert_eq!(f.offset(f.list), (0.0, 32.0), "without an engine a trackpad sample arbitrates nothing");
    f.touch(InteractionEvent::PointerUp, 48, 50.0, 40.0);
}

#[test]
fn a_sample_outside_the_topmost_modal_reaches_nothing() {
    let mut f = Fx::new();
    let modal = f.open_modal();
    let r = f.trackpad(Magnify, 1, 50.0, 250.0, 1.25, NvTrackpadPhase::Began).expect("raw trackpad sample");
    assert_eq!(r.outcome, O::MODAL_BARRIER, "{r:?}");
    assert!(f.out.is_empty() && r.painted.is_none());
    let r = f.trackpad(Rotate, 2, 650.0, 450.0, 0.5, NvTrackpadPhase::Began).expect("raw trackpad sample");
    assert!(r.outcome.contains(O::TARGETED), "inside the modal: {r:?}");
    assert_eq!(f.out.as_validated().get(0).map(|e| e.node()), Some(modal));
}

#[test]
fn warm_trackpad_samples_do_not_allocate() {
    let mut f = Fx::new();
    let cycle = |f: &mut Fx, t: u64| {
        for (i, phase) in [NvTrackpadPhase::Began, NvTrackpadPhase::Changed, NvTrackpadPhase::Ended].into_iter().enumerate() {
            f.trackpad(Magnify, t + i as u64, 50.0, 250.0, 1.01, phase);
            f.trackpad(Rotate, t + i as u64, 450.0, 50.0, 0.02, phase);
            f.trackpad(Magnify, t + i as u64, 50.0, 50.0, 1.01, phase);
        }
    };
    cycle(&mut f, 0);
    let ((), allocs) = count_allocs(|| {
        for i in 1..50 {
            cycle(&mut f, i * 10);
        }
    });
    assert_counts_only_this_thread();
    assert_eq!(allocs, 0, "warm trackpad resolution allocates");
}
