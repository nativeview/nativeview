//! Close requests follow the top layer. Finger input follows the visible page.
use super::*;
use super::overlays::overlay;
use nativeview_abi::CLOSE_KEY_ESCAPE;
use nativeview_tables::tables::{AriaRole, OverlayFlags, OverlayLayer};
use nativeview_view::AriaProps;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Host {
    Signal,
    Router,
    Drawer,
}

#[derive(Default, Clone)]
struct App {
    screen: Screen,
    router: Rc<Cell<Option<Navigator<Route>>>>,
    drawer: Rc<Cell<Option<DrawerController>>>,
}

impl App {
    fn page(&self, host: Host, child: impl View + 'static) -> AnyView {
        let detail = page("detail").child(child);
        if host == Host::Router {
            let router = self.router.clone();
            return AnyView::new(RouterProvider::with_state(stack(), |_| page("stack"))
                .with_edge_swipe_back(EdgeSwipeConfig::new())
                .child(self.screen.observe(LazyChildren::new(move || {
                    router.set(Some(use_router::<Route>()));
                    detail.child(Outlet::new())
                }))));
        }
        let current = self.screen.wrap(Signal::new(true), detail);
        if host == Host::Drawer {
            let drawer = self.drawer.clone();
            return AnyView::new(DrawerNavigator::new(
                LazyChildren::new(move || {
                    drawer.set(try_use_drawer());
                    current
                }),
                page("main"),
            ).drawer_width_px(300.).reduced_motion(true));
        }
        AnyView::new(current)
    }

    fn open_panel(&self, h: &mut Hand) {
        if let Some(drawer) = self.drawer.get() {
            assert!(drawer.open());
            h.frames(2);
            assert!(drawer.is_open());
        }
    }

    fn backs(&self) -> usize {
        self.router.get().map_or_else(|| self.screen.backs.get(), |nav| 2 - nav.depth())
    }
}

fn cover(host: Host, layer: OverlayLayer, role: AriaRole, action: &str) {
    let app = App::default();
    let out = app.clone();
    let flag = Rc::new(Cell::new(None));
    let state = flag.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let shown = Signal::new(false);
        state.set(Some(shown));
        out.page(host, Show::new(shown, move || {
            overlay(layer, role).on_custom("close", move |_| shown.set(false))
        }))
    });
    let _runtime = surface.runtime().enter();
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    app.open_panel(&mut h);
    let shown = flag.get().expect("overlay");
    shown.set(true);
    h.frames(1);
    let gesture = app.screen.gesture();
    assert_eq!(
        gesture.apply_external_progress(0.5, true), EdgeSwipeOutcome::Ignored,
        "{host:?} {layer:?} {role:?}"
    );
    assert!(!gesture.is_active());
    assert!(key(&mut h, action));
    assert!(!shown.get(), "{host:?} {layer:?} {role:?} {action}");
    assert_eq!(app.backs(), 0);
    if let Some(drawer) = app.drawer.get() {
        assert!(drawer.is_open());
        assert!(key(&mut h, CLOSE_KEY_GO_BACK));
        assert!(!drawer.is_open());
    } else {
        assert!(key(&mut h, CLOSE_KEY_GO_BACK));
        assert_eq!(app.backs(), 1);
    }
}

fn close_targets(host: Host) {
    // Popover, calendar, hover card, non-modal sheet, tooltip and menu rows.
    for (layer, role) in [
        (OverlayLayer::Popover, AriaRole::Dialog),
        (OverlayLayer::Hint, AriaRole::Dialog),
        (OverlayLayer::Hint, AriaRole::Tooltip),
        (OverlayLayer::Toast, AriaRole::Group),
        (OverlayLayer::Menu, AriaRole::Menu),
        (OverlayLayer::Popover, AriaRole::Menu),
        (OverlayLayer::Popover, AriaRole::ListBox),
    ] {
        for action in [CLOSE_KEY_GO_BACK, CLOSE_KEY_ESCAPE] {
            cover(host, layer, role, action);
        }
    }
}

#[test]
fn the_overlay_closes_before_a_signal_page() { close_targets(Host::Signal); }

#[test]
fn the_overlay_closes_before_a_stack_pops() { close_targets(Host::Router); }

#[test]
fn the_overlay_closes_before_a_drawer() { close_targets(Host::Drawer); }

#[test]
fn a_manual_or_non_dismissible_hint_never_claims_back() {
    use nativeview_tables::tables::Overlay;
    for flags in [
        OverlayFlags::OPEN,
        OverlayFlags::OPEN | OverlayFlags::CLOSE_ON_ESCAPE | OverlayFlags::MANUAL,
    ] {
        let app = App::default();
        let out = app.clone();
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            out.page(Host::Signal, Node::new()
                .aria(AriaProps::new().role(AriaRole::Tooltip))
                .with(table_fn(move |tx, id| {
                    tx.edit::<Overlay>(id).layer(OverlayLayer::Hint).options(flags);
                })))
        });
        let _runtime = surface.runtime().enter();
        let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
        let g = app.screen.gesture();
        g.apply_external_progress(0.5, true);
        assert!(g.is_active());
        assert!(key(&mut h, CLOSE_KEY_GO_BACK));
        assert_eq!(app.backs(), 1);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Placement { Before, Inside, After }

fn menu_at(place: Placement, input: super::overlays::Input) {
    use super::overlays::Input;
    let app = App::default();
    let out = app.clone();
    let flag = Rc::new(Cell::new(None));
    let state = flag.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        // Mount the menu later even when it comes earlier in the document.
        let shown = Signal::new(false);
        state.set(Some(shown));
        let menu = move |at| (at == place).then(|| Show::new(shown, move || {
            overlay(OverlayLayer::Menu, AriaRole::Menu)
                .on_custom("close", move |_| shown.set(false))
        }));
        let modal = overlay(OverlayLayer::Modal, AriaRole::Dialog)
            .style(TypedStyle::new().width_px(400.).height_px(640.))
            .child(out.page(Host::Signal, menu(Placement::Inside)));
        (Node::new().child(menu(Placement::Before)), modal, Node::new().child(menu(Placement::After)))
    });
    let _runtime = surface.runtime().enter();
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    let shown = flag.get().expect("menu");
    shown.set(true);
    h.frames(2);
    let allowed = place == Placement::Before;
    match input {
        Input::Finger => h.swipe([18., 80., 218.], 200.),
        Input::Predictive => {
            let g = app.screen.gesture();
            g.apply_external_progress(0.5, true);
            assert_eq!(g.is_active(), allowed, "{place:?}");
            g.cancel();
            return;
        }
        Input::Key => {
            assert!(key(&mut h, CLOSE_KEY_GO_BACK));
            assert_eq!(shown.get(), allowed, "{place:?}");
        }
    }
    assert_eq!(app.backs(), usize::from(allowed), "{place:?} {input:?}");
}

#[test]
fn menu_paint_order_controls_finger_input() {
    for place in [Placement::Before, Placement::Inside, Placement::After] {
        menu_at(place, super::overlays::Input::Finger);
    }
}

#[test]
fn menu_paint_order_controls_a_predictive_preview() {
    for place in [Placement::Before, Placement::Inside, Placement::After] {
        menu_at(place, super::overlays::Input::Predictive);
    }
}

#[test]
fn menu_paint_order_controls_the_back_key() {
    for place in [Placement::Before, Placement::Inside, Placement::After] {
        menu_at(place, super::overlays::Input::Key);
    }
}

fn directional_drawer(rtl: bool, edge: DrawerEdge, width: f32, panel: impl View + 'static) -> impl View {
    use nativeview_interop::traits::{Locale, TraitOverrides};
    use nativeview_view::TraitScope;
    let drawer = DrawerNavigator::new(panel, page("main"))
        .edge(edge).drawer_width_px(width).reduced_motion(true);
    let language = if rtl { "ar" } else { "en" };
    TraitScope::new(TraitOverrides::new().with::<Locale>(Locale::new(language)), AnyView::new(drawer))
}

#[test]
fn the_open_drawer_panel_allows_its_own_page_to_swipe() {
    let mut failures = Vec::new();
    for rtl in [false, true] {
        for edge in [DrawerEdge::Leading, DrawerEdge::Trailing] {
            for width in [300., 372., 400.] {
                for host in [Host::Signal, Host::Router] {
                    for flick in [false, true] {
                        let app = App::default();
                        let out = app.clone();
                        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
                            let drawer = out.drawer.clone();
                            directional_drawer(rtl, edge, width, LazyChildren::new(move || {
                                drawer.set(try_use_drawer());
                                out.page(host, ())
                            }))
                        });
                        let _runtime = surface.runtime().enter();
                        let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
                        app.open_panel(&mut h);
                        let drawer = app.drawer.get().expect("panel");
                        let right = (edge == DrawerEdge::Trailing) ^ rtl;
                        let left = if right { 400. - width } else { 0. };
                        let x = |dx: f32| left + if rtl { width - 6. - dx } else { 6. + dx };
                        let distance = if flick { 32. } else { width * 0.5 };
                        h.down((x(0.), 200.));
                        if !flick { h.ms += 450 }
                        h.drag((x(distance), 200.));
                        if !flick { h.ms += 120 }
                        h.up((x(distance), 200.));
                        h.frames(60);
                        if app.backs() != 1 || !drawer.is_open() {
                            failures.push((rtl, edge, width, host, flick, app.backs(), drawer.is_open()));
                        }
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{} failures of 48: {failures:?}", failures.len());
}

/// Exercise the drawer's own contact without an inner handler. Opening and
/// closing must move the same distance at both physical edges.
#[test]
fn opening_and_closing_a_drawer_track_the_same_physical_edge() {
    for rtl in [false, true] {
        for edge in [DrawerEdge::Leading, DrawerEdge::Trailing] {
            for width in [300., 372., 400.] {
                let slot = Rc::new(Cell::new(None));
                let out = slot.clone();
                let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
                    directional_drawer(rtl, edge, width, LazyChildren::new(move || {
                        out.set(try_use_drawer());
                        page("panel")
                    }))
                });
                let _runtime = surface.runtime().enter();
                let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
                let drawer = slot.get().expect("drawer");
                let right = (edge == DrawerEdge::Trailing) ^ rtl;
                let x = |d: f32| if right { 394. - d } else { 6. + d };
                h.down((x(0.), 200.));
                h.drag((x(width / 2.), 200.));
                assert_eq!(drawer.progress(), 0.5);
                let half = drawer.geometry().expect("opening").panel_x;
                assert_eq!(half, if right { 400. - width / 2. } else { -width / 2. });
                h.up((x(width / 2.), 200.));
                h.frames(2);
                assert!(drawer.is_open());
                h.down((x(width * 0.75), 200.));
                h.drag((x(width * 0.25), 200.));
                assert_eq!(drawer.geometry().expect("closing").panel_x, half);
                h.up((x(width * 0.25), 200.));
                h.frames(2);
                assert!(!drawer.is_open());
            }
        }
    }
}
