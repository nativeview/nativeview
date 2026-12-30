//! winit touch through the core pointer stage: implicit capture per contact, a second finger
//! never steals `:active` or the `Press`, cancel releases only its own contact, and window blur
//! cancels every pointer.

use nativeview_abi::{ColorRgba, InteractionEvent, NodeId, SurfaceId};
use nativeview_backend_skia::InteractionState;
use nativeview_engine::tracker::{PointerKey, PointerType};
use nativeview_engine::Viewport;

use super::focus_tests::PointerAndFocusApp;
use super::TouchPhase::{Cancelled, Ended, Moved, Started};
use crate::DesktopSession;

fn session() -> DesktopSession<PointerAndFocusApp> {
    let vp = Viewport { width: 300.0, height: 240.0, scale_factor: 1.0 };
    let mut s = DesktopSession::new(PointerAndFocusApp::new(), SurfaceId::ROOT, vp, ColorRgba::BLACK, false);
    s.render_and_rasterize().unwrap();
    s
}

fn has(s: &DesktopSession<PointerAndFocusApp>, id: NodeId, ev: InteractionEvent) -> bool {
    s.app().log.iter().any(|&(n, e, _, _)| n == id && e == ev)
}

#[test]
fn touches_capture_implicitly_and_only_the_primary_presses() {
    let mut s = session();
    let (n10, n11) = (NodeId::new(10, 0), NodeId::new(11, 0));
    let (r10, r11) = (s.layout_of(n10).unwrap(), s.layout_of(n11).unwrap());
    let (x10, y10) = (r10.x + 20.0, r10.y + 15.0);
    let (x11, y11) = (r11.x + 20.0, r11.y + 15.0);

    s.handle_touch_logical(Started, 7, x10, y10, Some(0.4)).unwrap();
    let tracker = s.backend().interaction_tracker();
    assert_eq!(tracker.pointers().capture_of(PointerKey::new(PointerType::Touch, 7)), Some(n10));
    assert!(s.backend().interaction_state(n10).contains(InteractionState::ACTIVE));
    assert!(!s.backend().interaction_state(n10).contains(InteractionState::HOVER), "no sticky touch hover");
    assert_eq!(s.backend().focused_node(), Some(n10), "the primary contact's press moves focus");
    assert!(has(&s, n10, InteractionEvent::Focus));

    // A second finger on the slider: its own (declarative) capture, no :active steal.
    s.handle_touch_logical(Started, 8, x11, y11, None).unwrap();
    assert_eq!(s.backend().interaction_tracker().pointers().len(), 2);
    assert!(s.backend().interaction_state(n10).contains(InteractionState::ACTIVE));
    assert!(!s.backend().interaction_state(n11).contains(InteractionState::ACTIVE));
    s.handle_touch_logical(Moved, 8, 280.0, 230.0, None).unwrap();
    assert!(s.app().log.iter().any(|&(n, e, cap, bubbles)| n == n11 && e == InteractionEvent::PointerMove && cap && !bubbles));

    // Cancelling finger 8 releases only its capture.
    s.handle_touch_logical(Cancelled, 8, 280.0, 230.0, None).unwrap();
    assert!(has(&s, n11, InteractionEvent::PointerCancel));
    assert_eq!(s.backend().interaction_tracker().pointers().len(), 1);

    s.app_mut().log.clear();
    s.handle_touch_logical(Ended, 7, x10, y10, None).unwrap();
    assert!(has(&s, n10, InteractionEvent::PointerUp));
    assert!(has(&s, n10, InteractionEvent::Press));
    assert!(s.backend().interaction_tracker().pointers().is_empty());

    // W3C `buttons`: 1 while a contact is down, 0 on its release (never the mouse's buttons).
    let buttons: Vec<_> = s.app().pointer_buttons_log.iter().filter(|r| r.0 == n10 || r.0 == n11).map(|r| (r.1, r.3)).collect();
    assert!(buttons.contains(&(InteractionEvent::PointerDown, 1)), "{buttons:?}");
    assert!(buttons.contains(&(InteractionEvent::PointerMove, 1)), "{buttons:?}");
    assert!(buttons.contains(&(InteractionEvent::PointerUp, 0)), "{buttons:?}");
    assert!(buttons.iter().all(|&(k, b)| b == u16::from(k != InteractionEvent::PointerUp)), "{buttons:?}");
}

#[test]
fn window_blur_cancels_every_touch() {
    let mut s = session();
    let n10 = NodeId::new(10, 0);
    let r10 = s.layout_of(n10).unwrap();
    s.handle_touch_logical(Started, 1, r10.x + 5.0, r10.y + 5.0, None).unwrap();
    s.handle_touch_logical(Started, 2, r10.x + 50.0, r10.y + 5.0, None).unwrap();
    s.handle_window_unfocus().unwrap();
    assert!(s.backend().interaction_tracker().pointers().is_empty());
    assert!(!s.backend().interaction_state(n10).contains(InteractionState::ACTIVE));
}

/// The request is made by a frame job during reconciliation, after the last input
/// dispatch. It must reach the scene even if the finger never moves again.
#[test]
fn a_frame_job_claims_a_stationary_touch_before_the_desktop_menu() {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use nativeview_abi::{DurationUs, TimestampUs};
    use nativeview_style::TypedStyle;
    use nativeview_view::{FrameJob, FrameShare, FrameStep, MountCx, Node, register_frame_job};
    use crate::ReactiveSkiaApp;

    struct Pickup(Rc<Cell<Option<(PointerKey, NodeId)>>>);
    impl FrameJob for Pickup {
        fn share(&self) -> FrameShare {
            FrameShare { budget_us: DurationUs(1_000), max_steps: 1 }
        }
        fn step(&self, cx: &mut MountCx<'_>) -> FrameStep {
            let (pointer, owner) = self.0.take().expect("press");
            assert!(cx.claim_implicit_pointer(pointer, owner));
            FrameStep::Done
        }
    }

    let log = Rc::new(RefCell::new(Vec::new()));
    let output = Rc::clone(&log);
    let app = ReactiveSkiaApp::from_reactive_view(SurfaceId::ROOT, move || {
        let pending = Rc::new(Cell::new(None));
        let pickup = register_frame_job(Pickup(Rc::clone(&pending))).expect("frame queue");
        let (menu, cancel) = (Rc::clone(&output), Rc::clone(&output));
        let size = || TypedStyle::new().width_px(120.).height_px(100.);
        Node::new().style(size())
            .on_context_menu(move |_| menu.borrow_mut().push("menu"))
            .on_pointer(InteractionEvent::PointerDown, move |cx| {
                pending.set(cx.pointer_key().map(|key| (key, cx.current_target())));
                pickup.request_next_frame();
            })
            .on_pointer(InteractionEvent::PointerCancel, move |_| cancel.borrow_mut().push("cancel"))
            .on_pointer(InteractionEvent::PointerUp, move |cx| {
                assert!(cx.event().is_capture() && !cx.event().bubbles());
                output.borrow_mut().push("up");
            })
            .child(Node::new().style(size()).on_press(|_| {}))
    });
    let vp = Viewport { width: 300., height: 240., scale_factor: 1. };
    let mut session = DesktopSession::new(app, SurfaceId::ROOT, vp, ColorRgba::BLACK, false);
    session.render_and_rasterize().expect("scene");
    session.handle_touch_logical_at(Started, 7, 30., 40., None, TimestampUs(100_000)).expect("press");
    session.tick_demand_dt(0.016, 116, false);
    session.tick_demand_dt(0.600, 716, false);
    session.handle_touch_logical_at(Ended, 7, 30., 40., None, TimestampUs(730_000)).expect("lift");
    assert_eq!(&*log.borrow(), &["up"]);
}
