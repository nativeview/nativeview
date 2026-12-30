//! Back is relative to the page inside the current overlay.
use super::*;
use nativeview_tables::tables::{AriaRole, Overlay, OverlayFlags, OverlayLayer};
use nativeview_view::{AriaProps, ErrorBoundary};

pub(super) fn overlay(layer: OverlayLayer, role: AriaRole) -> Node {
    Node::new()
        .aria(AriaProps::new().role(role))
        .with(table_fn(move |tx, node| {
            tx.edit::<Overlay>(node).layer(layer)
                .options(OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE);
        }))
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Input {
    Finger,
    Predictive,
    Key,
}

fn inside_dialog(input: Input, routed: bool) {
    let screen = Screen::default();
    let inner = screen.clone();
    let stack_handle = Rc::new(Cell::new(None));
    let nav = stack_handle.clone();
    let open = Rc::new(Cell::new(None));
    let flag = open.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let dialog = Signal::new(true);
        flag.set(Some(dialog));
        Show::new(dialog, move || {
            let nav = nav.clone();
            let content = if routed {
                AnyView::new(RouterProvider::with_state(stack(), |_| page("stack"))
                    .with_edge_swipe_back(EdgeSwipeConfig::new())
                    .child(inner.observe(LazyChildren::new(move || {
                        nav.set(Some(use_router::<Route>()));
                        Outlet::new()
                    }))))
            } else {
                let hits = inner.backs.clone();
                let enabled = Signal::new(true);
                AnyView::new(EdgeSwipeBack::new(enabled, move |()| {
                    hits.set(hits.get() + 1);
                    enabled.set(false);
                }).child(inner.observe(page("signal"))))
            };
            overlay(OverlayLayer::Modal, AriaRole::Dialog)
                .style(TypedStyle::new().width_px(400.).height_px(640.))
                .on_custom("close", move |_| dialog.set(false))
                .child(content)
        })
    });
    let _runtime = surface.runtime().enter();
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    let dialog = open.get().expect("dialog");
    match input {
        Input::Finger => h.swipe([8., 50., 260.], 200.),
        Input::Predictive => {
            let g = screen.gesture();
            g.apply_external_progress(0.5, true);
            h.frames(1);
            assert_eq!(g.progress(), 0.5);
            assert!(key(&mut h, CLOSE_KEY_GO_BACK));
        }
        Input::Key => assert!(key(&mut h, CLOSE_KEY_GO_BACK)),
    }
    h.frames(60);
    assert!(dialog.get(), "{input:?} dismissed the surrounding dialog");
    if routed {
        assert_eq!(stack_handle.get().expect("stack").depth(), 1);
    } else {
        assert_eq!(screen.backs.get(), 1);
    }
    assert!(key(&mut h, CLOSE_KEY_GO_BACK));
    assert!(!dialog.get());
}

#[test]
fn a_finger_navigates_inside_a_dialog() {
    for routed in [false, true] { inside_dialog(Input::Finger, routed) }
}

#[test]
fn predictive_back_navigates_inside_a_dialog() {
    for routed in [false, true] { inside_dialog(Input::Predictive, routed) }
}

#[test]
fn a_key_navigates_inside_a_dialog_before_closing_it() {
    for routed in [false, true] { inside_dialog(Input::Key, routed) }
}

#[test]
fn passive_overlays_do_not_claim_the_page_gesture() {
    for (layer, role) in [
        (OverlayLayer::Hint, AriaRole::Tooltip),
        (OverlayLayer::Popover, AriaRole::Dialog),
    ] {
        let screen = Screen::default();
        let out = screen.clone();
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            (out.wrap(Signal::new(true), page("detail")), overlay(layer, role))
        });
        let _runtime = surface.runtime().enter();
        let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
        h.swipe([6., 80., 206.], 200.);
        assert_eq!(screen.backs.get(), 1, "{layer:?}");
        let g = screen.gesture();
        assert_eq!(g.apply_external_progress(0.25, true), EdgeSwipeOutcome::Ignored);
        assert!(!g.is_active());
    }
}

#[test]
fn a_modal_above_the_dialog_or_a_menu_inside_it_owns_back_until_dismissed() {
    for (layer, role) in [
        (OverlayLayer::Modal, AriaRole::Dialog),
        (OverlayLayer::Popover, AriaRole::Menu),
        (OverlayLayer::Menu, AriaRole::Menu),
    ] {
        let screen = Screen::default();
        let out = screen.clone();
        let flag = Rc::new(Cell::new(None));
        let state = flag.clone();
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let shown = Signal::new(true);
            state.set(Some(shown));
            let blocker = Show::new(shown, move || {
                overlay(layer, role).on_custom("close", move |_| shown.set(false))
            });
            overlay(OverlayLayer::Modal, AriaRole::Dialog)
                .style(TypedStyle::new().width_px(400.).height_px(640.))
                .child(out.wrap(Signal::new(true), page("detail").child(blocker)))
        });
        let _runtime = surface.runtime().enter();
        let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
        let shown = flag.get().expect("blocking overlay");
        let g = screen.gesture();
        assert_eq!(g.apply_external_progress(0.4, true), EdgeSwipeOutcome::Ignored);
        h.swipe([8., 90., 200.], 200.);
        assert_eq!(screen.backs.get(), 0);
        shown.set(true);
        h.frames(2);
        assert!(key(&mut h, CLOSE_KEY_GO_BACK));
        assert!(!shown.get());
        assert_eq!(screen.backs.get(), 0);
        assert!(key(&mut h, CLOSE_KEY_GO_BACK));
        assert_eq!(screen.backs.get(), 1, "{layer:?}");
    }
}

#[test]
fn only_the_content_of_a_partial_routed_modal_can_swipe() {
    let (outer, inner) = (Screen::default(), Screen::default());
    let background = outer.clone();
    let foreground = inner.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let mut state = RouterState::new(Route::Books);
        state.open_modal(Route::Notes).expect("present");
        RouterProvider::with_state(state, move |_| {
            background.wrap(Signal::new(true), page("outside"))
        }).with_modal(move |_| {
            Node::new().style(TypedStyle::new().width_px(400.).height_px(160.))
                .child(foreground.wrap(Signal::new(true), page("inside")))
        }).child((
            page("outlet").child(Outlet::new()),
            Node::new().style(TypedStyle::new().position_absolute()
                .inset_top_px(0.).inset_left_px(0.).width_px(400.).height_px(160.))
                .child(ModalHost::new()),
        ))
    });
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    h.swipe([6., 80., 206.], 350.);
    assert_eq!(outer.backs.get(), 0);
    h.swipe([6., 80., 206.], 80.);
    assert_eq!(inner.backs.get(), 1);
    assert_eq!(outer.backs.get(), 0);
}

#[cfg(panic = "unwind")]
#[test]
fn a_panicking_key_callback_reaches_its_own_boundary_and_releases_system_back() {
    let caught = Rc::new(Cell::new(0));
    let errors = caught.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        ErrorBoundary::new(
            || EdgeSwipeBack::new(true, |()| panic!("back failed")).child(page("detail")),
            move |_, _| {
                errors.set(errors.get() + 1);
                page("error")
            },
        )
    });
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    assert_eq!(read_back_handler(&h.rt), 1);
    h.down((6., 200.));
    h.drag((106., 200.));
    assert!(key(&mut h, CLOSE_KEY_GO_BACK));
    h.frames(2);
    assert_eq!(caught.get(), 1);
    assert_eq!(read_back_handler(&h.rt), 0);
    assert!(!key(&mut h, CLOSE_KEY_GO_BACK));
}

#[test]
fn opening_a_menu_cancels_the_sequence_even_if_it_closes_before_lift() {
    let screen = Screen::default();
    let out = screen.clone();
    let flag = Rc::new(Cell::new(None));
    let state = flag.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let shown = Signal::new(false);
        state.set(Some(shown));
        let menu = Show::new(shown, || overlay(OverlayLayer::Menu, AriaRole::Menu));
        out.wrap(Signal::new(true), page("detail").child(menu))
    });
    let _runtime = surface.runtime().enter();
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    let shown = flag.get().expect("menu");
    let g = screen.gesture();
    h.down((6., 200.));
    h.drag((206., 200.));
    assert!(g.is_active());
    shown.set(true);
    h.frames(1);
    assert!(!g.is_active());
    shown.set(false);
    h.frames(1);
    h.up((206., 200.));
    assert_eq!(screen.backs.get(), 0);
}
