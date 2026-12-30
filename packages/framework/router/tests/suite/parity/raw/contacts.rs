//! A pager or drawer follows a contact from its press. Wherever and however that contact ends, the
//! next one swipes, and a page that was settling goes on to its stop.
use super::*;
use nativeview_abi::NV_POINTER_ID_ALL;
use nativeview_tables::{TestIdExt, tables::ScrollAxes};
use nativeview_view::{ScrollProps, TypedEventModifier};

const DEVICES: [u8; 2] = [NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN];

/// What fills both pages.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
    Card,
    /// A vertical list of cards.
    Scroll,
    /// A card with a long-press menu.
    Menu,
    /// A track that hands the drag to its thumb: neither the hit nor an ancestor of it.
    Track(InteractionEvent),
    /// A swipeable row: it claims the first move and keeps it to itself.
    Row,
}

fn page(kind: Page, out: &Rc<Observations>) -> AnyView {
    let full = || TypedStyle::new().width_pct(100.).height_pct(100.);
    let card = Node::new().on_press(|_| {}).child(Text("Card"));
    let (downs, moves) = (out.clone(), out.clone());
    AnyView::new(match kind {
        Page::Card => card.style(full()),
        Page::Scroll => Node::new()
            .style(full())
            .with(ScrollProps::new().axes(ScrollAxes::Vertical))
            .child(card.style(TypedStyle::new().width_pct(100.).height_px(4000.).flex_shrink(0.))),
        Page::Menu => card.style(full()).with(TypedEventModifier::<Interaction> {
            event: ContextMenu,
            listener: Rc::new(move |_| downs.downs.set(downs.downs.get() + 1)),
        }),
        Page::Track(when) => Node::new()
            .style(full())
            .on_pointer(when, |cx| {
                if let Some(thumb) = cx.store().find_by_test_id("thumb") {
                    cx.set_pointer_capture(thumb);
                }
            })
            .child(
                Node::new()
                    .test_id("thumb")
                    .style(TypedStyle::new().width_px(1.).height_px(1.))
                    .on_pointer(PointerMove, move |_| moves.moves.set(moves.moves.get() + 1)),
            ),
        Page::Row => card.style(full()).on_pointer(PointerMove, move |cx| {
            cx.set_pointer_capture(cx.current_target());
            cx.stop_propagation();
        }),
    })
}

struct Scene {
    hand: Hand,
    log: Rc<Observations>,
}

impl Scene {
    fn new(kind: Page, device: u8, reduced: bool) -> Self {
        let (rt, log) = mount(false, reduced, move |_, out| page(kind, out));
        Self { hand: Hand::new(rt, device), log }
    }

    fn turn_page(&mut self, case: &str) {
        self.hand.swipe([300., 290., 100.], 300.);
        assert_eq!((self.log.selection.get(), self.log.page.get()), (1, 1.), "{case}: pager");
    }

    fn open_drawer(&mut self, y: f32, case: &str) {
        self.hand.swipe([10., 30., 200.], y);
        assert!(self.log.open.get(), "{case}: drawer");
        assert_eq!(self.log.reveal.get(), 1., "{case}");
    }

    /// Turns to the second page and stops the clock while that page still travels.
    fn mid_flight(kind: Page, device: u8) -> Self {
        let mut s = Self::new(kind, device, false);
        s.hand.down((300., 300.));
        s.hand.drag((290., 300.));
        s.hand.drag((100., 300.));
        s.hand.up((100., 300.));
        s.hand.frames(3);
        assert_eq!(s.log.selection.get(), 1);
        let at = s.log.page.get();
        assert!(at > 0.5 && at < 0.99, "mid flight: {at}");
        s
    }

    fn assert_settles(&mut self, case: &str) {
        self.hand.frames(120);
        assert_eq!(self.log.page.get(), 1., "{case}: the page must reach its stop");
    }
}

/// How a contact, pressed at `x`, ends before its first settled move.
#[derive(Clone, Copy, Debug)]
enum End {
    /// The list takes the first move over as a scroll.
    Flick,
    /// A slow start: one move inside the slop, then the scroll.
    Scroll,
    LongPress,
    OsCancel,
    WindowBlur,
}

const ENDS: [(End, Page); 5] = [
    (End::Flick, Page::Scroll),
    (End::Scroll, Page::Scroll),
    (End::LongPress, Page::Menu),
    (End::OsCancel, Page::Card),
    (End::WindowBlur, Page::Card),
];

fn press_and_end(s: &mut Scene, end: End, x: f32) {
    s.hand.down((x, 400.));
    match end {
        End::Flick => s.hand.drag((x, 370.)),
        End::Scroll => {
            s.hand.drag((x, 397.));
            s.hand.drag((x, 340.));
        }
        End::LongPress => {
            s.hand.frames(70);
            assert_eq!(s.log.downs.get(), 1, "the long press opened its menu");
        }
        End::OsCancel => return s.hand.send(s.hand.id, PointerCancel, (x, 400.)),
        End::WindowBlur => return s.hand.send(NV_POINTER_ID_ALL, PointerCancel, (0., 0.)),
    }
    s.hand.up((x, 300.));
}

#[test]
fn a_contact_that_ends_early_leaves_pager_and_drawer_ready() {
    for device in DEVICES {
        for (end, kind) in ENDS {
            let case = format!("{end:?}, device {device}");
            let mut s = Scene::new(kind, device, true);
            press_and_end(&mut s, end, 300.);
            s.turn_page(&case);
            let mut s = Scene::new(kind, device, true);
            press_and_end(&mut s, end, 10.);
            s.open_drawer(300., &case);
        }
    }
}

#[test]
fn a_contact_that_ends_early_lets_a_settling_page_arrive() {
    for device in DEVICES {
        for (end, kind) in ENDS {
            let mut s = Scene::mid_flight(kind, device);
            press_and_end(&mut s, end, 300.);
            s.assert_settles(&format!("{end:?}, device {device}"));
            assert_eq!(s.log.selection.get(), 1);
        }
    }
}

/// The height where the pager starts below the tab strip.
fn pager_top() -> f32 {
    let presses = |y: f32| {
        let mut s = Scene::new(Page::Card, NV_POINTER_TYPE_TOUCH, true);
        s.hand.down((300., y));
        s.hand.drag((290., y));
        s.hand.drag((200., y));
        s.log.page.get() > 0.
    };
    (1..200).map(|y| y as f32).find(|&y| presses(y)).expect("a pager below the strip")
}

#[test]
fn a_press_that_drifts_onto_the_tab_strip_and_lifts_there_ends() {
    let top = pager_top();
    for device in [NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_MOUSE] {
        let case = format!("device {device}");
        let drift = |s: &mut Scene| {
            s.hand.down((300., top + 2.));
            s.hand.drag((300., top - 3.));
            s.hand.up((300., top - 3.));
        };
        let mut s = Scene::new(Page::Card, device, true);
        drift(&mut s);
        s.turn_page(&case);
        let mut s = Scene::mid_flight(Page::Card, device);
        drift(&mut s);
        s.assert_settles(&case);
    }
}

#[test]
fn a_row_that_claims_the_move_silently_releases_the_navigators() {
    for device in DEVICES {
        let case = format!("device {device}");
        let mut s = Scene::new(Page::Row, device, true);
        s.hand.swipe([10., 60., 90.], 300.);
        assert!(!s.log.open.get(), "the row owns this drag");
        // The strip lies in the drawer but outside the row.
        s.open_drawer(5., &case);
    }
}

#[test]
fn a_settling_page_goes_on_while_a_row_holds_the_finger() {
    let strip = pager_top() / 2.;
    for device in DEVICES {
        let mut s = Scene::new(Page::Row, device, false);
        // Rows claim every move, so a tap on the strip turns the page.
        s.hand.down((300., strip));
        s.hand.up((300., strip));
        s.hand.frames(3);
        assert_eq!(s.log.selection.get(), 1);
        let at = s.log.page.get();
        // The page to come enters from the right: press where its row already is.
        let x = 395.;
        assert!(at > 400. / x - 1. && at < 0.9, "mid flight: {at}");
        s.hand.down((x, 300.));
        s.hand.frames(2);
        let held = s.log.page.get();
        s.hand.frames(2);
        assert_eq!(s.log.page.get(), held, "a finger on the page holds it");
        s.hand.drag((x - 20., 300.));
        s.hand.drag((x - 25., 300.));
        s.assert_settles(&format!("device {device}, finger still down"));
        s.hand.up((x - 25., 300.));
        assert_eq!(s.log.selection.get(), 1);
    }
}

#[test]
fn a_track_that_hands_the_drag_to_its_thumb_keeps_it() {
    for device in [NV_POINTER_TYPE_TOUCH, NV_POINTER_TYPE_PEN, NV_POINTER_TYPE_MOUSE] {
        for when in [PointerDown, PointerMove] {
            for (from, to) in [(300., 100.), (10., 180.)] {
                let case = format!("device {device}, claimed on {when:?}, from {from}");
                let mut s = Scene::new(Page::Track(when), device, true);
                s.hand.down((from, 300.));
                s.hand.drag((from + (to - from) * 0.2, 300.));
                s.hand.drag((to, 300.));
                assert_eq!((s.log.page.get(), s.log.reveal.get()), (0., 0.), "{case}");
                let expected = if when == PointerDown { 2 } else { 1 };
                assert_eq!(s.log.moves.get(), expected, "{case}: the thumb gets its moves");
                s.hand.up((to, 300.));
                assert_eq!((s.log.selection.get(), s.log.open.get()), (0, false), "{case}");
                s.open_drawer(5., &case);
            }
        }
    }
}

#[test]
fn a_second_finger_neither_takes_nor_ends_a_swipe() {
    let mut s = Scene::new(Page::Card, NV_POINTER_TYPE_TOUCH, true);
    s.hand.down((300., 300.));
    let first = s.hand.id;
    s.hand.send(first + 1, PointerDown, (200., 500.));
    s.hand.drag((290., 300.));
    s.hand.drag((100., 300.));
    assert_eq!(s.log.page.get(), 0.5);
    s.hand.send(first + 1, PointerMove, (20., 500.));
    s.hand.send(first + 1, PointerUp, (20., 500.));
    s.hand.send(first + 2, PointerDown, (200., 500.));
    s.hand.send(first + 2, PointerCancel, (200., 500.));
    assert_eq!(s.log.page.get(), 0.5, "still the first finger's");
    s.hand.up((100., 300.));
    s.hand.frames(60);
    assert_eq!(s.log.selection.get(), 1);
}

#[test]
fn the_outer_of_two_drawers_on_one_edge_takes_the_next_swipe() {
    for device in DEVICES {
        let seen = Rc::new(Cell::new((false, false)));
        let state = seen.clone();
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            DrawerNavigator::new(
                Text("Outer"),
                LazyChildren::new(move || {
                    let outer = try_use_drawer().expect("outer");
                    let state = state.clone();
                    DrawerNavigator::new(
                        Text("Inner"),
                        LazyChildren::new(move || {
                            let inner = try_use_drawer().expect("inner");
                            let state = state.clone();
                            create_effect(move || state.set((outer.is_open(), inner.is_open())));
                            Text("Plain content")
                        }),
                    )
                    .drawer_width_px(250.)
                    .reduced_motion(true)
                }),
            )
            .drawer_width_px(250.)
            .reduced_motion(true)
        });
        let mut hand = Hand::new(runtime(surface), device);
        hand.swipe([10., 30., 200.], 300.);
        assert_eq!(seen.get(), (false, true), "device {device}: the inner drawer comes first");
        hand.swipe([10., 30., 200.], 300.);
        assert_eq!(seen.get(), (true, true), "device {device}: then the outer one");
    }
}

#[test]
fn cancelling_after_the_pressed_card_unmounts_resumes_a_page_in_flight() {
    use nativeview_reactive::LocalSignal;
    use nativeview_view::Show;

    for device in DEVICES {
        let (rt, log) = mount(false, false, |route, out| {
            if *route == Route::Books {
                return page(Page::Card, out);
            }
            let visible = LocalSignal::new(true);
            let out = out.clone();
            AnyView::new(Show::new(visible, move || {
                let out = out.clone();
                Node::new()
                    .style(TypedStyle::new().width_pct(100.).height_pct(100.))
                    .on_pointer(PointerDown, move |_| {
                        out.downs.set(out.downs.get() + 1);
                        visible.set(false);
                    })
            }))
        });
        let mut s = Scene { hand: Hand::new(rt, device), log };
        s.hand.down((300., 300.));
        s.hand.drag((290., 300.));
        s.hand.drag((100., 300.));
        s.hand.up((100., 300.));
        s.hand.frames(3);
        s.hand.down((395., 300.));
        assert_eq!(s.log.downs.get(), 1, "pressed the incoming card");
        let held = s.log.page.get();
        s.hand.frames(3);
        assert!(held < 1.);
        assert_eq!(s.log.page.get(), held);
        s.hand.send(s.hand.id, PointerCancel, (395., 300.));
        s.assert_settles("the pressed card unmounted before OS cancellation");
    }
}
