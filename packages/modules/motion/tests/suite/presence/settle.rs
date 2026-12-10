//! When a presence exit settles: the exit pose's own channels decide (an entry still running on
//! other channels neither flashes the exited values back nor delays the report).

use nativeview_abi::NodeId;
use nativeview_engine::OVERRIDE_TRANSFORM;
use nativeview_motion::{
    is_exit_pending, read_presence_motion, FadeOut, MotionPreference, NodeMotionExt, Presence, PresenceMode,
    SlideInUp,
};
use nativeview_reactive::Signal;
use nativeview_view::Node;

use super::view::Harness;

type Slot<T> = std::rc::Rc<std::cell::Cell<Option<T>>>;

/// A `Presence::show` card that slides in over 500 ms and fades out over 100 ms.
fn slide_in_fade_out() -> (Harness, Signal<bool>) {
    let cap: Slot<Signal<bool>> = Slot::default();
    let out = std::rc::Rc::clone(&cap);
    let h = Harness::new(MotionPreference::Full, move || {
        let on = Signal::new(true);
        cap.set(Some(on));
        Node::new().child(Presence::show(PresenceMode::Sync, on, || {
            Node::new()
                .entering(SlideInUp::new().duration_ms(500))
                .exiting(FadeOut::new().duration_ms(100))
        }))
    });
    let on = out.take().expect("signal");
    (h, on)
}

fn has_transform_override(h: &Harness, node: NodeId) -> bool {
    h.published_entries().iter().any(|ov| ov.node == node && ov.mask & OVERRIDE_TRANSFORM != 0)
}

#[test]
fn exit_settles_on_its_own_channels_while_the_entry_still_slides() {
    let (mut h, on) = slide_in_fade_out();
    let card = h.items()[0];
    h.tick(1.0 / 60.0);
    h.set(on, false);
    let token = read_presence_motion(h.store(), card).and_then(|p| p.exiting).expect("exiting");
    let mut last = 1.0f32;
    let mut settled_at = None;
    for frame in 1..=20 {
        h.tick(1.0 / 60.0);
        let opacity = h.published_opacity(card).expect("opacity stays overridden while exiting");
        assert!(opacity <= last + 1e-6, "frame {frame}: opacity rose from {last} to {opacity}");
        last = opacity;
        if settled_at.is_none() && !is_exit_pending(token) {
            settled_at = Some(frame);
        }
    }
    assert_eq!(last, 0.0, "the exit pose is held");
    let settled_at = settled_at.expect("exit reported");
    assert!((6..=8).contains(&settled_at), "100 ms exit reported at frame {settled_at}");
    assert!(has_transform_override(&h, card), "the 500 ms entry slide is still running");
    h.reconcile();
    assert!(h.items().is_empty(), "removed while the unrelated entry channel still moves");
}
