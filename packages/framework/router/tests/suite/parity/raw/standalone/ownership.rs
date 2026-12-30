//! Arbitration against modal scopes, overlays and suspended roots.
use super::*;
use nativeview_reactive::{ScopeActivity, current_scope_id, set_scope_activity};
use nativeview_tables::tables::{Overlay, OverlayFlags, OverlayLayer};
use nativeview_view::table_effect;

fn modal_state() -> RouterState<Route> {
    let mut state = RouterState::new(Route::Books);
    state.open_modal(Route::Notes).expect("present");
    state
}

#[test]
fn the_stack_in_a_modal_pops_before_the_modal_dismisses() {
    let handles = Rc::new(Cell::new(None));
    let out = handles.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        RouterProvider::with_state(modal_state(), |_| page("base"))
            .with_modal(move |_| {
                let parent = use_router::<Route>();
                let out = out.clone();
                RouterProvider::with_state(stack(), |_| page("child"))
                    .child(LazyChildren::new(move || {
                        out.set(Some((parent, use_router::<Route>())));
                        Outlet::new()
                    }))
            })
    });
    let _runtime = surface.runtime().enter();
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    let (parent, child) = handles.get().expect("inner stack");
    assert_eq!(read_back_handler(&h.rt), 1);
    assert!(key(&mut h, CLOSE_KEY_GO_BACK));
    assert_eq!(child.depth(), 1);
    assert!(parent.has_modal());
    assert!(key(&mut h, CLOSE_KEY_GO_BACK));
    assert!(!parent.has_modal());
    assert!(!key(&mut h, CLOSE_KEY_GO_BACK));
    assert_eq!(read_back_handler(&h.rt), 0);
}

#[test]
fn a_signal_page_inside_the_top_modal_gets_first_refusal() {
    let inner = Screen::default();
    let details = inner.clone();
    let handles = Rc::new(Cell::new(None));
    let out = handles.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        RouterProvider::with_state(modal_state(), |_| page("base"))
            .with_modal(move |_| {
                let enabled = Signal::new(true);
                out.set(Some((use_router::<Route>(), enabled)));
                details.wrap(enabled, page("modal"))
            })
    });
    let _runtime = surface.runtime().enter();
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    let (parent, enabled) = handles.get().expect("inner signal page");
    assert!(key(&mut h, CLOSE_KEY_GO_BACK));
    assert_eq!(inner.backs.get(), 1);
    assert!(parent.has_modal());
    enabled.set(false);
    h.frames(1);
    assert!(key(&mut h, CLOSE_KEY_GO_BACK));
    assert!(!parent.has_modal());
    assert_eq!(read_back_handler(&h.rt), 0);
}

#[test]
fn a_modal_in_a_preview_cannot_intercept_the_foregrounds_back_action() {
    let screen = Screen::default();
    let out = screen.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        out.wrap(Signal::new(true), page("screen")).previous(
            RouterProvider::with_state(modal_state(), |_| page("list"))
                .with_modal(|_| page("old modal")),
        )
    });
    let _runtime = surface.runtime().enter();
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    for visible in [false, true] {
        if visible {
            h.down((6., 150.));
            h.drag((206., 150.));
        }
        assert!(key(&mut h, CLOSE_KEY_GO_BACK));
        assert_eq!(screen.backs.get(), 1 + usize::from(visible));
    }
}

#[test]
fn suspending_the_only_boundary_releases_the_hosts_back_handler() {
    let scope = Rc::new(Cell::new(None));
    let out = scope.clone();
    let screen = Screen::default();
    let root = screen.clone();
    let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        root.wrap(Signal::new(true), LazyChildren::new(move || {
            out.set(Some(current_scope_id()));
            page("front")
        }))
    });
    let _runtime = surface.runtime().enter();
    let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
    assert_eq!(read_back_handler(&h.rt), 1);
    let scope = scope.get().expect("root");
    for _ in 0..2 {
        set_scope_activity(scope, ScopeActivity::Suspended);
        h.frames(2);
        assert_eq!(read_back_handler(&h.rt), 0);
        assert!(!key(&mut h, CLOSE_KEY_GO_BACK));
        assert_eq!(screen.gesture().apply_external_progress(0.5, true), EdgeSwipeOutcome::Ignored);
        let before = screen.backs.get();
        h.down((6., 150.));
        h.drag((206., 150.));
        assert!(!screen.gesture().is_active());
        h.up((206., 150.));
        assert_eq!(screen.backs.get(), before);
        set_scope_activity(scope, ScopeActivity::Active);
        h.frames(2);
        assert_eq!(read_back_handler(&h.rt), 1);
        assert!(key(&mut h, CLOSE_KEY_GO_BACK));
    }
    assert_eq!(screen.backs.get(), 2);
}

fn overlay_owns_back(external: bool, layer: OverlayLayer) {
    for routed in [false, true] {
        let handle = Rc::new(Cell::new(None));
        let out = handle.clone();
        let screen = Screen::default();
        let child = screen.clone();
        let surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
            let open = Signal::new(true);
            let overlay = Node::new().with(table_effect(open, move |tx, node, &open| {
                tx.set(node, Overlay::LAYER, layer);
                let mut flags = OverlayFlags::CLOSE_ON_ESCAPE;
                if open { flags |= OverlayFlags::OPEN }
                tx.set(node, Overlay::OPTIONS, flags);
            }));
            let host = if routed {
                AnyView::new(RouterProvider::with_state(stack(), |_| page("front"))
                    .with_edge_swipe_back(EdgeSwipeConfig::new())
                    .child(child.observe(LazyChildren::new(move || {
                        out.set(Some((open, Some(use_router::<Route>()))));
                        Outlet::new()
                    }))))
            } else {
                out.set(Some((open, None)));
                AnyView::new(child.wrap(Signal::new(true), page("front")))
            };
            (host, overlay)
        });
        let _runtime = surface.runtime().enter();
        let mut h = Hand::new(runtime(surface), NV_POINTER_TYPE_TOUCH);
        let (open, nav) = handle.get().expect("page");
        let g = screen.gesture();
        for blocked in [true, false] {
            open.set(blocked);
            h.frames(2);
            if external {
                let outcome = g.apply_external_progress(0.5, true);
                assert_eq!(outcome == EdgeSwipeOutcome::Ignored, blocked, "{layer:?}, router={routed}");
                assert_eq!(g.is_active(), !blocked);
                g.cancel();
            } else {
                h.swipe([6., 60., 250.], 160.);
                if let Some(nav) = nav {
                    assert_eq!(nav.depth(), 1 + usize::from(blocked), "{layer:?}");
                } else {
                    assert_eq!(screen.backs.get(), usize::from(!blocked), "{layer:?}");
                }
            }
        }
    }
}

#[test]
fn a_modal_owns_edge_swipes() { overlay_owns_back(false, OverlayLayer::Modal); }

#[test]
fn a_menu_owns_edge_swipes() { overlay_owns_back(false, OverlayLayer::Menu); }

#[test]
fn a_modal_owns_predictive_back() { overlay_owns_back(true, OverlayLayer::Modal); }

#[test]
fn a_menu_owns_predictive_back() { overlay_owns_back(true, OverlayLayer::Menu); }

#[test]
fn a_pointer_delivered_to_the_viewport_cannot_navigate_under_a_dialog() {
    use nativeview_abi::{FrameId, PointerEventInput};
    let screen = Screen::default();
    let out = screen.clone();
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let dialog = page("dialog").with(table_fn(|tx, node| {
            tx.edit::<Overlay>(node).layer(OverlayLayer::Modal).options(OverlayFlags::OPEN);
        }));
        out.wrap(Signal::new(true), page("detail").child(dialog))
    });
    surface.reconcile(FrameId(1));
    let store = surface.store();
    let detail = crate::mounted_node(&surface, "detail");
    let front = store.parent(detail).expect("foreground");
    let viewport = store.parent(front).expect("viewport");
    let mut batch = EventBatchBuf::new();
    for (event, x, us) in [(PointerDown, 6., 1_000), (PointerMove, 206., 201_000)] {
        batch.push_pointer(PointerEventInput::at(
            SurfaceId::ROOT, viewport, TimestampUs(us), event, x, 200.,
        ));
    }
    surface.dispatch_events(batch.as_validated());
    surface.reconcile(FrameId(2));
    assert!(!surface.run_in_runtime(|| screen.gesture().is_active()));
}
