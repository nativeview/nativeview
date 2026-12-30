use super::*;
use nativeview_reactive::Signal;
use nativeview_tables::tables::{FocusRequestToken, Interaction};
use nativeview_view::{table_effect, table_fn};

fn focusable() -> Node {
    Node::new().test_id("opener").with(table_fn(|tx, id| {
        tx.edit::<Interaction>(id)
            .focusable(true)
            .tab_index(Some(0));
    }))
}

fn request(s: &ReactiveSurface, name: &str) -> FocusRequestToken {
    s.store()
        .try_row::<Interaction>(mounted_node(s, name))
        .expect("interaction row")
        .focus_request()
}

#[test]
fn focus_restoration_skips_disabled_and_inert_ancestors() {
    for inert in [false, true] {
        let handle = Rc::new(Cell::new(None));
        let out = handle.clone();
        let mut s = ReactiveSurface::new(SID, move || {
            let blocked = Signal::new(false);
            DrawerNavigator::new(
                Text("Menu"),
                LazyChildren::new(move || {
                    out.set(Some((try_use_drawer().expect("drawer"), blocked)));
                    Node::new()
                        .with(table_effect(blocked, move |tx, node, &value| {
                            tx.edit::<Interaction>(node)
                                .inert(inert && value)
                                .disabled(!inert && value);
                        }))
                        .child(Node::new().child(focusable()))
                }),
            )
            .reduced_motion(true)
        });
        s.reconcile(FrameId(1));
        let (drawer, blocked) = handle.get().unwrap();
        let mut events = EventBatchBuf::new();
        events.push_focus(SID, mounted_node(&s, "opener"), TimestampUs(1));
        s.dispatch_events(events.as_validated());
        s.run_in_runtime(|| drawer.open());
        s.reconcile(FrameId(2));
        s.run_in_runtime(|| blocked.set(true));
        s.reconcile(FrameId(3));
        s.run_in_runtime(|| drawer.close());
        s.reconcile(FrameId(4));
        assert_eq!(request(&s, "opener"), FocusRequestToken::None);
        assert_ne!(request(&s, "nv-drawer-content"), FocusRequestToken::None);
    }
}

#[test]
fn show_opener_restores_focus_only_while_still_mounted() {
    use nativeview_view::Show;
    for remove in [false, true] {
        let handle = Rc::new(Cell::new(None));
        let out = handle.clone();
        let mut s = ReactiveSurface::new(SID, move || {
            let shown = Signal::new(false);
            DrawerNavigator::new(
                Text("Panel"),
                LazyChildren::new(move || {
                    let drawer = try_use_drawer().expect("drawer");
                    out.set(Some((drawer, shown)));
                    Show::new(shown, move || focusable().with(drawer.focus_source()))
                }),
            )
            .reduced_motion(true)
        });
        s.reconcile(FrameId(1));
        let (drawer, shown) = handle.get().unwrap();
        s.run_in_runtime(|| shown.set(true));
        s.reconcile(FrameId(2));
        let mut events = EventBatchBuf::new();
        events.push_focus(SID, mounted_node(&s, "opener"), TimestampUs(10));
        s.dispatch_events(events.as_validated());
        s.run_in_runtime(|| drawer.open());
        s.reconcile(FrameId(3));
        if remove {
            s.run_in_runtime(|| shown.set(false));
            s.reconcile(FrameId(4));
        }
        s.run_in_runtime(|| drawer.close());
        s.reconcile(FrameId(5));
        assert_ne!(
            request(
                &s,
                if remove {
                    "nv-drawer-content"
                } else {
                    "opener"
                }
            ),
            FocusRequestToken::None
        );
    }
}

/// A trailing drawer inside of the content of a leading one, with `content` built in the inner one.
fn nested<V: nativeview_view::View + 'static>(
    content: impl Fn(DrawerController, DrawerController) -> V + 'static,
) -> impl nativeview_view::View {
    let content = Rc::new(content);
    DrawerNavigator::new(
        Text("Left"),
        LazyChildren::new(move || {
            let outer = try_use_drawer().expect("outer drawer");
            let content = content.clone();
            DrawerNavigator::new(
                Text("Right"),
                LazyChildren::new(move || content(outer, try_use_drawer().expect("inner drawer"))),
            )
            .edge(DrawerEdge::Trailing)
            .reduced_motion(true)
        }),
    )
    .reduced_motion(true)
}

fn focus(s: &mut ReactiveSurface, name: &str) {
    let mut events = EventBatchBuf::new();
    events.push_focus(SID, mounted_node(s, name), TimestampUs(1));
    s.dispatch_events(events.as_validated());
}

/// Opens and closes `drawer`, then tells whether the opener was asked to take the focus back.
fn returns_focus(s: &mut ReactiveSurface, drawer: DrawerController, frame: u64) -> bool {
    let before = request(s, "opener");
    assert!(s.run_in_runtime(|| drawer.open()));
    s.reconcile(FrameId(frame));
    assert!(s.run_in_runtime(|| drawer.close()));
    s.reconcile(FrameId(frame + 1));
    request(s, "opener") != before
}

#[test]
fn nested_drawers_each_return_focus_to_the_opener_they_observe() {
    use nativeview_view::Show;
    // Which drawer the lazy opener names as its own, and which one it opens.
    for (observed_by_outer, opens_outer, returned) in [
        (true, true, true),
        (false, false, true),
        // The inner drawer lies in the content of the outer one: both know its controls.
        (false, true, true),
        // The other way round, only the drawer that was named hears of the focus.
        (true, false, false),
    ] {
        let handle = Rc::new(Cell::new(None));
        let out = handle.clone();
        let mut s = ReactiveSurface::new(SID, move || {
            let shown = Signal::new(false);
            let out = out.clone();
            nested(move |outer, inner| {
                out.set(Some((outer, inner, shown)));
                let observer = if observed_by_outer { outer } else { inner };
                Show::new(shown, move || focusable().with(observer.focus_source()))
            })
        });
        s.reconcile(FrameId(1));
        let (outer, inner, shown) = handle.get().unwrap();
        s.run_in_runtime(|| shown.set(true));
        s.reconcile(FrameId(2));
        focus(&mut s, "opener");
        let drawer = if opens_outer { outer } else { inner };
        assert_eq!(
            returns_focus(&mut s, drawer, 3),
            returned,
            "observed by outer: {observed_by_outer}, opens outer: {opens_outer}"
        );
    }
}

define_routes! {
    enum Screens {
        #[route("/")] List,
        #[route("/item")] Item,
    }
}

#[test]
fn a_screen_routed_later_returns_focus_from_every_enclosing_drawer() {
    let handle = Rc::new(Cell::new(None));
    let out = handle.clone();
    let mut s = ReactiveSurface::new(SID, move || {
        let out = out.clone();
        nested(move |outer, inner| {
            let out = out.clone();
            RouterProvider::new(Screens::List, move |route| {
                out.set(Some((outer, inner, use_router::<Screens>())));
                match route {
                    Screens::List => Node::new(),
                    Screens::Item => Node::new().child(focusable()),
                }
            })
        })
    });
    s.reconcile(FrameId(1));
    let (outer, inner, router) = handle.get().unwrap();
    s.run_in_runtime(|| router.push(Screens::Item).expect("push"));
    for frame in 2..60 {
        s.tick(frame * 16);
        s.reconcile(FrameId(frame));
    }
    focus(&mut s, "opener");
    assert!(returns_focus(&mut s, inner, 60), "inner drawer");
    focus(&mut s, "opener");
    assert!(returns_focus(&mut s, outer, 70), "outer drawer");
}

#[test]
fn an_opener_that_can_no_longer_be_seen_leaves_the_focus_to_the_content() {
    use nativeview_style::TypedStyle;
    use nativeview_tables::tables::{Display, Visibility};
    let hide: [fn() -> TypedStyle; 2] = [
        || TypedStyle::new().display(Display::None),
        || TypedStyle::new().visibility(Visibility::Hidden),
    ];
    for style in hide {
        for on_parent in [false, true] {
            let handle = Rc::new(Cell::new(None));
            let out = handle.clone();
            let mut s = ReactiveSurface::new(SID, move || {
                let hidden = Signal::new(false);
                let styled = move |here: bool| {
                    move || if here && hidden.get() { style() } else { TypedStyle::new() }
                };
                DrawerNavigator::new(
                    Text("Menu"),
                    LazyChildren::new(move || {
                        out.set(Some((try_use_drawer().expect("drawer"), hidden)));
                        Node::new()
                            .style(styled(on_parent))
                            .child(focusable().style(styled(!on_parent)))
                    }),
                )
                .reduced_motion(true)
            });
            s.reconcile(FrameId(1));
            let (drawer, hidden) = handle.get().unwrap();
            focus(&mut s, "opener");
            assert!(returns_focus(&mut s, drawer, 2), "a visible opener gets the focus back");
            focus(&mut s, "opener");
            let before = (request(&s, "opener"), request(&s, "nv-drawer-content"));
            s.run_in_runtime(|| drawer.open());
            s.reconcile(FrameId(4));
            s.run_in_runtime(|| hidden.set(true));
            s.reconcile(FrameId(5));
            s.run_in_runtime(|| drawer.close());
            s.reconcile(FrameId(6));
            assert_eq!(request(&s, "opener"), before.0, "hidden, on parent: {on_parent}");
            assert_ne!(request(&s, "nv-drawer-content"), before.1);
        }
    }
}
