//! Interactive presentation axes, backdrop hit testing, and split-layout behavior.

use super::*;

fn y(surface: &ReactiveSurface, name: &str) -> f32 {
    crate::wrapper_translation(surface, name).1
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
