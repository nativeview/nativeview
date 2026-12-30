use super::*;
use nativeview_tables::tables::SharedTransition;
use crate::page_translation as x;

mod beside;
mod presentations;

#[test]
fn nested_swipe_moves_only_the_page_and_back_finishes_from_the_finger() {
    for rtl in [false, true] {
        let handle = Rc::new(Cell::new(None));
        let out = handle.clone();
        let mut surface = ReactiveSurface::new(SID, move || {
            RouterProvider::new(doc("a"), move |_| {
                out.set(Some((use_router::<App>(), use_back_gesture_state())));
                Node::new().test_id("frame").child(
                    Outlet::nested(nested, |page| Node::new().test_id(page.to_path()))
                        .retention(RetentionPolicy::Unmount),
                )
            })
            .with_edge_swipe_back(EdgeSwipeConfig::new().rtl(rtl))
        });
        surface.reconcile(FrameId(1));
        let (nav, gesture) = handle.get().unwrap();
        let page = surface.store().find_by_test_id("/documents/a").unwrap();
        let wrapper = surface.store().parent(page).unwrap();
        let pane = surface.store().parent(wrapper).unwrap();
        let mut batch = EventBatchBuf::new();
        batch.push_layout(nativeview_abi::LayoutEventInput {
            surface: SID, node: pane, timestamp: TimestampUs(1),
            x: 100.0, y: 0.0, width: 400.0, height: 600.0,
        });
        surface.dispatch_events(batch.as_validated());
        surface.run_in_runtime(|| {
            gesture.set_viewport_width(900.0);
            nav.push(doc("b")).unwrap();
        });
        surface.reconcile(FrameId(2));
        let dir = if rtl { -1.0 } else { 1.0 };
        assert_eq!(x(&surface, "/documents/b"), dir * 400.0);
        assert_eq!(x(&surface, "frame"), 0.0);
        for i in 3..70 {
            surface.tick(i * 16);
            surface.reconcile(FrameId(i));
        }
        assert!(surface.store().find_by_test_id("/documents/a").is_none());
        surface.run_in_runtime(|| gesture.apply_external_progress(0.5, true));
        surface.reconcile(FrameId(70));
        assert_eq!(x(&surface, "frame"), 0.0);
        assert_eq!(x(&surface, "/documents/b"), dir * 200.0);
        assert!((x(&surface, "/documents/a") + dir * 60.0).abs() < 0.01);
        surface.run_in_runtime(|| {
            nav.pop().unwrap();
        });
        surface.reconcile(FrameId(71));
        assert!(!surface.run_in_runtime(|| gesture.is_active()));
        assert_eq!(x(&surface, "/documents/b"), dir * 200.0);
        for i in 72..140 {
            surface.tick(i * 16);
            surface.reconcile(FrameId(i));
        }
        assert!(surface.store().find_by_test_id("/documents/b").is_none());
        assert_eq!(x(&surface, "/documents/a"), 0.0);
        surface.run_in_runtime(|| {
            gesture.set_config(EdgeSwipeConfig::new().reduced_motion(true));
            nav.push(doc("c")).unwrap();
        });
        surface.reconcile(FrameId(140));
        assert_eq!(x(&surface, "/documents/c"), 0.0);
        assert!(surface.store().find_by_test_id("/documents/a").is_none());
    }
}

#[test]
fn zoom_dismissal_follows_guard_changes_without_remounting_the_destination() {
    let handle = Rc::new(Cell::new(None));
    let out = handle.clone();
    let asked = Rc::new(RefCell::new(None));
    let question = asked.clone();
    let mut surface = ReactiveSurface::new(SID, move || {
        RouterProvider::new(App::Home, move |route| {
            let dirty = Signal::new(false);
            out.set(Some((use_router::<App>(), dirty)));
            let question = question.clone();
            if *route == App::Home {
                return AnyView::new(Text("home"));
            }
            use_leave_guard(
                move || dirty.get(),
                move |attempt| {
                    question.replace(Some(attempt));
                },
            );
            AnyView::new(Hero::zoom_destination("cover", Text("detail")).test_id("zoom"))
        })
    });
    surface.reconcile(FrameId(1));
    let nav = handle.get().unwrap().0;
    surface.run_in_runtime(|| nav.push(doc("a")).unwrap());
    surface.reconcile(FrameId(2));
    let dirty = handle.get().unwrap().1;
    let node = surface.store().find_by_test_id("zoom").unwrap();
    for (i, held) in [false, true, false, true].into_iter().enumerate() {
        surface.run_in_runtime(|| dirty.set(held));
        surface.reconcile(FrameId(3 + i as u64));
        assert_eq!(
            surface
                .store()
                .try_row::<SharedTransition>(node)
                .unwrap()
                .prevent_dismiss(),
            held
        );
    }
    surface.run_in_runtime(|| {
        assert_eq!(nav.pop(), Err(NavigationError::Held));
        let rejected = asked.take().unwrap();
        assert_eq!(nav.pop(), Err(NavigationError::Held));
        assert!(!rejected.proceed());
        assert!(asked.take().unwrap().proceed());
        assert_eq!(nav.current_route(), App::Home);
    });
}

#[test]
fn link_prefetch_strategies_and_router_on_prefetch_deduplicate_per_route() {
    use nativeview_abi::{InteractionEvent, PointerEventInput};

    let prefetched: Rc<RefCell<Vec<String>>> = Rc::default();
    let log = Rc::clone(&prefetched);
    let nav_slot = Rc::new(Cell::new(None));
    let nav_out = nav_slot.clone();

    let mut surface = ReactiveSurface::new(SID, move || {
        let log = Rc::clone(&log);
        let nav_out = nav_out.clone();
        RouterProvider::new(App::Home, move |_| {
            nav_out.set(Some(use_router::<App>()));
            Node::new()
                .child(
                    Link::new(doc("a"), Text("Intent A1"))
                        .test_id("link_a1")
                        .prefetch_strategy(PrefetchStrategy::Intent),
                )
                .child(
                    Link::new(doc("a"), Text("Intent A2"))
                        .test_id("link_a2")
                        .prefetch_strategy(PrefetchStrategy::Intent),
                )
                .child(
                    Link::new(doc("b"), Text("Down B"))
                        .test_id("link_b")
                        .prefetch_strategy(PrefetchStrategy::PointerDown),
                )
                .child(
                    Link::new(doc("c"), Text("None C"))
                        .test_id("link_c")
                        .prefetch_strategy(PrefetchStrategy::None),
                )
                .child(
                    Link::new(doc("d"), Text("Viewport D"))
                        .test_id("link_d")
                        .prefetch_strategy(PrefetchStrategy::Viewport),
                )
        })
        .on_prefetch(move |route| log.borrow_mut().push(route.to_path()))
    });
    surface.reconcile(FrameId(1));

    let fire_ptr = |surface: &mut ReactiveSurface, tid: &str, kind: InteractionEvent| {
        let node = surface.store().find_by_test_id(tid).unwrap();
        let mut batch = EventBatchBuf::new();
        batch.push_pointer(PointerEventInput::at(
            SID,
            node,
            TimestampUs(1),
            kind,
            10.0,
            10.0,
        ));
        surface.dispatch_events(batch.as_validated());
    };

    // Hovering link_a1 then link_a2 (same destination route!) invokes `on_prefetch` ONCE!
    fire_ptr(&mut surface, "link_a1", InteractionEvent::PointerEnter);
    fire_ptr(&mut surface, "link_a1", InteractionEvent::PointerDown);
    fire_ptr(&mut surface, "link_a2", InteractionEvent::PointerEnter);
    assert_eq!(prefetched.borrow().as_slice(), ["/projects/7/documents/a"]);

    // PointerDown strategy ignores PointerEnter, fires on PointerDown.
    fire_ptr(&mut surface, "link_b", InteractionEvent::PointerEnter);
    assert_eq!(prefetched.borrow().len(), 1);
    fire_ptr(&mut surface, "link_b", InteractionEvent::PointerDown);
    assert_eq!(
        prefetched.borrow().as_slice(),
        ["/projects/7/documents/a", "/projects/7/documents/b"]
    );

    // PrefetchStrategy::None fires on neither hover nor pointerdown.
    fire_ptr(&mut surface, "link_c", InteractionEvent::PointerEnter);
    fire_ptr(&mut surface, "link_c", InteractionEvent::PointerDown);
    assert_eq!(prefetched.borrow().len(), 2);

    // Viewport strategy fires once on visible layout.
    let link_d = surface.store().find_by_test_id("link_d").unwrap();
    let mut layout_batch = EventBatchBuf::new();
    layout_batch.push_layout(nativeview_abi::LayoutEventInput {
        surface: SID,
        node: link_d,
        timestamp: TimestampUs(2),
        x: 0.0,
        y: 0.0,
        width: 120.0,
        height: 40.0,
    });
    surface.dispatch_events(layout_batch.as_validated());
    assert_eq!(prefetched.borrow().last().map(String::as_str), Some("/projects/7/documents/d"));

    // Imperative `Navigator::prefetch` deduplicates with link prefetches on the same rev.
    let nav = nav_slot.get().unwrap();
    surface.run_in_runtime(|| nav.prefetch(&doc("a")));
    assert_eq!(prefetched.borrow().len(), 3);
}

#[test]
fn query_state_and_url_param_roundtrip_omit_default_and_allocate_zero_when_unchanged() {
    type QueryHandles = (Navigator<App>, QueryState<Page, String>, UrlParam<Page, u32>);
    let handles: Slot<QueryHandles> = Rc::default();
    let out = Rc::clone(&handles);

    let mut surface = ReactiveSurface::new(SID, move || {
        let out = Rc::clone(&out);
        RouterProvider::new(doc("a"), move |_| {
            let out = Rc::clone(&out);
            Outlet::nested(nested, move |_| {
                let nav = use_router::<App>();
                let side = use_query_state::<Page, String>("side", "overview".to_owned());
                let sel = use_url_param::<Page, u32>("selected");
                *out.borrow_mut() = Some((nav, side, sel));
                Text("doc")
            })
        })
    });
    surface.reconcile(FrameId(1));

    let (nav, side, sel) = handles.borrow().as_ref().cloned().unwrap();
    surface.run_in_runtime(|| {
        assert_eq!(side.get(), "overview");
        assert_eq!(sel.get(), None);

        assert!(side.set("notes".to_owned()));
        assert_eq!(nav.current_route().to_path(), "/projects/7/documents/a?side=notes");
    });
    surface.reconcile(FrameId(2));
    surface.run_in_runtime(|| {
        assert!(sel.push(Some(42)));
        assert_eq!(
            nav.current_route().to_path(),
            "/projects/7/documents/a?side=notes&selected=42"
        );
    });
    surface.reconcile(FrameId(3));

    // Warm the lazy memos once, then verify unchanged steady-state writes perform 0 allocations!
    surface.run_in_runtime(|| {
        assert_eq!(sel.get(), Some(42));
        assert_eq!(side.get(), "notes");
        let (_, allocs_param) = nativeview_test_support::count_allocs(|| assert!(sel.set(Some(42))));
        assert_eq!(allocs_param, 0, "unchanged UrlParam::set must allocate 0 times");
        let unchanged = "notes".to_owned();
        let (_, allocs_state) =
            nativeview_test_support::count_allocs(|| assert!(side.set(unchanged)));
        assert_eq!(allocs_state, 0, "unchanged QueryState::set must allocate 0 times");
    });

    // Setting QueryState back to default removes the parameter cleanly from the URL.
    surface.run_in_runtime(|| {
        assert!(side.reset());
        assert_eq!(
            nav.current_route().to_path(),
            "/projects/7/documents/a?selected=42"
        );
        // Back restores the previous history entry.
        nav.pop().unwrap();
        assert_eq!(nav.current_route().to_path(), "/projects/7/documents/a?side=notes");
    });
}

#[test]
fn pre_seeded_stack_pop_restores_window_scroll_offset() {
    use nativeview_router::Step;

    let mut router = RouterState::new(App::Home);
    router.push(doc("a")).unwrap();
    let backend = MemoryHistoryBackend::new("/projects/7/documents/a");
    let mut adapter = WebHistoryAdapter::new("", backend);
    adapter.resume(&mut router);

    // Scroll Home after popping once, push forward, then pop back to a pre-seeded entry.
    adapter.backend_mut().scroll_window(0, 250);
    let pop_plan = router.plan(Step::Pop).unwrap();
    adapter.commit(&mut router, pop_plan);
    assert_eq!(router.current_route(), &App::Home);

    adapter.backend_mut().scroll_window(12, 480);
    let push_plan = router.plan(Step::Push(doc("b"))).unwrap();
    adapter.commit(&mut router, push_plan);
    assert_eq!(adapter.backend().window_offset(), Some((0.0, 0.0)));

    let back_plan = router.plan(Step::Pop).unwrap();
    adapter.commit(&mut router, back_plan);
    assert_eq!(adapter.backend().window_offset(), Some((12.0, 480.0)));
}

#[test]
fn query_state_and_url_param_strip_malformed_or_explicit_defaults_and_survive_disposal() {
    type QueryHandles = (Navigator<App>, QueryState<Page, String>, UrlParam<Page, u32>);
    let handles: Slot<QueryHandles> = Rc::default();
    let out = Rc::clone(&handles);

    // Start with explicit default `side=overview` AND malformed `selected=abc` in the URL!
    let start = App::parse_path(
        "/projects/7/documents/a",
        &QueryParams::from_uri("/projects/7/documents/a?side=overview&selected=abc").unwrap().1,
    )
    .unwrap();
    let mut surface = ReactiveSurface::new(SID, move || {
        let out = Rc::clone(&out);
        RouterProvider::new(start.clone(), move |_| {
            let out = Rc::clone(&out);
            Outlet::nested(nested, move |_| {
                let nav = use_router::<App>();
                let side = use_query_state::<Page, String>("side", "overview".to_owned());
                let sel = use_url_param::<Page, u32>("selected");
                *out.borrow_mut() = Some((nav, side, sel));
                Text("doc")
            })
        })
        .retention(RetentionPolicy::Unmount)
    });
    surface.reconcile(FrameId(1));

    let (nav, side, sel) = handles.borrow().as_ref().cloned().unwrap();
    surface.run_in_runtime(|| {
        assert_eq!(side.get(), "overview");
        assert_eq!(sel.get(), None);
        // Resetting explicit default strips `side=overview` even though parsed value == default!
        assert!(side.reset());
        assert!(!nav.current_route().to_path().contains("side="));
        // Clearing malformed `selected=abc` strips `selected` even though parsed value == None!
        assert!(sel.clear());
        assert_eq!(nav.current_route().to_path(), "/projects/7/documents/a");
    });

    // Navigate away so the nested screen scope is disposed; calls must return `false`, never panic!
    surface.run_in_runtime(|| nav.push(App::Home).unwrap());
    surface.reconcile(FrameId(2));
    surface.run_in_runtime(|| {
        assert!(!side.reset());
        assert!(!side.set("notes".to_owned()));
        assert!(!sel.clear());
        assert!(!sel.set(Some(5)));
    });
}

#[test]
fn viewport_prefetch_skips_offscreen_links_until_intersecting_viewport() {
    let prefetched: Rc<RefCell<Vec<String>>> = Rc::default();
    let log = Rc::clone(&prefetched);
    let gesture_slot = Rc::new(Cell::new(None::<BackGestureState>));
    let g_out = gesture_slot.clone();

    let mut surface = ReactiveSurface::new(SID, move || {
        let log = Rc::clone(&log);
        let g_out = g_out.clone();
        RouterProvider::new(App::Home, move |_| {
            g_out.set(Some(use_back_gesture_state()));
            Link::new(doc("far"), Text("Far"))
                .test_id("far_link")
                .prefetch_strategy(PrefetchStrategy::Viewport)
        })
        .on_prefetch(move |route| log.borrow_mut().push(route.to_path()))
    });
    surface.reconcile(FrameId(1));

    let g = gesture_slot.get().unwrap();
    surface.run_in_runtime(|| {
        g.set_viewport_bounds(0.0, 400.0);
        g.set_viewport_height(600.0);
    });
    let link = surface.store().find_by_test_id("far_link").unwrap();

    // Off-screen below fold (y = 1200 >= 600): must NOT prefetch!
    let mut offscreen = EventBatchBuf::new();
    offscreen.push_layout(nativeview_abi::LayoutEventInput {
        surface: SID,
        node: link,
        timestamp: TimestampUs(1),
        x: 0.0,
        y: 1200.0,
        width: 120.0,
        height: 40.0,
    });
    surface.dispatch_events(offscreen.as_validated());
    assert!(prefetched.borrow().is_empty(), "offscreen link must not prefetch");

    // Scrolled into viewport (y = 300 < 600): prefetches ONCE!
    let mut onscreen = EventBatchBuf::new();
    onscreen.push_layout(nativeview_abi::LayoutEventInput {
        surface: SID,
        node: link,
        timestamp: TimestampUs(2),
        x: 0.0,
        y: 300.0,
        width: 120.0,
        height: 40.0,
    });
    surface.dispatch_events(onscreen.as_validated());
    assert_eq!(prefetched.borrow().as_slice(), ["/projects/7/documents/far"]);
}

#[test]
fn pre_seeded_stack_pop_without_saved_scroll_uses_anchor_when_present() {
    use nativeview_router::{ScrollTarget, Step};

    define_routes! {
        enum AnchoredRoute {
            #[route("/doc")]
            Doc { #[fragment] section: Option<String> },
            #[route("/other")]
            Other,
        }
    }

    let anchored = AnchoredRoute::Doc {
        section: Some("sec-2".to_owned()),
    };
    let mut router = RouterState::new(anchored);
    router.push(AnchoredRoute::Other).unwrap();
    let backend = MemoryHistoryBackend::new("/other");
    let mut adapter = WebHistoryAdapter::new("", backend);
    adapter.resume(&mut router);

    adapter.backend_mut().clear_scroll_events();
    let pop_plan = router.plan(Step::Pop).unwrap();
    adapter.commit(&mut router, pop_plan);
    assert_eq!(
        adapter.backend().last_scroll(),
        Some(&ScrollTarget::Anchor("sec-2".to_owned())),
        "pre-seeded pop to a #fragment URL with no saved scroll must scroll_to_anchor, not scroll_to_top"
    );
}
