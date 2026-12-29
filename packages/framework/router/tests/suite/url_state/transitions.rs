use super::*;
use nativeview_tables::tables::{SharedTransition, Transform};

fn x(surface: &ReactiveSurface, name: &str) -> f32 {
    let store = surface.store();
    let node = store.find_by_test_id(name).unwrap();
    let wrapper = store.parent(node).unwrap();
    store
        .try_row::<Transform>(wrapper)
        .map_or(0.0, |row| row.translate_x())
}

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

fn y(surface: &ReactiveSurface, name: &str) -> f32 {
    let store = surface.store();
    let node = store.find_by_test_id(name).unwrap();
    let wrapper = store.parent(node).unwrap();
    store
        .try_row::<Transform>(wrapper)
        .map_or(0.0, |row| row.translate_y())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AdaptiveRoute {
    Home,
    Sheet,
    Drawer,
    Split,
}

impl Routable for AdaptiveRoute {
    fn parse_path(path: &str, _query: &QueryParams) -> Option<Self> {
        match path {
            "/" => Some(Self::Home),
            "/sheet" => Some(Self::Sheet),
            "/drawer" => Some(Self::Drawer),
            "/split" => Some(Self::Split),
            _ => None,
        }
    }

    fn to_path(&self) -> String {
        match self {
            Self::Home => "/".into(),
            Self::Sheet => "/sheet".into(),
            Self::Drawer => "/drawer".into(),
            Self::Split => "/split".into(),
        }
    }

    fn render_mode(&self) -> RenderMode {
        match self {
            Self::Home => RenderMode::Ssg,
            Self::Sheet => RenderMode::Spa,
            Self::Drawer | Self::Split => RenderMode::Ssr,
        }
    }

    fn hydration_mode(&self) -> HydrationMode {
        match self {
            Self::Home => HydrationMode::Intent,
            Self::Drawer => HydrationMode::Paint,
            Self::Sheet | Self::Split => HydrationMode::Load,
        }
    }

    fn presentation(&self) -> RoutePresentation {
        match self {
            Self::Home => RoutePresentation::Push,
            Self::Sheet => RoutePresentation::Sheet,
            Self::Drawer => RoutePresentation::Drawer,
            Self::Split => RoutePresentation::Split,
        }
    }
}

#[test]
fn adaptive_presentations_sheet_drawer_split_honor_rtl_reduced_motion_and_rapid_toggle() {
    assert_eq!(AdaptiveRoute::Home.render_mode(), RenderMode::Ssg);
    assert_eq!(AdaptiveRoute::Home.hydration_mode(), HydrationMode::Intent);
    assert_eq!(AdaptiveRoute::Sheet.render_mode(), RenderMode::Spa);
    assert_eq!(AdaptiveRoute::Drawer.hydration_mode(), HydrationMode::Paint);

    for rtl in [false, true] {
        let handle = Rc::new(Cell::new(None));
        let out = handle.clone();
        let mut surface = ReactiveSurface::new(SID, move || {
            let out = out.clone();
            RouterProvider::new(AdaptiveRoute::Home, move |route: &AdaptiveRoute| {
                out.set(Some((use_router::<AdaptiveRoute>(), use_back_gesture_state())));
                Node::new().test_id(route.to_path())
            })
            .with_edge_swipe_back(EdgeSwipeConfig::new().rtl(rtl))
            .retention(RetentionPolicy::Unmount)
        });
        surface.reconcile(FrameId(1));
        let (nav, gesture) = handle.get().unwrap();

        // Compact viewport (400x600): Sheet slides vertically on Y, Drawer from leading edge X.
        surface.run_in_runtime(|| {
            gesture.set_viewport_bounds(0.0, 400.0);
            gesture.set_viewport_height(600.0);
            nav.push(AdaptiveRoute::Sheet).unwrap();
        });
        surface.reconcile(FrameId(2));
        assert_eq!(x(&surface, "/sheet"), 0.0);
        assert_eq!(y(&surface, "/sheet"), 600.0);

        // Mid-flight pop reversal while Sheet is still animating never desyncs.
        surface.tick(16);
        surface.reconcile(FrameId(3));
        surface.run_in_runtime(|| nav.pop().unwrap());
        surface.reconcile(FrameId(4));
        for i in 5..80 {
            surface.tick(i * 16);
            surface.reconcile(FrameId(i));
        }
        assert!(surface.store().find_by_test_id("/sheet").is_none());
        assert_eq!(x(&surface, "/"), 0.0);

        // Drawer slides from leading edge (-width LTR, +width RTL).
        surface.run_in_runtime(|| nav.push(AdaptiveRoute::Drawer).unwrap());
        surface.reconcile(FrameId(80));
        let drawer_start = if rtl { 400.0 } else { -400.0 };
        assert_eq!(x(&surface, "/drawer"), drawer_start);
        assert_eq!(y(&surface, "/drawer"), 0.0);
        for i in 81..160 {
            surface.tick(i * 16);
            surface.reconcile(FrameId(i));
        }
        assert_eq!(x(&surface, "/drawer"), 0.0);
        surface.run_in_runtime(|| nav.pop().unwrap());
        for i in 161..240 {
            surface.tick(i * 16);
            surface.reconcile(FrameId(i));
        }

        // Split on compact width (< 768) behaves as Push; on wide width (>= 768) keeps both
        // primary and detail panes mounted side-by-side with zero slide transform!
        surface.run_in_runtime(|| {
            gesture.set_viewport_bounds(0.0, 1024.0);
            nav.push(AdaptiveRoute::Split).unwrap();
        });
        surface.reconcile(FrameId(241));
        assert!(surface.store().find_by_test_id("/").is_some(), "primary stays mounted in wide split");
        assert!(surface.store().find_by_test_id("/split").is_some());
        assert_eq!(x(&surface, "/split"), 0.0);
        assert_eq!(x(&surface, "/"), 0.0);

        // Reduced motion disables slide flight on Sheet and Drawer.
        surface.run_in_runtime(|| {
            gesture.set_config(EdgeSwipeConfig::new().rtl(rtl).reduced_motion(true));
            gesture.set_viewport_bounds(0.0, 400.0);
            nav.push(AdaptiveRoute::Sheet).unwrap();
        });
        surface.reconcile(FrameId(242));
        assert_eq!(y(&surface, "/sheet"), 0.0);
        assert_eq!(x(&surface, "/sheet"), 0.0);
    }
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
fn sheet_and_drawer_drag_axes_backdrop_scrim_dialog_aria_and_wide_split_guards() {
    use nativeview_abi::{InteractionEvent, PointerEventInput};
    use nativeview_tables::tables::{Accessibility, AriaRole, Interaction};

    for rtl in [false, true] {
        let handle = Rc::new(Cell::new(None));
        let out = handle.clone();
        let asked: Rc<RefCell<Option<LeaveAttempt>>> = Rc::default();
        let question = Rc::clone(&asked);
        let dirty = Rc::new(Cell::new(None::<Signal<bool>>));
        let dirty_out = Rc::clone(&dirty);

        let mut surface = ReactiveSurface::new(SID, move || {
            let out = out.clone();
            let question = Rc::clone(&question);
            let dirty_out = Rc::clone(&dirty_out);
            RouterProvider::new(AdaptiveRoute::Home, move |route: &AdaptiveRoute| {
                out.set(Some((use_router::<AdaptiveRoute>(), use_back_gesture_state())));
                if *route == AdaptiveRoute::Sheet {
                    let flag = Signal::new(true);
                    dirty_out.set(Some(flag));
                    let q = Rc::clone(&question);
                    use_leave_guard(move || flag.get(), move |attempt| {
                        q.replace(Some(attempt));
                    });
                }
                Node::new().test_id(route.to_path())
            })
            .with_edge_swipe_back(EdgeSwipeConfig::new().rtl(rtl))
            .retention(RetentionPolicy::KeepStack { max_alive: 4 })
        });
        surface.reconcile(FrameId(1));
        let (nav, gesture) = handle.get().unwrap();

        // Focus Home before opening Sheet so closing restores focus back to Home.
        let home = surface.store().find_by_test_id("/").unwrap();
        let home_wrapper = surface.store().parent(home).unwrap();
        let container = surface.store().parent(home_wrapper).unwrap();
        let mut init_batch = EventBatchBuf::new();
        init_batch.push_layout(nativeview_abi::LayoutEventInput {
            surface: SID,
            node: container,
            timestamp: TimestampUs(1),
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 600.0,
        });
        init_batch.push_focus(SID, home_wrapper, TimestampUs(2));
        surface.dispatch_events(init_batch.as_validated());

        // Push Sheet and let entrance spring settle.
        surface.run_in_runtime(|| nav.push(AdaptiveRoute::Sheet).unwrap());
        surface.reconcile(FrameId(2));
        for i in 3..90 {
            surface.tick(i * 16);
            surface.reconcile(FrameId(i));
        }

        // At rest: previous route stays mounted underneath as Backdrop, Sheet wrapper carries
        // AriaRole::Dialog + modal(true) + autofocus(true).
        assert!(surface.store().find_by_test_id("/").is_some(), "backdrop stays mounted at rest");
        let sheet = surface.store().find_by_test_id("/sheet").unwrap();
        let sheet_wrapper = surface.store().parent(sheet).unwrap();
        let a11y = surface.store().try_row::<Accessibility>(sheet_wrapper).unwrap();
        assert_eq!(a11y.role(), Some(AriaRole::Dialog));
        assert!(a11y.modal());
        assert!(surface.store().try_row::<Interaction>(sheet_wrapper).unwrap().autofocus());

        // Clicking the backdrop scrim forwards to nav.pop(), intercepted by use_leave_guard!
        let home_children = surface.store().children(home_wrapper);
        let scrim = *home_children.last().unwrap();
        let mut press = EventBatchBuf::new();
        press.push_press(SID, scrim, TimestampUs(10), 10.0, 10.0);
        surface.dispatch_events(press.as_validated());
        assert!(asked.borrow().is_some(), "backdrop scrim press must invoke use_leave_guard");
        assert_eq!(surface.run_in_runtime(|| nav.current_route()), AdaptiveRoute::Sheet);

        // Clear guard -> downward vertical drag tracks Y 1:1 and commits pop!
        surface.run_in_runtime(|| {
            drop(asked.take());
            dirty.get().unwrap().set(false);
        });
        surface.reconcile(FrameId(91));
        let mut drag = EventBatchBuf::new();
        drag.push_pointer(PointerEventInput::at(
            SID, container, TimestampUs(100_000), InteractionEvent::PointerDown, 200.0, 100.0,
        ));
        drag.push_pointer(PointerEventInput::at(
            SID, container, TimestampUs(116_000), InteractionEvent::PointerMove, 200.0, 400.0,
        ));
        surface.dispatch_events(drag.as_validated());
        surface.reconcile(FrameId(92));
        assert_eq!(x(&surface, "/sheet"), 0.0);
        assert!((y(&surface, "/sheet") - 300.0).abs() < 1.0, "Sheet must track vertical finger drag");
        let mut up = EventBatchBuf::new();
        up.push_pointer(PointerEventInput::at(
            SID, container, TimestampUs(132_000), InteractionEvent::PointerUp, 200.0, 420.0,
        ));
        surface.dispatch_events(up.as_validated());
        surface.reconcile(FrameId(93));
        assert_eq!(surface.run_in_runtime(|| nav.current_route()), AdaptiveRoute::Home);
        for i in 94..180 {
            surface.tick(i * 16);
            surface.reconcile(FrameId(i));
        }
        let restored_row = surface.store().try_row::<Interaction>(home_wrapper).unwrap();
        assert!(
            restored_row.autofocus() && restored_row.focus_request().is_some(),
            "closing Sheet must restore focus to prior focused slot"
        );

        // Push Drawer, settle, then drag toward leading edge (-dx in LTR, +dx in RTL).
        surface.run_in_runtime(|| nav.push(AdaptiveRoute::Drawer).unwrap());
        surface.reconcile(FrameId(181));
        for i in 182..260 {
            surface.tick(i * 16);
            surface.reconcile(FrameId(i));
        }
        let (start_x, mid_x, end_x) = if rtl { (100.0, 260.0, 280.0) } else { (300.0, 140.0, 120.0) };
        let mut d_drag = EventBatchBuf::new();
        d_drag.push_pointer(PointerEventInput::at(
            SID, container, TimestampUs(200_000), InteractionEvent::PointerDown, start_x, 200.0,
        ));
        d_drag.push_pointer(PointerEventInput::at(
            SID, container, TimestampUs(216_000), InteractionEvent::PointerMove, mid_x, 200.0,
        ));
        surface.dispatch_events(d_drag.as_validated());
        surface.reconcile(FrameId(261));
        let expected_dx = mid_x - start_x;
        assert!(
            (x(&surface, "/drawer") - expected_dx).abs() < 1.0,
            "Drawer must follow leading-edge finger 1:1 (rtl={rtl}): got {}, expected {expected_dx}",
            x(&surface, "/drawer")
        );
        let mut d_up = EventBatchBuf::new();
        d_up.push_pointer(PointerEventInput::at(
            SID, container, TimestampUs(232_000), InteractionEvent::PointerUp, end_x, 200.0,
        ));
        surface.dispatch_events(d_up.as_validated());
        surface.reconcile(FrameId(262));
        assert_eq!(surface.run_in_runtime(|| nav.current_route()), AdaptiveRoute::Home);

        // Wide Split: edge swipe is NOT hijacked and popping out has NO Push departure animation!
        surface.run_in_runtime(|| {
            gesture.set_viewport_bounds(0.0, 1024.0);
            nav.push(AdaptiveRoute::Split).unwrap();
        });
        surface.reconcile(FrameId(263));
        let mut split_drag = EventBatchBuf::new();
        split_drag.push_pointer(PointerEventInput::at(
            SID, container, TimestampUs(300_000), InteractionEvent::PointerDown,
            if rtl { 1010.0 } else { 10.0 }, 200.0,
        ));
        split_drag.push_pointer(PointerEventInput::at(
            SID, container, TimestampUs(316_000), InteractionEvent::PointerMove,
            if rtl { 700.0 } else { 300.0 }, 200.0,
        ));
        surface.dispatch_events(split_drag.as_validated());
        assert!(!surface.run_in_runtime(|| gesture.is_active()));
        surface.run_in_runtime(|| nav.pop().unwrap());
        surface.reconcile(FrameId(264));
        assert_eq!(x(&surface, "/"), 0.0);
    }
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
fn sheet_and_drawer_coordinate_hit_test_reaches_backdrop_scrim_and_card_independently() {
    use nativeview_backend_headless::HeadlessBackend;
    use nativeview_engine::{StoreBackend, Viewport};
    use nativeview_style::TypedStyle;

    let handle = Rc::new(Cell::new(None));
    let out = handle.clone();
    let asked: Rc<RefCell<Option<LeaveAttempt>>> = Rc::default();
    let question = Rc::clone(&asked);
    let dirty = Rc::new(Cell::new(None::<Signal<bool>>));
    let dirty_out = Rc::clone(&dirty);
    let card_taps = Rc::new(Cell::new(0u32));
    let card_taps_cb = Rc::clone(&card_taps);

    let mut surface = ReactiveSurface::new(SID, move || {
        let out = out.clone();
        let question = Rc::clone(&question);
        let dirty_out = Rc::clone(&dirty_out);
        let card_taps_cb = Rc::clone(&card_taps_cb);
        RouterProvider::new(AdaptiveRoute::Home, move |route: &AdaptiveRoute| {
            out.set(Some(use_router::<AdaptiveRoute>()));
            match route {
                AdaptiveRoute::Home => Node::new()
                    .test_id("home_card")
                    .style(TypedStyle::new().width_pct(100.0).height_pct(100.0)),
                AdaptiveRoute::Sheet => {
                    let flag = Signal::new(true);
                    dirty_out.set(Some(flag));
                    let q = Rc::clone(&question);
                    use_leave_guard(move || flag.get(), move |attempt| {
                        q.replace(Some(attempt));
                    });
                    let taps = Rc::clone(&card_taps_cb);
                    Node::new()
                        .test_id("sheet_card")
                        .on_press(move |_| taps.set(taps.get() + 1))
                        .style(
                            TypedStyle::new()
                                .position_absolute()
                                .inset_left_px(0.0)
                                .inset_right_px(0.0)
                                .inset_bottom_px(0.0)
                                .height_px(250.0),
                        )
                }
                AdaptiveRoute::Drawer => {
                    let taps = Rc::clone(&card_taps_cb);
                    Node::new()
                        .test_id("drawer_card")
                        .on_press(move |_| taps.set(taps.get() + 1))
                        .style(
                            TypedStyle::new()
                                .position_absolute()
                                .inset_top_px(0.0)
                                .inset_bottom_px(0.0)
                                .inset_left_px(0.0)
                                .width_px(240.0),
                        )
                }
                AdaptiveRoute::Split => Node::new().test_id("split_card"),
            }
        })
        .with_edge_swipe_back(EdgeSwipeConfig::new().reduced_motion(true))
        .retention(RetentionPolicy::KeepStack { max_alive: 4 })
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SID,
        Viewport {
            width: 400.0,
            height: 600.0,
            scale_factor: 1.0,
        },
    );
    surface.commit_to(FrameId(1), &mut backend).unwrap();
    let nav = handle.get().unwrap();

    // 1. Push partial-height Sheet (bottom 250px of 400x600 viewport).
    surface.run_in_runtime(|| nav.push(AdaptiveRoute::Sheet).unwrap());
    surface.commit_to(FrameId(2), &mut backend).unwrap();

    let sheet_card = surface.store().find_by_test_id("sheet_card").unwrap();
    let home_card = surface.store().find_by_test_id("home_card").unwrap();
    let home_wrapper = surface.store().parent(home_card).unwrap();
    let scrim = *surface.store().children(home_wrapper).last().unwrap();

    // Coordinate hit-test inside the Sheet card (y = 480 in [350..600]) hits sheet_card, NOT scrim!
    let hit_inside = backend.hit_test(surface.store(), 200.0, 480.0);
    assert_eq!(hit_inside, Some(sheet_card), "tap inside sheet card must hit sheet_card");
    let mut press_card = EventBatchBuf::new();
    press_card.push_press(SID, hit_inside.unwrap(), TimestampUs(1), 200.0, 480.0);
    surface.dispatch_events(press_card.as_validated());
    assert_eq!(card_taps.get(), 1);
    assert!(asked.borrow().is_none(), "pressing sheet card must not trigger backdrop dismiss");
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), AdaptiveRoute::Sheet);

    // Coordinate hit-test in dimmed region ABOVE the Sheet (y = 100 < 350) MUST hit the scrim!
    let hit_backdrop = backend.hit_test(surface.store(), 200.0, 100.0);
    assert_eq!(
        hit_backdrop,
        Some(scrim),
        "tap outside partial-height sheet must pass through Active wrapper and hit backdrop scrim"
    );
    let mut press_scrim = EventBatchBuf::new();
    press_scrim.push_press(SID, hit_backdrop.unwrap(), TimestampUs(2), 200.0, 100.0);
    surface.dispatch_events(press_scrim.as_validated());
    assert!(asked.borrow().is_some(), "backdrop scrim hit must invoke use_leave_guard");
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), AdaptiveRoute::Sheet);

    // Clear guard and tap dimmed backdrop again -> dismisses back to Home!
    surface.run_in_runtime(|| {
        drop(asked.take());
        dirty.get().unwrap().set(false);
    });
    surface.commit_to(FrameId(3), &mut backend).unwrap();
    let hit_backdrop2 = backend.hit_test(surface.store(), 200.0, 100.0).unwrap();
    assert_eq!(hit_backdrop2, scrim);
    let mut press_scrim2 = EventBatchBuf::new();
    press_scrim2.push_press(SID, hit_backdrop2, TimestampUs(3), 200.0, 100.0);
    surface.dispatch_events(press_scrim2.as_validated());
    surface.commit_to(FrameId(4), &mut backend).unwrap();
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), AdaptiveRoute::Home);

    // 2. Push partial-width Drawer (left 240px of 400x600 viewport).
    surface.run_in_runtime(|| nav.push(AdaptiveRoute::Drawer).unwrap());
    surface.commit_to(FrameId(5), &mut backend).unwrap();
    let drawer_card = surface.store().find_by_test_id("drawer_card").unwrap();

    // Tap inside Drawer (x = 100 < 240) hits drawer_card, does NOT dismiss!
    assert_eq!(backend.hit_test(surface.store(), 100.0, 300.0), Some(drawer_card));
    let mut press_drawer = EventBatchBuf::new();
    press_drawer.push_press(SID, drawer_card, TimestampUs(4), 100.0, 300.0);
    surface.dispatch_events(press_drawer.as_validated());
    assert_eq!(card_taps.get(), 2);
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), AdaptiveRoute::Drawer);

    // Tap in dimmed area to the RIGHT of Drawer (x = 340 > 240) hits scrim and dismisses!
    let hit_drawer_scrim = backend.hit_test(surface.store(), 340.0, 300.0);
    assert_eq!(
        hit_drawer_scrim,
        Some(scrim),
        "tap outside partial-width drawer must hit backdrop scrim"
    );
    let mut press_drawer_scrim = EventBatchBuf::new();
    press_drawer_scrim.push_press(SID, hit_drawer_scrim.unwrap(), TimestampUs(5), 340.0, 300.0);
    surface.dispatch_events(press_drawer_scrim.as_validated());
    surface.commit_to(FrameId(6), &mut backend).unwrap();
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), AdaptiveRoute::Home);
}

#[test]
fn presentation_drag_rejects_opposite_direction_scroll_and_zero_velocity_or_zero_progress_commits() {
    use nativeview_abi::{InteractionEvent, PointerEventInput};

    let handle = Rc::new(Cell::new(None));
    let out = handle.clone();
    let mut surface = ReactiveSurface::new(SID, move || {
        let out = out.clone();
        RouterProvider::new(AdaptiveRoute::Home, move |route: &AdaptiveRoute| {
            out.set(Some((use_router::<AdaptiveRoute>(), use_back_gesture_state())));
            Node::new().test_id(route.to_path())
        })
        .with_edge_swipe_back(EdgeSwipeConfig::new().commit_velocity(0.0))
        .retention(RetentionPolicy::KeepStack { max_alive: 4 })
    });
    surface.reconcile(FrameId(1));
    let (nav, gesture) = handle.get().unwrap();
    let home = surface.store().find_by_test_id("/").unwrap();
    let home_wrapper = surface.store().parent(home).unwrap();
    let container = surface.store().parent(home_wrapper).unwrap();
    let mut layout = EventBatchBuf::new();
    layout.push_layout(nativeview_abi::LayoutEventInput {
        surface: SID,
        node: container,
        timestamp: TimestampUs(1),
        x: 0.0,
        y: 0.0,
        width: 400.0,
        height: 600.0,
    });
    surface.dispatch_events(layout.as_validated());

    // Push Sheet and let it settle.
    surface.run_in_runtime(|| nav.push(AdaptiveRoute::Sheet).unwrap());
    surface.reconcile(FrameId(2));
    for i in 3..80 {
        surface.tick(i * 16);
        surface.reconcile(FrameId(i));
    }

    // 1. Opposite-direction scroll UP past drag_slop then reversing DOWN must NOT hijack Sheet!
    let mut opp = EventBatchBuf::new();
    opp.push_pointer(PointerEventInput::at(
        SID, container, TimestampUs(10_000), InteractionEvent::PointerDown, 200.0, 300.0,
    ));
    opp.push_pointer(PointerEventInput::at(
        SID, container, TimestampUs(26_000), InteractionEvent::PointerMove, 200.0, 260.0,
    ));
    opp.push_pointer(PointerEventInput::at(
        SID, container, TimestampUs(42_000), InteractionEvent::PointerMove, 200.0, 580.0,
    ));
    opp.push_pointer(PointerEventInput::at(
        SID, container, TimestampUs(58_000), InteractionEvent::PointerUp, 200.0, 580.0,
    ));
    surface.dispatch_events(opp.as_validated());
    assert!(!surface.run_in_runtime(|| gesture.is_active()));
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), AdaptiveRoute::Sheet);

    // 2. With commit_velocity == 0.0, small downward drag (p = 0.05 < 0.35) MUST NOT commit!
    let mut small_vel0 = EventBatchBuf::new();
    small_vel0.push_pointer(PointerEventInput::at(
        SID, container, TimestampUs(100_000), InteractionEvent::PointerDown, 200.0, 100.0,
    ));
    small_vel0.push_pointer(PointerEventInput::at(
        SID, container, TimestampUs(116_000), InteractionEvent::PointerMove, 200.0, 130.0,
    ));
    small_vel0.push_pointer(PointerEventInput::at(
        SID, container, TimestampUs(132_000), InteractionEvent::PointerUp, 200.0, 130.0,
    ));
    surface.dispatch_events(small_vel0.as_validated());
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), AdaptiveRoute::Sheet);

    // 3. Fast flick reversed back to p == 0.0 with non-zero commit_velocity MUST NOT commit!
    surface.run_in_runtime(|| gesture.set_config(EdgeSwipeConfig::new().commit_velocity(100.0)));
    let mut rev_zero = EventBatchBuf::new();
    rev_zero.push_pointer(PointerEventInput::at(
        SID, container, TimestampUs(200_000), InteractionEvent::PointerDown, 200.0, 200.0,
    ));
    rev_zero.push_pointer(PointerEventInput::at(
        SID, container, TimestampUs(216_000), InteractionEvent::PointerMove, 200.0, 320.0,
    ));
    rev_zero.push_pointer(PointerEventInput::at(
        SID, container, TimestampUs(232_000), InteractionEvent::PointerMove, 200.0, 180.0,
    ));
    rev_zero.push_pointer(PointerEventInput::at(
        SID, container, TimestampUs(240_000), InteractionEvent::PointerUp, 200.0, 200.0,
    ));
    surface.dispatch_events(rev_zero.as_validated());
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), AdaptiveRoute::Sheet);

    // 4. Opposite-direction drag RIGHT in LTR Drawer then reversing LEFT must NOT hijack!
    surface.run_in_runtime(|| nav.push(AdaptiveRoute::Drawer).unwrap());
    surface.reconcile(FrameId(81));
    for i in 82..160 {
        surface.tick(i * 16);
        surface.reconcile(FrameId(i));
    }
    let mut drawer_opp = EventBatchBuf::new();
    drawer_opp.push_pointer(PointerEventInput::at(
        SID, container, TimestampUs(300_000), InteractionEvent::PointerDown, 150.0, 200.0,
    ));
    drawer_opp.push_pointer(PointerEventInput::at(
        SID, container, TimestampUs(316_000), InteractionEvent::PointerMove, 190.0, 200.0,
    ));
    drawer_opp.push_pointer(PointerEventInput::at(
        SID, container, TimestampUs(332_000), InteractionEvent::PointerMove, 10.0, 200.0,
    ));
    drawer_opp.push_pointer(PointerEventInput::at(
        SID, container, TimestampUs(348_000), InteractionEvent::PointerUp, 10.0, 200.0,
    ));
    surface.dispatch_events(drawer_opp.as_validated());
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), AdaptiveRoute::Drawer);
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
