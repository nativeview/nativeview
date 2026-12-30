use super::*;

#[test]
fn nav_direction_and_all_route_transition_presets_rtl_midflight_and_reduced_motion() {
    // 1. Authoritative NavDirection across stack operations.
    let mut router = RouterState::new(ParityRoute::Home);
    assert_eq!(router.snapshot().direction, NavDirection::Replace);
    assert_eq!(router.push(ParityRoute::List).unwrap().direction, NavDirection::Forward);
    assert_eq!(router.push(ParityRoute::User(1)).unwrap().direction, NavDirection::Forward);
    assert_eq!(router.replace(ParityRoute::User(2)).unwrap().direction, NavDirection::Replace);
    assert_eq!(router.pop().unwrap().direction, NavDirection::Backward);
    assert_eq!(router.go(0).unwrap().direction, NavDirection::Replace);
    assert_eq!(router.push(ParityRoute::FadePage).unwrap().direction, NavDirection::Forward);
    assert_eq!(router.go(-1).unwrap().direction, NavDirection::Backward);
    assert_eq!(router.go(1).unwrap().direction, NavDirection::Forward);
    assert_eq!(router.open_modal(ParityRoute::Modal(1)).unwrap().direction, NavDirection::Forward);
    assert_eq!(router.dismiss_modal().unwrap().direction, NavDirection::Backward);
    assert_eq!(router.pop_to_root().unwrap().direction, NavDirection::Backward);

    // 2. Per-route presets in live Outlet (LTR + RTL + Fade + SlideFromBottom + Flip + None +
    //    Spring + Replace cross-fade + mid-flight reversal + edge-swipe grab + reduced motion).
    for rtl in [false, true] {
        let dir = if rtl { -1.0 } else { 1.0 };
        let nav_slot = Rc::new(Cell::new(None));
        let gest_slot = Rc::new(Cell::new(None));
        let nc = Rc::clone(&nav_slot);
        let gc = Rc::clone(&gest_slot);

        let mut surface = ReactiveSurface::new(SID, move || {
            let nc = Rc::clone(&nc);
            let gc = Rc::clone(&gc);
            RouterProvider::new(ParityRoute::Home, move |route| {
                nc.set(Some(use_router::<ParityRoute>()));
                gc.set(Some(use_back_gesture()));
                Node::new()
                    .test_id(format!("screen:{}", route.to_path()))
                    .child(Text(route.to_path()))
            })
            .retention(RetentionPolicy::KeepStack { max_alive: 6 })
            .with_edge_swipe_back(EdgeSwipeConfig::new().rtl(rtl))
        });
        surface.reconcile(FrameId(1));
        layout_outlet(&mut surface, 400.0, 800.0);
        let nav = nav_slot.get().unwrap();
        let gesture = gest_slot.get().unwrap();

        // Forward SlideHorizontal (Default): starts at +400 (LTR) / -400 (RTL).
        surface.run_in_runtime(|| nav.push(ParityRoute::List).unwrap());
        surface.reconcile(FrameId(2));
        assert_eq!(surface.run_in_runtime(|| nav.last_direction()), NavDirection::Forward);
        let (tx, _, _) = wrapper_transform(&surface, "screen:/list").unwrap_or((0.0, 0.0, 0.0));
        assert!((tx - dir * 400.0).abs() < 0.01, "expected {}, got {tx}", dir * 400.0);

        // Mid-flight after a few ticks: grab with edge-swipe -> no snap-to-zero!
        surface.tick(32);
        surface.reconcile(FrameId(3));
        surface.tick(48);
        surface.reconcile(FrameId(4));
        let (mid_x, _, _) = wrapper_transform(&surface, "screen:/list").unwrap_or((0.0, 0.0, 0.0));
        assert!(mid_x.abs() > 10.0 && mid_x.abs() < 395.0, "expected mid-flight x, got {mid_x}");

        // Mid-flight reversal: rapid Pop reverses without snapping!
        surface.run_in_runtime(|| nav.pop().unwrap());
        surface.reconcile(FrameId(5));
        assert_eq!(surface.run_in_runtime(|| nav.last_direction()), NavDirection::Backward);
        let (rev_x, _, _) = wrapper_transform(&surface, "screen:/list").unwrap_or((0.0, 0.0, 0.0));
        assert!(
            (rev_x - mid_x).abs() < 25.0,
            "mid-flight reversal must preserve live position: mid={mid_x}, rev={rev_x}"
        );
        for f in 6..70 {
            surface.tick(48 + f * 16);
            surface.reconcile(FrameId(f));
        }

        // SlideFromBottom preset translates vertically on Y axis.
        surface.run_in_runtime(|| nav.push(ParityRoute::SlideSheet).unwrap());
        surface.reconcile(FrameId(71));
        let (sx, sy, _) = wrapper_transform(&surface, "screen:/sheet").unwrap_or((0.0, 0.0, 0.0));
        assert_eq!(sx, 0.0);
        assert!((sy - 800.0).abs() < 0.01, "SlideFromBottom starts at +H, got {sy}");
        for f in 72..140 {
            surface.tick(1200 + f * 16);
            surface.reconcile(FrameId(f));
        }

        // Fade preset: zero transform, opacity cross-fade!
        surface.run_in_runtime(|| nav.push(ParityRoute::FadePage).unwrap());
        surface.reconcile(FrameId(141));
        assert!(wrapper_transform(&surface, "screen:/fade").is_none());
        assert!(wrapper_opacity(&surface, "screen:/fade") < 0.1);
        surface.tick(3500);
        surface.reconcile(FrameId(142));
        for f in 143..190 {
            surface.tick(3500 + f * 16);
            surface.reconcile(FrameId(f));
        }
        assert!((wrapper_opacity(&surface, "screen:/fade") - 1.0).abs() < 0.01);

        // Flip preset: 3D rotate_y mirrored in RTL.
        surface.run_in_runtime(|| nav.push(ParityRoute::FlipCard).unwrap());
        surface.reconcile(FrameId(191));
        let (_, _, ry) = wrapper_transform(&surface, "screen:/flip").unwrap_or((0.0, 0.0, 0.0));
        assert!((ry - dir * 180.0).abs() < 0.5, "expected flip rotate_y={}, got {ry}", dir * 180.0);
        for f in 192..260 {
            surface.tick(7000 + f * 16);
            surface.reconcile(FrameId(f));
        }

        // None preset: instant cut with zero transform.
        surface.run_in_runtime(|| nav.push(ParityRoute::InstantPage).unwrap());
        surface.reconcile(FrameId(261));
        assert!(wrapper_transform(&surface, "screen:/instant").is_none());

        // Custom Spring preset.
        surface.run_in_runtime(|| nav.push(ParityRoute::SpringPage).unwrap());
        surface.reconcile(FrameId(262));
        let (spx, _, _) = wrapper_transform(&surface, "screen:/spring").unwrap_or((0.0, 0.0, 0.0));
        assert!((spx - dir * 400.0).abs() < 0.01);
        for f in 263..330 {
            surface.tick(12000 + f * 16);
            surface.reconcile(FrameId(f));
        }

        // Replace cross-fade: zero horizontal jump, opacity starts low and settles to 1.0.
        surface.run_in_runtime(|| nav.replace(ParityRoute::User(99)).unwrap());
        surface.reconcile(FrameId(331));
        assert_eq!(surface.run_in_runtime(|| nav.last_direction()), NavDirection::Replace);
        assert!(wrapper_transform(&surface, "screen:/user/99").is_none());
        assert!(wrapper_opacity(&surface, "screen:/user/99") < 0.1);
        for f in 332..380 {
            surface.tick(18000 + f * 16);
            surface.reconcile(FrameId(f));
        }

        // Reduced motion collapses spatial/flip presets to instant zero displacement.
        surface.run_in_runtime(|| {
            gesture.set_config(EdgeSwipeConfig::new().rtl(rtl).reduced_motion(true));
            nav.push(ParityRoute::FlipCard).unwrap();
        });
        surface.reconcile(FrameId(381));
        assert!(wrapper_transform(&surface, "screen:/flip").is_none());
    }
}

#[test]
fn midflight_edge_swipe_grab_preserves_progress_without_jumping() {
    let nav_slot = Rc::new(Cell::new(None));
    let nc = Rc::clone(&nav_slot);
    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        RouterProvider::new(ParityRoute::Home, move |route| {
            nc.set(Some(use_router::<ParityRoute>()));
            Node::new().test_id(format!("screen:{}", route.to_path()))
        })
        .with_edge_swipe_back(EdgeSwipeConfig::new())
    });
    surface.reconcile(FrameId(1));
    layout_outlet(&mut surface, 400.0, 800.0);
    let pane = first_pointer_down_node(surface.store()).unwrap();
    let nav = nav_slot.get().unwrap();

    surface.run_in_runtime(|| nav.push(ParityRoute::List).unwrap());
    surface.reconcile(FrameId(2));
    surface.tick(32);
    surface.reconcile(FrameId(3));
    surface.tick(64);
    surface.reconcile(FrameId(4));
    let (mid_x, _, _) = wrapper_transform(&surface, "screen:/list").unwrap();
    assert!(mid_x > 20.0 && mid_x < 395.0, "expected mid-flight x in (20, 395), got {mid_x}");

    // Grab mid-flight and drag 40px rightward: position must continue monotonically past mid_x,
    // never snapping back to 0!
    let mut drag = EventBatchBuf::new();
    drag.push_pointer(PointerEventInput {
        pointer_id: 7,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(SID, pane, TimestampUs(80_000), InteractionEvent::PointerDown, 120.0, 200.0)
    });
    drag.push_pointer(PointerEventInput {
        pointer_id: 7,
        flags: EventFlags::EMPTY,
        ..PointerEventInput::at(SID, pane, TimestampUs(96_000), InteractionEvent::PointerMove, 160.0, 200.0)
    });
    surface.dispatch_events(drag.as_validated());
    surface.reconcile(FrameId(5));
    let (grabbed_x, _, _) = wrapper_transform(&surface, "screen:/list").unwrap();
    assert!(
        grabbed_x >= mid_x + 30.0,
        "mid-flight edge grab must add to live progress instead of snapping to 0: mid={mid_x}, grabbed={grabbed_x}"
    );
}
