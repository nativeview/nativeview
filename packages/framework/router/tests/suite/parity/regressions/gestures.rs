use super::*;

// ---------------------------------------------------------------------------
// P0-4: Multi-touch & NaN safety on Sheet/Drawer PresentationDrag
// ---------------------------------------------------------------------------

#[test]
fn p0_4_sheet_presentation_drag_ignores_second_finger_and_non_finite_coords() {
    let nav_slot = Rc::new(Cell::new(None));
    let nc = Rc::clone(&nav_slot);

    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        RouterProvider::new(RegRoute::Home, move |r| {
            nc.set(Some(use_router::<RegRoute>()));
            Node::new().test_id(format!("s:{}", r.to_path()))
        })
        .with_edge_swipe_back(EdgeSwipeConfig::new())
    });
    surface.reconcile(FrameId(1));
    let pane = first_pointer_down_node(surface.store()).unwrap();
    layout_pane(&mut surface, pane, 400.0, 800.0);
    let nav = nav_slot.get().unwrap();

    surface.run_in_runtime(|| nav.push(RegRoute::Sheet).unwrap());
    surface.reconcile(FrameId(2));
    for f in 3..70 {
        surface.tick(f * 16);
        surface.reconcile(FrameId(f));
    }

    // Finger 1 starts downward sheet drag; NaN move + Finger 2 PointerDown MUST NOT freeze/reset
    // Finger 1; Finger 1 finishes past commit_progress and dismisses the Sheet!
    let mut drag = EventBatchBuf::new();
    drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        ..PointerEventInput::at(SID, pane, TimestampUs(2000), InteractionEvent::PointerDown, 100.0, 100.0)
    });
    drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        ..PointerEventInput::at(SID, pane, TimestampUs(18_000), InteractionEvent::PointerMove, 100.0, 260.0)
    });
    // Stray NaN move on finger 1 must be ignored without corrupting state.
    drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        ..PointerEventInput::at(SID, pane, TimestampUs(20_000), InteractionEvent::PointerMove, f32::NAN, f32::INFINITY)
    });
    // Second finger PointerDown must NOT reset/freeze finger 1!
    drag.push_pointer(PointerEventInput {
        pointer_id: 2,
        ..PointerEventInput::at(SID, pane, TimestampUs(22_000), InteractionEvent::PointerDown, 200.0, 200.0)
    });
    drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        ..PointerEventInput::at(SID, pane, TimestampUs(36_000), InteractionEvent::PointerMove, 100.0, 500.0)
    });
    drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        ..PointerEventInput::at(SID, pane, TimestampUs(50_000), InteractionEvent::PointerUp, 100.0, 520.0)
    });
    surface.dispatch_events(drag.as_validated());
    surface.reconcile(FrameId(71));

    assert_eq!(
        surface.run_in_runtime(|| nav.current_route()),
        RegRoute::Home,
        "multi-touch second finger and NaN samples must not freeze Sheet drag dismissal"
    );
}

// ---------------------------------------------------------------------------
// P1-1 & P1-2: Unmount transition hooks, edge-swipe commit/cancel, backward
// pop grab safety, and underdamped bouncy Spring overshoot
// ---------------------------------------------------------------------------

#[test]
fn p1_1_and_p1_2_unmount_hooks_edge_swipe_lifecycle_and_bouncy_spring_overshoot() {
    type Log = Rc<RefCell<Vec<(String, TransitionKind, bool, &'static str)>>>;
    let nav_slot = Rc::new(Cell::new(None));
    let gest_slot = Rc::new(Cell::new(None));
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let nc = Rc::clone(&nav_slot);
    let gc = Rc::clone(&gest_slot);
    let lc = Rc::clone(&log);

    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        let gc = Rc::clone(&gc);
        let lc = Rc::clone(&lc);
        RouterProvider::new(RegRoute::Home, move |r| {
            nc.set(Some(use_router::<RegRoute>()));
            gc.set(Some(use_back_gesture()));
            let p1 = r.to_path();
            let p2 = p1.clone();
            let l1 = Rc::clone(&lc);
            let l2 = Rc::clone(&lc);
            on_transition_start(move |ev| {
                l1.borrow_mut().push((p1.clone(), ev.kind, ev.interrupted, "start"));
            });
            on_transition_end(move |ev| {
                l2.borrow_mut().push((p2.clone(), ev.kind, ev.interrupted, "end"));
            });
            Node::new().test_id(format!("u:{}", r.to_path()))
        })
        .retention(RetentionPolicy::Unmount)
        .with_edge_swipe_back(EdgeSwipeConfig::new())
    });
    surface.reconcile(FrameId(1));
    let pane = first_pointer_down_node(surface.store()).unwrap();
    layout_pane(&mut surface, pane, 400.0, 800.0);
    let nav = nav_slot.get().unwrap();
    let gesture = gest_slot.get().unwrap();

    // 1. P1-2: Underdamped bouncy Spring visibly overshoots past 0.0 (< 0.0 in LTR)!
    surface.run_in_runtime(|| nav.push(RegRoute::Bouncy).unwrap());
    surface.reconcile(FrameId(2));
    let mut min_x = f32::INFINITY;
    for f in 3..90 {
        surface.tick(f * 16);
        surface.reconcile(FrameId(f));
        if let Some(tx) = wrapper_translate_x(&surface, "u:/bouncy") {
            min_x = min_x.min(tx);
        }
    }
    assert!(
        min_x < -1.0,
        "underdamped Spring transition must overshoot past 0.0 before settling, min_x={min_x}"
    );
    // P1-1: Under Unmount, exiting "/" received start AND end before disposal!
    assert!(
        log.borrow()
            .iter()
            .any(|e| e.0 == "/" && e.1 == TransitionKind::Exit && e.3 == "start"),
        "Unmount exiting screen must receive start: {:?}",
        *log.borrow()
    );
    assert!(
        log.borrow()
            .iter()
            .any(|e| e.0 == "/" && e.1 == TransitionKind::Exit && !e.2 && e.3 == "end"),
        "Unmount exiting screen must receive end(interrupted=false): {:?}",
        *log.borrow()
    );

    // 2. P1-1: Edge-swipe CANCEL (slow drag below both progress=0.35 and velocity=500dp/s)
    //    stays on /bouncy and settles with interrupted=true!
    log.borrow_mut().clear();
    let mut cancel_drag = EventBatchBuf::new();
    cancel_drag.push_pointer(PointerEventInput {
        pointer_id: 10,
        ..PointerEventInput::at(SID, pane, TimestampUs(2_000), InteractionEvent::PointerDown, 10.0, 200.0)
    });
    cancel_drag.push_pointer(PointerEventInput {
        pointer_id: 10,
        ..PointerEventInput::at(SID, pane, TimestampUs(502_000), InteractionEvent::PointerMove, 70.0, 200.0)
    });
    surface.dispatch_events(cancel_drag.as_validated());
    surface.reconcile(FrameId(91));
    let mut release_cancel = EventBatchBuf::new();
    release_cancel.push_pointer(PointerEventInput {
        pointer_id: 10,
        ..PointerEventInput::at(SID, pane, TimestampUs(702_000), InteractionEvent::PointerUp, 70.0, 200.0)
    });
    surface.dispatch_events(release_cancel.as_validated());
    surface.reconcile(FrameId(92));
    assert_eq!(
        surface.run_in_runtime(|| nav.current_route()),
        RegRoute::Bouncy,
        "slow short edge-swipe must cancel rather than commit"
    );
    for f in 93..150 {
        surface.tick(2000 + f * 16);
        surface.reconcile(FrameId(f));
    }
    assert!(
        log.borrow()
            .iter()
            .any(|e| e.0 == "/bouncy" && e.1 == TransitionKind::Exit && e.2 && e.3 == "end"),
        "cancelled edge-swipe must settle with interrupted=true: {:?}",
        *log.borrow()
    );

    // 3. P1-1: Edge-swipe COMMIT fires start ONCE, no false interrupted=true, end(interrupted=false) ONCE!
    log.borrow_mut().clear();
    let mut commit_drag = EventBatchBuf::new();
    commit_drag.push_pointer(PointerEventInput {
        pointer_id: 11,
        ..PointerEventInput::at(SID, pane, TimestampUs(5000), InteractionEvent::PointerDown, 10.0, 200.0)
    });
    commit_drag.push_pointer(PointerEventInput {
        pointer_id: 11,
        ..PointerEventInput::at(SID, pane, TimestampUs(21_000), InteractionEvent::PointerMove, 220.0, 200.0)
    });
    surface.dispatch_events(commit_drag.as_validated());
    surface.reconcile(FrameId(151));
    let mut release_commit = EventBatchBuf::new();
    release_commit.push_pointer(PointerEventInput {
        pointer_id: 11,
        ..PointerEventInput::at(SID, pane, TimestampUs(37_000), InteractionEvent::PointerUp, 260.0, 200.0)
    });
    surface.dispatch_events(release_commit.as_validated());
    surface.reconcile(FrameId(152));
    for f in 153..220 {
        surface.tick(5000 + f * 16);
        surface.reconcile(FrameId(f));
    }
    let bouncy_starts = log
        .borrow()
        .iter()
        .filter(|e| e.0 == "/bouncy" && e.1 == TransitionKind::Exit && e.3 == "start")
        .count();
    let bouncy_interrupted = log
        .borrow()
        .iter()
        .any(|e| e.0 == "/bouncy" && e.2 && e.3 == "end");
    let bouncy_clean_ends = log
        .borrow()
        .iter()
        .filter(|e| e.0 == "/bouncy" && e.1 == TransitionKind::Exit && !e.2 && e.3 == "end")
        .count();
    assert_eq!(bouncy_starts, 1, "edge-swipe commit must not fire duplicate start: {:?}", *log.borrow());
    assert!(!bouncy_interrupted, "edge-swipe commit must not fire interrupted=true: {:?}", *log.borrow());
    assert_eq!(bouncy_clean_ends, 1, "edge-swipe commit must fire clean end once: {:?}", *log.borrow());

    // 4. P1-1: Reduced-motion immediate transition under Unmount still delivers exiting start + end!
    log.borrow_mut().clear();
    surface.run_in_runtime(|| {
        gesture.set_config(EdgeSwipeConfig::new().reduced_motion(true));
        nav.push(RegRoute::Details(1)).unwrap();
    });
    surface.reconcile(FrameId(221));
    assert!(
        log.borrow()
            .iter()
            .any(|e| e.0 == "/" && e.1 == TransitionKind::Exit && e.3 == "start"),
        "reduced-motion Unmount exiting screen must receive start"
    );
    assert!(
        log.borrow()
            .iter()
            .any(|e| e.0 == "/" && e.1 == TransitionKind::Exit && !e.2 && e.3 == "end"),
        "reduced-motion Unmount exiting screen must receive immediate end"
    );

    // 5. P1-2: During backward pop (Details(2) -> Details(1)), mid-screen touch does NOT hijack!
    surface.run_in_runtime(|| {
        gesture.set_config(EdgeSwipeConfig::new().reduced_motion(false));
        nav.push(RegRoute::Details(2)).unwrap();
    });
    surface.reconcile(FrameId(222));
    for f in 223..290 {
        surface.tick(9000 + f * 16);
        surface.reconcile(FrameId(f));
    }
    surface.run_in_runtime(|| nav.pop().unwrap());
    surface.reconcile(FrameId(291));
    surface.tick(15_000);
    surface.reconcile(FrameId(292));
    surface.tick(15_032);
    surface.reconcile(FrameId(293));
    let mut mid_grab = EventBatchBuf::new();
    mid_grab.push_pointer(PointerEventInput {
        pointer_id: 12,
        ..PointerEventInput::at(SID, pane, TimestampUs(16_000), InteractionEvent::PointerDown, 200.0, 200.0)
    });
    mid_grab.push_pointer(PointerEventInput {
        pointer_id: 12,
        ..PointerEventInput::at(SID, pane, TimestampUs(32_000), InteractionEvent::PointerMove, 260.0, 200.0)
    });
    surface.dispatch_events(mid_grab.as_validated());
    assert!(
        !surface.run_in_runtime(|| gesture.is_active()),
        "mid-screen grab during backward pop must not start edge-swipe on wrong pair"
    );
}
