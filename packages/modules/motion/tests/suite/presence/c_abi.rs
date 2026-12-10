//! A declarative hook registered over the C ABI (its `AppTickHook` vtable, as a native app
//! registers it) settles presence exits in its own image's registry, the one `Presence` listens on.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use nativeview_motion::{
    is_exit_pending, on_exit_settled, write_presence_motion, EasingCurve, ExitToken, MotionPose, PresenceMotion,
    TransitionSpec,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Layout, Visual};

use crate::c_abi_declarative_runtime::CAbiRuntime;

#[test]
fn c_abi_hook_settles_exits_in_the_image_registry_once() {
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
    let calls = Arc::new(AtomicU32::new(0));
    let c = Arc::clone(&calls);
    on_exit_settled(token, move || {
        c.fetch_add(1, Ordering::SeqCst);
    });
    {
        let mut tx = src.tx();
        let exit = (MotionPose::new().opacity(0.0), TransitionSpec::all(50).easing(EasingCurve::Linear));
        write_presence_motion(&mut tx, card, PresenceMotion { exit: Some(exit), exiting: Some(token), ..PresenceMotion::default() });
        tx.commit_into(&mut changes);
    }
    rt.submit_delta(&src, &changes, &mut enc, &mut buf);
    let mut now = 0;
    for _ in 0..2 {
        now += 16;
        let _ = rt.tick_ex(0.016, now);
    }
    assert!(is_exit_pending(token), "still fading at 32 ms");
    for _ in 0..6 {
        now += 16;
        let _ = rt.tick_ex(0.016, now);
    }
    assert!(!is_exit_pending(token), "settled after the 50 ms fade");
    assert_eq!(calls.load(Ordering::SeqCst), 1, "reported once");
}
