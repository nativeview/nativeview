//! A child may claim a held press or a pull before the navigator recognizes a swipe.
use super::*;
use nativeview_abi::NvGestureSettings;
use std::cell::RefCell;

#[derive(Clone, Copy, Debug)]
enum Shell {
    Back(RoutePresentation),
    Pager,
    Drawer,
}

impl Shell {
    fn hand(self, device: u8, page: impl Fn() -> AnyView + 'static) -> Hand {
        match self {
            Self::Back(kind) => Scene::with_page(kind, device, page).hand,
            Self::Pager | Self::Drawer => {
                let (rt, _) = mount(false, true, move |_, _| page());
                Hand::new(rt, device)
            }
        }
    }

    /// Start and move along the owning navigator's dismiss or page axis.
    fn path(self) -> [(f32, f32); 3] {
        match self {
            Self::Back(RoutePresentation::Sheet) => [(200., 100.), (200., 120.), (200., 500.)],
            Self::Back(RoutePresentation::Drawer) | Self::Pager => [(300., 200.), (270., 200.), (50., 200.)],
            _ => [(10., 200.), (40., 200.), (200., 200.)],
        }
    }
}

fn shells() -> impl Iterator<Item = Shell> {
    AXES.into_iter().map(Shell::Back).chain([Shell::Pager, Shell::Drawer])
}

#[test]
fn arming_never_breaks_a_child_hold_or_pull() {
    for shell in shells() {
        for device in [NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN] {
            for hold in [false, true] {
                let [from, first, to] = shell.path();
                let events = Rc::new(RefCell::new(Vec::new()));
                let log = events.clone();
                let mut h = shell.hand(device, move || {
                    let mut child = Node::new().style(TypedStyle::new().width_pct(100.).height_pct(100.));
                    let start = Rc::new(Cell::new(0));
                    for kind in [PointerDown, PointerMove, PointerUp, LostPointerCapture, PointerCancel] {
                        let (log, start) = (log.clone(), start.clone());
                        child = child.on_pointer(kind, move |cx| {
                            let now = cx.event().timestamp().0;
                            let node = cx.current_target();
                            if kind == PointerDown {
                                start.set(now);
                            } else if kind == PointerMove {
                                assert!(cx.has_pointer_capture(node));
                                let travel = (cx.event().x() - from.0).hypot(cx.event().y() - from.1);
                                let ready = if hold { now - start.get() >= 480_000 } else { travel > 8. };
                                if ready && cx.explicit_pointer_capture_target().is_none() {
                                    cx.set_pointer_capture(node);
                                }
                            }
                            if kind != PointerMove {
                                log.borrow_mut().push(kind);
                            }
                        });
                    }
                    AnyView::new(child)
                });
                h.down(from);
                for i in 0..30 {
                    h.drag((from.0 + (i % 2) as f32, from.1));
                }
                h.drag(first);
                h.drag(to);
                h.up(to);
                assert_eq!(
                    *events.borrow(), [PointerDown, PointerUp, LostPointerCapture],
                    "{shell:?} device {device}, hold {hold}"
                );
            }
        }
    }
}

#[test]
fn a_navigator_transfers_capture_only_after_recognizing_the_swipe() {
    for shell in shells() {
        let lost = Rc::new(Cell::new(0));
        let out = lost.clone();
        let mut h = shell.hand(NV_POINTER_TYPE_TOUCH, move || {
            let out = out.clone();
            AnyView::new(Node::new()
                .style(TypedStyle::new().width_pct(100.).height_pct(100.))
                .on_pointer(PointerDown, |_| {})
                .on_pointer(LostPointerCapture, move |_| out.set(out.get() + 1)))
        });
        let [from, first, to] = shell.path();
        h.rt.set_gesture_settings(Some(NvGestureSettings {
            touch_slop_dp: 12.,
            ..Default::default()
        })).unwrap();
        h.down(from);
        let direction = ((first.0 - from.0).clamp(-1., 1.), (first.1 - from.1).clamp(-1., 1.));
        for d in [1., 8., 10., 12., 12.] {
            h.drag((from.0 + direction.0 * d, from.1 + direction.1 * d));
            assert_eq!(lost.get(), 0, "{shell:?} at {d}");
        }
        h.drag(first);
        h.drag(to);
        assert_eq!(lost.get(), 1, "{shell:?}");
        h.up(to);
        assert_eq!(lost.get(), 1, "{shell:?}");
    }
}

#[test]
fn scrolling_back_slowly_never_moves_the_sheet_even_for_one_frame() {
    for (slop, step) in [(0., 1.), (8.7, 0.3)] {
        let scroll = Rc::new(Cell::new(0.));
        let peak = Rc::new(Cell::new(0_f32));
        let (offset, progress) = (scroll.clone(), peak.clone());
        let mut h = Scene::with_page(RoutePresentation::Sheet, NV_POINTER_TYPE_TOUCH, move || {
            let (offset, progress) = (offset.clone(), progress.clone());
            let back = use_back_gesture_state();
            create_effect(move || progress.set(progress.get().max(back.progress())));
            AnyView::new(Node::new()
                .style(TypedStyle::new().width_pct(100.).height_pct(100.))
                .with(ScrollProps::new().axes(ScrollAxes::Vertical))
                .on_scroll(move |cx| offset.set(cx.event().y()))
                .child(Node::new().on_press(|_| {}).style(
                    TypedStyle::new().width_pct(100.).height_px(4000.).flex_shrink(0.),
                )))
        }).hand;
        h.rt.set_gesture_settings(Some(NvGestureSettings {
            touch_slop_dp: slop,
            ..Default::default()
        })).unwrap();
        h.down((200., 500.));
        for y in [480., 400., 300., 200.] {
            h.drag((200., y));
        }
        for _ in 0..20 {
            h.drag((200., 200.));
        }
        h.up((200., 200.));
        h.frames(60);
        let before = scroll.get();
        assert!(before > 40.);
        peak.set(0.);
        h.down((200., 200.));
        for i in 1..=40 {
            h.drag((200., 200. + i as f32 * step));
        }
        h.up((200., 200. + 40. * step));
        assert!(scroll.get() < before, "the list moved back at slop {slop}");
        assert_eq!(peak.get(), 0., "the sheet stayed still at slop {slop}");
    }
}

#[test]
fn a_contact_keeps_the_slop_it_started_with_and_the_next_uses_the_new_setting() {
    let (rt, log) = setup(Child::Card);
    let mut h = Hand::new(rt, NV_POINTER_TYPE_TOUCH);
    h.rt.set_gesture_settings(Some(NvGestureSettings {
        touch_slop_dp: 16.,
        ..Default::default()
    })).unwrap();
    h.down((300., 200.));
    h.rt.set_gesture_settings(None).unwrap();
    h.drag((288., 200.));
    assert_eq!(log.page.get(), 0.);
    h.up((288., 200.));
    h.down((300., 200.));
    h.drag((292., 200.));
    assert_eq!(log.page.get(), 0.);
    h.drag((288., 200.));
    assert_eq!(log.page.get(), 12. / 400.);
    h.drag((300., 200.));
    assert_eq!(log.page.get(), 0., "reversal tracks back inside the slop");
    h.up((300., 200.));
}

#[test]
fn an_app_attached_after_the_host_sets_slop_inherits_it() {
    let (mut rt, _) = setup(Child::Card);
    let observed = Rc::new(Cell::new(0.));
    let out = observed.clone();
    rt.set_gesture_settings(Some(NvGestureSettings {
        touch_slop_dp: 8.7,
        ..Default::default()
    })).unwrap();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        Node::new()
            .style(TypedStyle::new().width_pct(100.).height_pct(100.))
            .on_pointer(PointerDown, move |cx| out.set(cx.touch_slop_dp()))
    });
    rt.attach_app(Box::new(ReactiveRuntimeApp::new(surface))).unwrap();
    rt.tick(0.).unwrap();
    send(&mut rt, NV_POINTER_TYPE_TOUCH, PointerDown, 200., 100);
    assert_eq!(observed.get(), 8.7);
    send(&mut rt, NV_POINTER_TYPE_TOUCH, PointerUp, 200., 200);
}
