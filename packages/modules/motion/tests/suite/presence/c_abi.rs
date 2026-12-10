//! A hook installed with `nv_motion_install_declarative_hook` reports settled presence exits as
//! Direct-FFI push events into the runtime's process-wide event hub (the path that reaches
//! `Presence` when `libnv_motion` and the app are separate images), not through its own image's
//! exit registry.

use std::sync::{Arc, Mutex};

use nativeview_abi::{HostServiceId, SurfaceToken};
use nativeview_motion::{
    encode_exit_settled, is_exit_pending, on_exit_settled, write_presence_motion, EasingCurve,
    ExitToken, MotionPose, PresenceMotion, TransitionSpec, EXIT_SETTLED_EVENT, EXIT_SETTLED_SERVICE,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Layout, Visual};
use nv_runtime::direct::DirectEventHub;

use crate::c_abi_declarative_runtime::CAbiRuntime;

type Seen = Arc<Mutex<Vec<(SurfaceToken, HostServiceId, u32, Vec<u8>)>>>;

#[test]
fn c_abi_hook_reports_settled_exits_through_the_runtime_event_hub() {
    let seen: Seen = Arc::default();
    let sink = Arc::clone(&seen);
    let observer = DirectEventHub::global().add_observer_and_replay_retained(Arc::new(
        move |target, service, event, _flags, payload: &[u8]| {
            if service == EXIT_SETTLED_SERVICE {
                sink.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push((target, service, event, payload.to_vec()));
            }
        },
    ));
    let rt = CAbiRuntime::new();
    let _hook = rt.install_motion();

    let mut src = NodeStore::new();
    let mut changes = ChangeSet::default();
    let (mut enc, mut buf) = (WireEncoder::default(), Vec::new());
    let card = {
        let mut tx = src.tx();
        let card = tx.create();
        tx.set_children(NodeId::ROOT, &[card]);
        tx.edit::<Layout>(card).width(Length::points(100.0)).height(Length::points(40.0));
        tx.edit::<Visual>(card).opacity(1.0);
        tx.commit_into(&mut changes);
        card
    };
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);
    let _ = rt.tick_ex(1.0 / 60.0, 0);

    let token = ExitToken::next();
    // A listener in this image's registry: the hook must not report here.
    on_exit_settled(token, || {});
    {
        let mut tx = src.tx();
        let exit = (MotionPose::new().opacity(0.0), TransitionSpec::all(50).easing(EasingCurve::Linear));
        write_presence_motion(&mut tx, card, PresenceMotion { exit: Some(exit), exiting: Some(token), ..PresenceMotion::default() });
        tx.commit_into(&mut changes);
    }
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);
    let payload = encode_exit_settled(token).to_vec();
    let reported = |seen: &Seen| seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter().any(|e| e.3 == payload);
    let mut now = 0;
    for _ in 0..2 {
        now += 16;
        let _ = rt.tick_ex(0.016, now);
    }
    assert!(!reported(&seen), "still fading at 32 ms");
    for _ in 0..4 {
        now += 16;
        let _ = rt.tick_ex(0.016, now);
    }
    DirectEventHub::global().remove_observer(observer);
    let events = seen.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let event = events.iter().find(|e| e.3 == payload).expect("settled exit emitted into the hub");
    assert_eq!((event.0, event.2), (SurfaceToken::NULL, EXIT_SETTLED_EVENT), "broadcast settled-exit event");
    assert_eq!(events.iter().filter(|e| e.3 == payload).count(), 1, "reported once");
    assert!(is_exit_pending(token), "the hook's own image registry was not used");
    nativeview_motion::forget_exit(token);
}
