use super::*;
use nativeview_engine::is_focusable_self;
use nativeview_reactive::Signal;
use nativeview_store::NodeId;
use nativeview_tables::interaction::InteractionState;
use nativeview_tables::rules::StyleRules;
use nativeview_tables::tables::{DebugId, FocusRequestToken, Interaction, Responsive, Visual};
use nativeview_view::{AnyView, Show, table_effect, table_fn};

fn control(name: &'static str) -> Node {
    Node::new().test_id(name).with(table_fn(|tx, id| {
        tx.edit::<Interaction>(id)
            .focusable(true)
            .tab_index(Some(0));
    }))
}

fn focusable() -> Node {
    control("opener")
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
    for remove in [false, true] {
        let handle = Rc::new(Cell::new(None));
        let out = handle.clone();
        let mut s = ReactiveSurface::new(SID, move || {
            let shown = Signal::new(false);
            DrawerNavigator::new(
                Text("Panel"),
                LazyChildren::new(move || {
                    out.set(Some((try_use_drawer().expect("drawer"), shown)));
                    Show::new(shown, focusable)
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
fn nested_drawers_each_return_focus_to_a_control_that_came_later() {
    for opens_outer in [false, true] {
        let handle = Rc::new(Cell::new(None));
        let out = handle.clone();
        let mut s = ReactiveSurface::new(SID, move || {
            let shown = Signal::new(false);
            let out = out.clone();
            nested(move |outer, inner| {
                out.set(Some((outer, inner, shown)));
                Show::new(shown, focusable)
            })
        });
        s.reconcile(FrameId(1));
        let (outer, inner, shown) = handle.get().unwrap();
        s.run_in_runtime(|| shown.set(true));
        s.reconcile(FrameId(2));
        focus(&mut s, "opener");
        let drawer = if opens_outer { outer } else { inner };
        assert!(returns_focus(&mut s, drawer, 3), "opens outer: {opens_outer}");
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

/// The page around what the test calls `name`.
fn page_of(s: &ReactiveSurface, name: &str) -> NodeId {
    s.store().parent(mounted_node(s, name)).expect("page")
}

/// How wide the ring is that a node says it has while people come to it with keys.
fn own_ring(s: &ReactiveSurface, node: NodeId) -> Option<f32> {
    let rules = s.store().try_row::<Responsive>(node)?.style_rules();
    let rules = s.store().resource::<StyleRules>(rules)?;
    let with_keys = |mask| mask == Some(InteractionState::FOCUS_VISIBLE);
    rules.iter().find(|rule| with_keys(rule.predicate.only_self_states()))?.patch.get_prop(Visual::OUTLINE_WIDTH)
}

#[test]
fn a_page_hears_of_the_focus_and_is_no_stop_for_the_keys() {
    let mut s = ReactiveSurface::new(SID, || {
        DrawerNavigator::new(
            Text("Menu"),
            RouterProvider::new(Screens::List, |_| Node::new().child(focusable())),
        )
    });
    s.reconcile(FrameId(1));
    let stops: Vec<_> = s
        .store()
        .live_nodes()
        .filter(|&id| is_focusable_self(s.store(), id))
        .map(|id| s.store().try_row::<DebugId>(id).map_or(String::new(), |d| d.test_id().to_owned()))
        .collect();
    assert_eq!(stops, ["opener"]);
}

/// A page, and what can lie on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Page,
    Sheet,
    Drawer,
}

impl Routable for Place {
    fn parse_path(path: &str, _: &QueryParams) -> Option<Self> {
        [Self::Page, Self::Sheet, Self::Drawer].into_iter().find(|place| place.to_path() == path)
    }

    fn to_path(&self) -> String {
        match self {
            Self::Page => "/",
            Self::Sheet => "/sheet",
            Self::Drawer => "/drawer",
        }
        .into()
    }

    fn presentation(&self) -> RoutePresentation {
        match self {
            Self::Page => RoutePresentation::Push,
            Self::Sheet => RoutePresentation::Sheet,
            Self::Drawer => RoutePresentation::Drawer,
        }
    }
}

struct Places {
    s: ReactiveSurface,
    nav: Navigator<Place>,
    /// Whether the page has its control.
    shown: Signal<bool>,
    frame: u64,
}

impl Places {
    fn new() -> Self {
        let handle = Rc::new(Cell::new(None));
        let out = handle.clone();
        let mut s = ReactiveSurface::new(SID, move || {
            let out = out.clone();
            // The control is there later than its page, as in a list whose rows come from a server.
            let shown = Signal::new(false);
            RouterProvider::new(Place::Page, move |place| {
                out.set(Some((use_router::<Place>(), shown)));
                match place {
                    Place::Page => AnyView::new(Node::new().test_id("page").child(Show::new(shown, focusable))),
                    Place::Sheet => AnyView::new(Node::new().test_id("sheet").child(control("in sheet"))),
                    Place::Drawer => AnyView::new(Node::new().test_id("drawer").child(control("in drawer"))),
                }
            })
        });
        s.reconcile(FrameId(1));
        let (nav, shown) = handle.get().expect("mounted");
        let mut places = Self { s, nav, shown, frame: 1 };
        places.show(true);
        places
    }

    fn settle(&mut self) {
        for _ in 0..90 {
            self.frame += 1;
            self.s.tick(self.frame * 16);
            self.s.reconcile(FrameId(self.frame));
        }
    }

    fn show(&mut self, shown: bool) {
        self.s.run_in_runtime(|| self.shown.set(shown));
        self.settle();
    }

    fn open(&mut self, place: Place) {
        self.s.run_in_runtime(|| self.nav.push(place).expect("push"));
        self.settle();
    }

    fn close(&mut self) {
        self.s.run_in_runtime(|| self.nav.pop().expect("pop"));
        self.settle();
    }

    fn token(&self, node: NodeId) -> FocusRequestToken {
        self.s.store().try_row::<Interaction>(node).map_or(FocusRequestToken::None, |i| i.focus_request())
    }
}

#[test]
fn what_opened_a_sheet_gets_the_focus_back_every_time() {
    for on_top in [Place::Sheet, Place::Drawer] {
        let mut at = Places::new();
        focus(&mut at.s, "opener");
        for round in 0..2 {
            let before = request(&at.s, "opener");
            at.open(on_top);
            focus(&mut at.s, if on_top == Place::Sheet { "in sheet" } else { "in drawer" });
            assert_eq!(request(&at.s, "opener"), before, "{on_top:?} is still there, round {round}");
            at.close();
            assert_ne!(request(&at.s, "opener"), before, "{on_top:?} has gone, round {round}");
        }
        let page = page_of(&at.s, "page");
        assert_eq!(at.token(page), FocusRequestToken::None, "the page asks for nothing itself");
        assert!(!is_focusable_self(at.s.store(), page));
    }
}

#[test]
fn a_drawer_on_a_sheet_gives_the_focus_back_step_by_step() {
    let mut at = Places::new();
    focus(&mut at.s, "opener");
    at.open(Place::Sheet);
    focus(&mut at.s, "in sheet");
    at.open(Place::Drawer);
    focus(&mut at.s, "in drawer");
    let sheet = page_of(&at.s, "sheet");
    let before = (request(&at.s, "in sheet"), at.token(sheet), request(&at.s, "opener"));
    at.close();
    assert_ne!(request(&at.s, "in sheet"), before.0, "back to the control in the sheet");
    assert_eq!(at.token(sheet), before.1, "and not to the sheet around it");
    assert_eq!(request(&at.s, "opener"), before.2, "which still lies on the page");
    at.close();
    assert_ne!(request(&at.s, "opener"), before.2);
}

#[test]
fn a_page_whose_control_has_gone_takes_the_focus_and_shows_no_ring() {
    for had_focus in [false, true] {
        let mut at = Places::new();
        if had_focus {
            focus(&mut at.s, "opener");
        }
        at.open(Place::Sheet);
        let sheet = page_of(&at.s, "sheet");
        assert_ne!(at.token(sheet), FocusRequestToken::None);
        assert_eq!(own_ring(&at.s, sheet), Some(0.0), "people see that the sheet is there");
        at.show(false);
        at.close();
        let page = page_of(&at.s, "page");
        assert_ne!(at.token(page), FocusRequestToken::None, "had the focus: {had_focus}");
        let row = at.s.store().try_row::<Interaction>(page).expect("row");
        assert_eq!(row.tab_index(), Some(-1), "the keys go past it");
        assert_eq!(own_ring(&at.s, page), Some(0.0));
    }
}

#[test]
fn a_drawer_with_the_focus_shows_no_ring_and_neither_does_the_content_after_it() {
    let handle = Rc::new(Cell::new(None));
    let out = handle.clone();
    let mut s = ReactiveSurface::new(SID, move || {
        DrawerNavigator::new(
            Text("Menu"),
            LazyChildren::new(move || {
                out.set(try_use_drawer());
                Node::new()
            }),
        )
        .reduced_motion(true)
    });
    s.reconcile(FrameId(1));
    let drawer = handle.get().expect("drawer");
    let (panel, content) = (mounted_node(&s, "nv-drawer-panel"), mounted_node(&s, "nv-drawer-content"));
    s.run_in_runtime(|| drawer.open());
    s.reconcile(FrameId(2));
    assert_ne!(request(&s, "nv-drawer-panel"), FocusRequestToken::None);
    assert_eq!(own_ring(&s, panel), Some(0.0));
    s.run_in_runtime(|| drawer.close());
    s.reconcile(FrameId(3));
    assert_ne!(request(&s, "nv-drawer-content"), FocusRequestToken::None);
    assert_eq!(own_ring(&s, content), Some(0.0));
}
