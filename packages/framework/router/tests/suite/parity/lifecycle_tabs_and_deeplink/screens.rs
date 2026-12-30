use super::*;

#[test]
fn screen_focus_hooks_handle_push_pop_modal_tab_switch_keep_stack_and_unmount() {
    let tabs_slot = Rc::new(Cell::new(None));
    let events: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let feed_focused_sig = Rc::new(Cell::new(None));
    let tc = Rc::clone(&tabs_slot);
    let ec = Rc::clone(&events);
    let fc = Rc::clone(&feed_focused_sig);

    let mut surface = ReactiveSurface::new(SID, move || {
        let tc = Rc::clone(&tc);
        let ec = Rc::clone(&ec);
        let fc = Rc::clone(&fc);
        let ec_modal = Rc::clone(&ec);
        Tabs::new(
            vec![
                TabSpec::new(DemoTab::Feed, "feed", TabAppRoute::Feed),
                TabSpec::new(DemoTab::Search, "search", TabAppRoute::Search),
            ],
            DemoTab::Feed,
            move |route| {
                tc.set(Some(use_tab_navigator::<DemoTab, TabAppRoute>()));
                let focused = use_is_focused();
                if *route == TabAppRoute::Feed {
                    fc.set(Some(focused));
                }
                let tag = route.to_path();
                let ev_in = Rc::clone(&ec);
                use_focus_effect(move || {
                    ev_in.borrow_mut().push(format!("focus:{tag}"));
                    let ev_out = Rc::clone(&ev_in);
                    let t2 = tag.clone();
                    move || {
                        ev_out.borrow_mut().push(format!("blur:{t2}"));
                    }
                });
                Text(route.to_path())
            },
        )
        .retention(RetentionPolicy::KeepTabs)
        .with_modal(move |m| {
            let m_focused = use_is_focused();
            assert!(m_focused.peek(), "top modal screen must report is_focused == true");
            let tag = m.to_path();
            let ev_in = Rc::clone(&ec_modal);
            use_focus_effect(move || {
                ev_in.borrow_mut().push(format!("modal-focus:{tag}"));
                let ev_out = Rc::clone(&ev_in);
                let t2 = tag.clone();
                move || {
                    ev_out.borrow_mut().push(format!("modal-blur:{t2}"));
                }
            });
            Text(m.to_path())
        })
    });
    surface.reconcile(FrameId(1));
    let tabs = tabs_slot.get().unwrap();
    let feed_focused = feed_focused_sig.get().unwrap();

    assert!(surface.run_in_runtime(|| feed_focused.get()));
    assert_eq!(events.borrow().as_slice(), &["focus:/feed"]);

    // 1. Open modal -> Feed blurs synchronously, modal focuses!
    surface.run_in_runtime(|| tabs.open_modal(TabAppRoute::ConfirmModal).unwrap());
    surface.reconcile(FrameId(2));
    assert!(!surface.run_in_runtime(|| feed_focused.get()));
    assert_eq!(
        events.borrow().as_slice(),
        &["focus:/feed", "blur:/feed", "modal-focus:/modal/confirm"]
    );

    // 2. Dismiss modal -> modal cleans up, Feed regains focus!
    surface.run_in_runtime(|| tabs.dismiss_modal().unwrap());
    surface.reconcile(FrameId(3));
    assert!(surface.run_in_runtime(|| feed_focused.get()));
    assert_eq!(
        events.borrow().as_slice(),
        &[
            "focus:/feed",
            "blur:/feed",
            "modal-focus:/modal/confirm",
            "modal-blur:/modal/confirm",
            "focus:/feed",
        ]
    );

    // 3. Switch tab under KeepTabs (Feed stays mounted & suspended): blur MUST fire synchronously!
    surface.run_in_runtime(|| tabs.select_tab(DemoTab::Search).unwrap());
    surface.reconcile(FrameId(4));
    assert!(!surface.run_in_runtime(|| feed_focused.get()));
    assert_eq!(
        events.borrow().as_slice(),
        &[
            "focus:/feed",
            "blur:/feed",
            "modal-focus:/modal/confirm",
            "modal-blur:/modal/confirm",
            "focus:/feed",
            "blur:/feed",
            "focus:/search",
        ]
    );

    // 4. Switch back to Feed -> Search blurs, Feed re-focuses without remounting!
    surface.run_in_runtime(|| tabs.select_tab(DemoTab::Feed).unwrap());
    surface.reconcile(FrameId(5));
    assert!(surface.run_in_runtime(|| feed_focused.get()));
    assert_eq!(events.borrow().last().map(String::as_str), Some("focus:/feed"));
}

#[test]
fn transition_lifecycle_hooks_cover_animated_interrupted_and_reduced_motion() {
    type TransitionLog =
        Rc<RefCell<Vec<(String, TransitionKind, NavDirection, bool, &'static str)>>>;
    let nav_slot = Rc::new(Cell::new(None));
    let gesture_slot = Rc::new(Cell::new(None));
    let log: TransitionLog = Rc::new(RefCell::new(Vec::new()));
    let nc = Rc::clone(&nav_slot);
    let gc = Rc::clone(&gesture_slot);
    let lc = Rc::clone(&log);

    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        let gc = Rc::clone(&gc);
        let lc = Rc::clone(&lc);
        RouterProvider::new(TabAppRoute::Feed, move |route| {
            nc.set(Some(use_router::<TabAppRoute>()));
            gc.set(Some(use_back_gesture()));
            let p1 = route.to_path();
            let p2 = p1.clone();
            let l1 = Rc::clone(&lc);
            let l2 = Rc::clone(&lc);
            on_transition_start(move |ev| {
                l1.borrow_mut().push((p1.clone(), ev.kind, ev.direction, ev.interrupted, "start"));
            });
            on_transition_end(move |ev| {
                l2.borrow_mut().push((p2.clone(), ev.kind, ev.direction, ev.interrupted, "end"));
            });
            Node::new().test_id(format!("tr:{}", route.to_path()))
        })
        .retention(RetentionPolicy::KeepStack { max_alive: 4 })
    });
    surface.reconcile(FrameId(1));

    // Layout viewport so animations run.
    let node = surface.store().find_by_test_id("tr:/feed").unwrap();
    let wrapper = surface.store().parent(node).unwrap();
    let pane = surface.store().parent(wrapper).unwrap();
    let mut batch = EventBatchBuf::new();
    batch.push_layout(LayoutEventInput {
        surface: SID,
        node: pane,
        timestamp: TimestampUs(1),
        x: 0.0,
        y: 0.0,
        width: 400.0,
        height: 800.0,
    });
    surface.dispatch_events(batch.as_validated());

    let nav = nav_slot.get().unwrap();
    let gesture = gesture_slot.get().unwrap();

    // 1. Animated Push -> start fires immediately, end(interrupted=false) fires on settle!
    surface.run_in_runtime(|| nav.push(TabAppRoute::Post { id: 1 }).unwrap());
    surface.reconcile(FrameId(2));
    assert!(log.borrow().iter().any(|e| e.0 == "/feed" && e.1 == TransitionKind::Exit && e.4 == "start"));
    assert!(log.borrow().iter().any(|e| e.0 == "/feed/1" && e.1 == TransitionKind::Enter && e.4 == "start"));
    assert!(!log.borrow().iter().any(|e| e.4 == "end"));

    for f in 3..70 {
        surface.tick(f * 16);
        surface.reconcile(FrameId(f));
    }
    assert!(log.borrow().iter().any(|e| e.0 == "/feed/1" && e.1 == TransitionKind::Enter && !e.3 && e.4 == "end"));

    // 2. Mid-flight interruption: Push Post(2), then Pop before settle -> interrupted=true on old!
    log.borrow_mut().clear();
    surface.run_in_runtime(|| nav.push(TabAppRoute::Post { id: 2 }).unwrap());
    surface.reconcile(FrameId(71));
    surface.tick(1200);
    surface.reconcile(FrameId(72));
    surface.run_in_runtime(|| nav.pop().unwrap());
    surface.reconcile(FrameId(73));
    assert!(
        log.borrow().iter().any(|e| e.0 == "/feed/2" && e.3 && e.4 == "end"),
        "interrupted transition must report interrupted=true, got {:?}",
        *log.borrow()
    );
    for f in 74..140 {
        surface.tick(1200 + f * 16);
        surface.reconcile(FrameId(f));
    }

    // 3. Reduced motion: immediate paired start + end(interrupted=false) on the same frame!
    log.borrow_mut().clear();
    surface.run_in_runtime(|| {
        gesture.set_config(EdgeSwipeConfig::new().reduced_motion(true));
        nav.push(TabAppRoute::Post { id: 3 }).unwrap();
    });
    surface.reconcile(FrameId(141));
    assert!(log.borrow().iter().any(|e| e.0 == "/feed/3" && e.1 == TransitionKind::Enter && e.4 == "start"));
    assert!(log.borrow().iter().any(|e| e.0 == "/feed/3" && e.1 == TransitionKind::Enter && !e.3 && e.4 == "end"));
}
