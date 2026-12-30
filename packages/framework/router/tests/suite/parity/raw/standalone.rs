//! A signal-owned page under real layout and the same raw input as the routed screens.
mod background;
mod coalescing;
mod layers;
mod overlays;
mod interruption;
mod ownership;
mod window;

use super::*;
use crate::mobile_back::read_back_handler;
use nativeview_abi::{CLOSE_KEY_GO_BACK, KeyEventInput, NodeId};
use nativeview_view::{Show, View};
use nativeview_reactive::{Callback, CopyProp, Signal};
use nativeview_tables::{TestIdExt, tables::Transform};

fn page(name: &'static str) -> Node {
    Node::new()
        .style(TypedStyle::new().width_pct(100.).height_pct(100.))
        .test_id(name)
}

#[test]
fn the_page_and_its_preview_follow_the_finger_without_a_router() {
    let calls = Rc::new(Cell::new(0));
    let observed = Rc::new(Cell::new((false, 0., EdgeSwipeVisual::default())));
    let (log, back) = (observed.clone(), calls.clone());
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let detail = Signal::new(true);
        let on_back = Callback::new(move |()| {
            back.set(back.get() + 1);
            detail.set(false);
        });
        EdgeSwipeBack::new(CopyProp::from_signal(detail), on_back)
            .previous(page("list"))
            .child(LazyChildren::new(move || {
                assert!(try_use_back_gesture().is_some());
                let state = use_back_gesture();
                create_effect(move || log.set((state.is_active(), state.progress(), state.visual())));
                page("detail")
            }))
    });
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    h.down((6., 200.));
    h.drag((106., 200.));
    let (active, progress, visual) = observed.get();
    assert!(active);
    assert_eq!(progress, 0.25);
    assert_eq!(visual.active_translate_x, 100.);
    assert_eq!(visual.scrim_alpha, 0.1875);
    h.drag((146., 200.));
    h.ms += 200;
    h.up((146., 200.));
    h.frames(60);
    assert_eq!(observed.get(), (false, 0., EdgeSwipeVisual::default()));
    assert_eq!(calls.get(), 1);
    h.swipe([8., 50., 280.], 200.);
    assert_eq!(calls.get(), 1);
}

#[test]
fn the_preview_and_foreground_have_distinct_transforms() {
    let mut s = ReactiveSurface::new(SurfaceId::ROOT, || {
        EdgeSwipeBack::new(true, |()| {})
            .previous(page("list"))
            .child(page("detail"))
    });
    s.reconcile(nativeview_abi::FrameId(1));
    let store = s.store();
    let wrapper = store.parent(store.find_by_test_id("detail").expect("detail")).expect("foreground");
    let container = store.parent(wrapper).expect("viewport");
    let mut batch = EventBatchBuf::new();
    batch.push_layout(nativeview_abi::LayoutEventInput {
        surface: SurfaceId::ROOT, node: container, timestamp: TimestampUs(1),
        x: 70., y: 0., width: 400., height: 640.,
    });
    for (event, x, us) in [(PointerDown, 76., 1_000), (PointerMove, 176., 301_000)] {
        batch.push_pointer(nativeview_abi::PointerEventInput::at(
            SurfaceId::ROOT, container, TimestampUs(us), event, x, 200.,
        ));
    }
    s.dispatch_events(batch.as_validated());
    s.reconcile(nativeview_abi::FrameId(2));
    assert_eq!(s.store().row::<Transform>(wrapper).translate_x(), 100.);
    assert!((crate::page_translation(&s, "list") + 90.).abs() < 0.001);
    let list = crate::mounted_node(&s, "list");
    let previous = s.store().parent(list).expect("background");
    let scrim = *s.store().children(previous).last().expect("scrim");
    let paint = s.store().row::<nativeview_tables::tables::Visual>(scrim);
    assert_eq!(nativeview_abi::ColorRgba::from(paint.background()).a, 48);

    // A slow short release springs home. Grabbing that spring anywhere on
    // the page resumes from its actual position, even on reversal.
    let mut batch = EventBatchBuf::new();
    batch.push_pointer(nativeview_abi::PointerEventInput::at(
        SurfaceId::ROOT, container, TimestampUs(701_000), PointerUp, 176., 200.,
    ));
    s.dispatch_events(batch.as_validated());
    s.reconcile(nativeview_abi::FrameId(3));
    assert_eq!(crate::page_translation(&s, "detail"), 100.);
    for frame in 4..8 {
        s.tick(frame * 16);
        s.reconcile(nativeview_abi::FrameId(frame));
    }
    let at = crate::page_translation(&s, "detail");
    assert!(at > 20. && at < 100.);
    let mut batch = EventBatchBuf::new();
    for (event, x, us) in [(PointerDown, 340., 800_000), (PointerMove, 320., 850_000)] {
        batch.push_pointer(nativeview_abi::PointerEventInput::at(
            SurfaceId::ROOT, container, TimestampUs(us), event, x, 200.,
        ));
    }
    s.dispatch_events(batch.as_validated());
    s.reconcile(nativeview_abi::FrameId(8));
    assert!((crate::page_translation(&s, "detail") - (at - 20.)).abs() < 0.001);
}


fn system_back(hand: &mut Hand) {
    key(hand, CLOSE_KEY_GO_BACK);
}

fn key(hand: &mut Hand, name: &str) -> bool {
    let mut batch = EventBatchBuf::new();
    batch.push_key_down(KeyEventInput::new(
        SurfaceId::ROOT, NodeId::ROOT, TimestampUs(hand.ms * 1_000), name,
    ));
    let result = hand.rt.dispatch_events_with_outcome(batch.as_validated()).expect("deliver key");
    hand.frames(1);
    result.disposition != nativeview_engine::ext::input::Disposition::PassThrough
}

#[derive(Clone, Default)]
struct Screen {
    state: Rc<Cell<Option<BackGestureState>>>,
    backs: Rc<Cell<usize>>,
}

impl Screen {
    fn gesture(&self) -> BackGestureState {
        self.state.get().expect("page mounted")
    }

    fn observe<V: View + 'static>(&self, child: V) -> impl View + use<V> {
        let saved = self.state.clone();
        LazyChildren::new(move || {
            saved.set(Some(use_back_gesture()));
            child
        })
    }

    fn wrap(&self, enabled: Signal<bool>, child: impl View + 'static) -> EdgeSwipeBack {
        let calls = self.backs.clone();
        EdgeSwipeBack::new(enabled, move |()| calls.set(calls.get() + 1))
            .child(self.observe(child))
    }
}

#[test]
fn disabling_and_unmounting_during_capture_clear_preview_and_system_interest() {
    let screen = Screen::default();
    let out = screen.clone();
    let flags = Rc::new(Cell::new(None));
    let state = flags.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (mounted, enabled) = (Signal::new(true), Signal::new(false));
        state.set(Some((mounted, enabled)));
        Show::new(mounted, move || out.wrap(enabled, page("detail")))
    });
    let _runtime = surface.runtime().enter();
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    let (mounted, enabled) = flags.get().expect("mounted toggle signals");
    assert_eq!(read_back_handler(&h.rt), 0);
    h.swipe([8., 50., 280.], 200.);
    system_back(&mut h);
    assert_eq!(screen.backs.get(), 0);

    for remove in [false, true] {
        let g = screen.gesture();
        enabled.set(true);
        h.frames(1);
        assert_eq!(read_back_handler(&h.rt), 1);
        h.down((8., 200.));
        h.drag((208., 200.));
        assert!(g.is_active());
        if remove { mounted.set(false) } else { enabled.set(false) };
        h.frames(1);
        assert!(!g.is_active());
        assert_eq!(g.progress(), 0.);
        assert_eq!(read_back_handler(&h.rt), 0);
        h.up((308., 200.));
        h.frames(60);
        assert_eq!(screen.backs.get(), 0);
    }
    mounted.set(true);
    h.frames(2);
    assert_eq!(read_back_handler(&h.rt), 1);
    h.swipe([8., 50., 280.], 200.);
    assert_eq!(screen.backs.get(), 1);
}

#[test]
fn predictive_back_and_raw_touch_have_the_same_innermost_owner() {
    let (outer, inner) = (Screen::default(), Screen::default());
    let (a, b) = (outer.clone(), inner.clone());
    let flags = Rc::new(Cell::new(None));
    let state = flags.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let (parent, child) = (Signal::new(false), Signal::new(true));
        state.set(Some((parent, child)));
        a.wrap(parent, b.wrap(child, page("detail")))
    });
    let _runtime = surface.runtime().enter();
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    let (parent, child) = flags.get().expect("mounted toggle signals");
    let (first, last) = (outer.gesture(), inner.gesture());
    parent.set(true);
    h.frames(1);
    for inside in [true, false, true] {
        child.set(inside);
        h.frames(1);
        let (winner, other, calls, passes) = if inside {
            (last, first, &inner.backs, &outer.backs)
        } else {
            (first, last, &outer.backs, &inner.backs)
        };
        let (before, untouched) = (calls.get(), passes.get());
        assert_eq!(read_back_handler(&h.rt), 1);
        for p in [0., 0.1, 0.75, 0.5] {
            first.apply_external_progress(p, true);
            h.frames(1);
            assert!(winner.is_active());
            assert!(!other.is_active());
            assert_eq!(winner.progress(), p);
            assert_eq!(winner.visual().active_translate_x, 400. * p);
        }
        first.cancel();
        h.frames(60);
        assert!(!winner.is_active());
        assert_eq!(calls.get(), before);
        first.apply_external_progress(0.15, true);
        h.frames(1);
        system_back(&mut h);
        assert_eq!(calls.get(), before + 1);
        assert!(!winner.is_active());
        h.frames(60);
        h.down((6., 150.));
        h.drag((206., 150.));
        assert_eq!(winner.progress(), 0.5);
        assert!(!other.is_active());
        h.up((206., 150.));
        h.frames(60);
        assert_eq!(calls.get(), before + 2);
        assert_eq!(passes.get(), untouched);
    }
    parent.set(false);
    child.set(false);
    h.frames(1);
    assert_eq!(read_back_handler(&h.rt), 0);
    assert_eq!(first.apply_external_progress(0.8, true), EdgeSwipeOutcome::Ignored);
}

#[test]
fn opting_out_leaves_system_back_to_the_host_without_disabling_touch() {
    let screen = Screen::default();
    let out = screen.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        out.wrap(Signal::new(true), page("detail")).handle_system_back(false)
    });
    let _runtime = surface.runtime().enter();
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    assert_eq!(read_back_handler(&h.rt), 0);
    assert_eq!(screen.gesture().apply_external_progress(0.4, true), EdgeSwipeOutcome::Ignored);
    system_back(&mut h);
    assert_eq!(screen.backs.get(), 0);
    h.swipe([6., 30., 206.], 200.);
    assert_eq!(screen.backs.get(), 1);
}

fn stack() -> RouterState<Route> {
    let mut state = RouterState::new(Route::Books);
    state.push(Route::Notes).expect("second page");
    state
}

#[test]
fn an_inner_stack_owns_back_until_its_root_then_passes_it_to_the_signal_page() {
    for touch in [true, false] {
        let outer = Screen::default();
        let host = outer.clone();
        let nav = Rc::new(Cell::new(None));
        let out = nav.clone();
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            host.wrap(Signal::new(true),
                RouterProvider::with_state(stack(), |_| page("stack"))
                    .with_edge_swipe_back(EdgeSwipeConfig::default())
                    .child(LazyChildren::new(move || {
                        out.set(Some((use_router::<Route>(), use_back_gesture())));
                        Outlet::new()
                    })),
            )
        });
        let _runtime = surface.runtime().enter();
        let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
        let (nav, inner) = nav.get().expect("mounted stack");
        let first = outer.gesture();
        assert_eq!(nav.depth(), 2);
        for at_root in [false, true] {
            if touch {
                h.down((6., 150.));
                h.drag((206., 150.));
            } else {
                first.apply_external_progress(0.5, true);
                h.frames(1);
            }
            assert_eq!(inner.is_active(), !at_root);
            assert_eq!(first.is_active(), at_root);
            if touch { h.up((206., 150.)) } else { system_back(&mut h) }
            h.frames(60);
            assert_eq!(nav.depth(), 1);
            assert_eq!(outer.backs.get(), usize::from(at_root));
        }
    }
}

#[test]
fn a_signal_page_inside_a_router_only_handles_back_while_enabled() {
    for touch in [true, false] {
        let inner = Screen::default();
        let details = inner.clone();
        let handles = Rc::new(Cell::new(None));
        let out = handles.clone();
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            RouterProvider::with_state(stack(), move |route| {
                if *route == Route::Books {
                    return AnyView::new(page("books"));
                }
                let enabled = Signal::new(true);
                out.set(Some((use_router::<Route>(), use_back_gesture(), enabled)));
                AnyView::new(details.wrap(enabled, page("notes")))
            }).with_edge_swipe_back(EdgeSwipeConfig::default())
        });
        let _runtime = surface.runtime().enter();
        let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
        let (router, first, enabled) = handles.get().expect("mounted detail");
        for local in [true, false] {
            enabled.set(local);
            h.frames(1);
            if touch {
                h.down((6., 150.));
                h.drag((206., 150.));
            } else {
                first.apply_external_progress(0.5, true);
                h.frames(1);
            }
            assert_eq!(inner.gesture().is_active(), local);
            assert_eq!(first.is_active(), !local);
            if touch { h.up((206., 150.)) } else { system_back(&mut h) }
            h.frames(60);
            assert_eq!(router.depth(), if local { 2 } else { 1 });
            assert_eq!(inner.backs.get(), 1);
            assert_eq!(read_back_handler(&h.rt), u32::from(local));
        }
    }
}

#[test]
fn the_locale_selects_the_edge_unless_overridden_and_reduced_motion_keeps_the_decision() {
    use nativeview_interop::traits::{Locale, ReducedMotion, TraitOverrides};
    use nativeview_view::TraitScope;
    for (language, explicit, rtl) in [
        ("ar", None, true), ("ar", Some(false), false),
        ("en", Some(true), true), ("en", None, false),
    ] {
        for reduced in [true, false] {
            let screen = Screen::default();
            let out = screen.clone();
            let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
                let mut config = EdgeSwipeConfig::new().edge_width(20.);
                if let Some(value) = explicit {
                    config = config.rtl(value);
                }
                let traits = TraitOverrides::new()
                    .with::<Locale>(Locale::new(language))
                    .with::<ReducedMotion>(reduced);
                TraitScope::new(traits, AnyView::new(
                    out.wrap(Signal::new(true), page("detail")).config(config),
                ))
            });
            let _runtime = surface.runtime().enter();
            let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
            let x = |p: f32| if rtl { 400. - p } else { p };
            h.swipe([x(392.), x(350.), x(100.)], 200.);
            h.swipe([x(21.), x(100.), x(280.)], 200.);
            assert_eq!(screen.backs.get(), 0);
            h.down((x(8.), 200.));
            h.drag((x(108.), 200.));
            let g = screen.gesture();
            assert!(g.is_active());
            assert_eq!(g.progress(), 0.25);
            let offset = if reduced { 0. } else if rtl { -100. } else { 100. };
            assert_eq!(g.visual().active_translate_x, offset);
            if reduced { assert_eq!(g.visual().scrim_alpha, 0.) }
            h.up((x(108.), 200.));
            assert_eq!(screen.backs.get(), 1);
        }
    }
}

#[test]
fn a_tap_and_both_scroll_axes_still_reach_page_controls() {
    use nativeview_tables::tables::ScrollAxes;
    use nativeview_view::ScrollProps;
    for horizontal in [false, true] {
        let screen = Screen::default();
        let out = screen.clone();
        let taps = Rc::new(Cell::new(0));
        let offset = Rc::new(Cell::new(0.));
        let (pressed, scrolled) = (taps.clone(), offset.clone());
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let (axis, w, h) = if horizontal {
                (ScrollAxes::Horizontal, 2000., 640.)
            } else {
                (ScrollAxes::Vertical, 400., 4000.)
            };
            let child = Node::new()
                .style(TypedStyle::new().width_px(w).height_px(h).flex_shrink(0.))
                .on_press(move |_| pressed.set(pressed.get() + 1));
            let list = page("scroll")
                .with(ScrollProps::new().axes(axis))
                .on_scroll(move |cx| {
                    let event = cx.event();
                    scrolled.set(if horizontal { event.x() } else { event.y() });
                })
                .child(child);
            out.wrap(Signal::new(true), list)
        });
        let _runtime = surface.runtime().enter();
        let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
        h.down((4., 200.));
        h.up((4., 200.));
        assert_eq!(taps.get(), 1);
        let at = |p| if horizontal { (p, 200.) } else { (5., p) };
        h.down(at(330.));
        h.drag(at(280.));
        h.drag(at(180.));
        h.up(at(180.));
        h.frames(5);
        assert!(offset.get() > 0., "horizontal={horizontal}");
        assert_eq!(screen.backs.get(), 0);
        assert!(!screen.gesture().is_active());
        assert_eq!(taps.get(), 1);
    }
}

#[test]
fn a_second_contact_cannot_finish_the_drag_and_cancel_all_leaves_a_fresh_start() {
    let screen = Screen::default();
    let out = screen.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        out.wrap(Signal::new(true), page("detail"))
    });
    let _runtime = surface.runtime().enter();
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    let g = screen.gesture();
    h.down((8., 200.));
    h.drag((208., 200.));
    h.send(h.id + 1, PointerDown, (4., 210.));
    h.send(h.id + 1, PointerMove, (304., 210.));
    h.send(h.id + 1, PointerUp, (304., 210.));
    assert_eq!(g.progress(), 0.5);
    assert_eq!(screen.backs.get(), 0);
    h.drag((28., 200.));
    assert_eq!(g.progress(), 0.05);
    h.up((28., 200.));
    h.frames(60);
    assert!(!g.is_active());
    assert_eq!(screen.backs.get(), 0);
    for all in [true, false] {
        h.down((8., 200.));
        h.drag((208., 200.));
        assert!(g.is_active());
        let id = if all { nativeview_abi::NV_POINTER_ID_ALL } else { h.id };
        h.send(id, PointerCancel, (208., 200.));
        assert!(!g.is_active());
        h.frames(60);
    }
    h.swipe([8., 110., 208.], 200.);
    assert_eq!(screen.backs.get(), 1);
}

#[test]
fn a_second_finger_cannot_arm_a_parent_behind_the_current_swipe() {
    let (outer, inner) = (Screen::default(), Screen::default());
    let (a, b) = (outer.clone(), inner.clone());
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        a.wrap(Signal::new(true), b.wrap(Signal::new(true), page("detail")))
    });
    let _runtime = surface.runtime().enter();
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    h.down((6., 150.));
    h.drag((106., 150.));
    h.send(h.id + 1, PointerDown, (8., 210.));
    h.send(h.id + 1, PointerMove, (308., 210.));
    assert!(!outer.gesture().is_active());
    assert_eq!(inner.gesture().progress(), 0.25);
    h.send(h.id + 1, PointerUp, (308., 210.));
    h.up((206., 150.));
    h.frames(60);
    assert_eq!((inner.backs.get(), outer.backs.get()), (1, 0));
}

#[test]
fn a_detached_handle_cannot_start_a_preview_on_its_parent() {
    let (outer, inner) = (Screen::default(), Screen::default());
    let (a, b) = (outer.clone(), inner.clone());
    let flag = Rc::new(Cell::new(None));
    let out = flag.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let open = Signal::new(true);
        out.set(Some(open));
        a.wrap(Signal::new(true), Show::new(open, move || {
            b.wrap(Signal::new(true), page("child"))
        }))
    });
    let _runtime = surface.runtime().enter();
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    let stale = inner.gesture();
    stale.apply_external_progress(0.6, true);
    h.frames(1);
    assert!(stale.is_active());
    flag.get().expect("mounted child").set(false);
    h.frames(1);
    assert!(!stale.is_active());
    assert_eq!(stale.apply_external_progress(0.7, true), EdgeSwipeOutcome::Ignored);
    assert!(!outer.gesture().is_active());
    assert_eq!(read_back_handler(&h.rt), 1);
    system_back(&mut h);
    assert_eq!(outer.backs.get(), 1);
}

#[test]
fn a_committed_swipe_never_springs_the_replacement_page_back_into_view() {
    use nativeview_abi::{FrameId, LayoutEventInput, PointerEventInput};
    for preview in [false, true] {
        let called = Rc::new(Cell::new(false));
        let out = called.clone();
        let mut s = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let open = Signal::new(true);
            let back = EdgeSwipeBack::new(open, move |()| {
                assert!(!out.replace(true));
                open.set(false);
            });
            let back = if preview { back.previous(page("list")) } else { back };
            back.child(page("front"))
        });
        s.reconcile(FrameId(1));
        let store = s.store();
        let front = store.parent(store.find_by_test_id("front").expect("front")).expect("wrapper");
        let node = store.parent(front).expect("viewport");
        let mut batch = EventBatchBuf::new();
        batch.push_layout(LayoutEventInput {
            surface: SurfaceId::ROOT, node, timestamp: TimestampUs(1),
            x: 0., y: 0., width: 400., height: 640.,
        });
        for (frame, event, x, us) in [
            (2, PointerDown, 6., 1_000),
            (3, PointerMove, 206., 301_000),
            (4, PointerUp, 206., 401_000),
        ] {
            batch.push_pointer(PointerEventInput::at(
                SurfaceId::ROOT, node, TimestampUs(us), event, x, 200.,
            ));
            s.dispatch_events(batch.as_validated());
            s.reconcile(FrameId(frame));
            batch = EventBatchBuf::new();
        }
        let x = |s: &ReactiveSurface| crate::page_translation(s, "front");
        if preview {
            assert_eq!(x(&s), 200.);
            assert!(!called.get());
        } else {
            assert!(called.get());
            assert_eq!(x(&s), 0.);
        }
        for frame in 5..65 {
            s.tick(frame * 16);
            s.reconcile(FrameId(frame));
            if preview && frame == 8 {
                assert!(x(&s) > 200. && x(&s) < 400.);
            }
            if called.get() {
                assert_eq!(x(&s), 0.);
            }
        }
        assert!(called.get());
    }
}
