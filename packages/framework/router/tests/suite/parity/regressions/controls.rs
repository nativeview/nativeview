use super::*;

// ---------------------------------------------------------------------------
// P1-8: Link keyboard Enter after OnPointerDown/right-click & OnClick jitter
// ---------------------------------------------------------------------------

#[test]
fn p1_8_link_keyboard_enter_after_modifier_or_pointer_down_and_onclick_jitter() {
    let nav_slot = Rc::new(Cell::new(None));
    let nc = Rc::clone(&nav_slot);

    let mut surface = ReactiveSurface::new(SID, move || {
        let nc = Rc::clone(&nc);
        RouterProvider::new(RegRoute::Home, move |r| {
            nc.set(Some(use_router::<RegRoute>()));
            Text(r.to_path())
        })
        .child(
            Node::new()
                .child(
                    Link::new(RegRoute::Details(1), Text("Fast"))
                        .activation(LinkActivation::OnPointerDown)
                        .test_id("fast-lnk"),
                )
                .child(
                    Link::new(RegRoute::Details(2), Text("Click"))
                        .activation(LinkActivation::OnClick)
                        .prefetch_strategy(PrefetchStrategy::OnPress)
                        .test_id("click-lnk"),
                )
                .child(Outlet::new()),
        )
    });
    surface.reconcile(FrameId(1));
    let nav = nav_slot.get().unwrap();
    let fast = surface.store().find_by_test_id("fast-lnk").unwrap();
    let click = surface.store().find_by_test_id("click-lnk").unwrap();

    // 1. Right-click / Cmd+Click on fast link MUST NOT swallow a subsequent keyboard Enter Press!
    let mut mod_down = EventBatchBuf::new();
    mod_down.push_pointer(PointerEventInput {
        pointer_id: 1,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        flags: EventFlags::MOD_META,
        ..PointerEventInput::at(SID, fast, TimestampUs(10), InteractionEvent::PointerDown, 20.0, 20.0)
    });
    surface.dispatch_events(mod_down.as_validated());
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), RegRoute::Home);

    let mut kbd_enter = EventBatchBuf::new();
    kbd_enter.push_press(SID, fast, TimestampUs(20), 0.0, 0.0);
    surface.dispatch_events(kbd_enter.as_validated());
    assert_eq!(
        surface.run_in_runtime(|| nav.current_route()),
        RegRoute::Details(1),
        "keyboard Enter after Cmd+PointerDown must still activate link"
    );

    // 2. Mouse OnPointerDown followed by keyboard Enter at (0,0) (e.g. after returning) activates!
    surface.run_in_runtime(|| nav.pop().unwrap());
    surface.reconcile(FrameId(2));
    let mut mdown = EventBatchBuf::new();
    mdown.push_pointer(PointerEventInput {
        pointer_id: 2,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SID, fast, TimestampUs(100), InteractionEvent::PointerDown, 20.0, 20.0)
    });
    surface.dispatch_events(mdown.as_validated());
    assert_eq!(surface.run_in_runtime(|| nav.current_route()), RegRoute::Details(1));
    surface.run_in_runtime(|| nav.pop().unwrap());
    surface.reconcile(FrameId(3));

    let mut kbd_enter2 = EventBatchBuf::new();
    kbd_enter2.push_press(SID, fast, TimestampUs(110), 0.0, 0.0);
    surface.dispatch_events(kbd_enter2.as_validated());
    assert_eq!(
        surface.run_in_runtime(|| nav.current_route()),
        RegRoute::Details(1),
        "keyboard Enter after OnPointerDown must not be swallowed"
    );

    // 3. Default LinkActivation::OnClick with 15px pointer jitter still navigates on Press!
    surface.run_in_runtime(|| nav.pop().unwrap());
    surface.reconcile(FrameId(4));
    let mut jitter = EventBatchBuf::new();
    jitter.push_pointer(PointerEventInput {
        pointer_id: 3,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SID, click, TimestampUs(200), InteractionEvent::PointerDown, 10.0, 10.0)
    });
    jitter.push_pointer(PointerEventInput {
        pointer_id: 3,
        pointer_type: NV_POINTER_TYPE_MOUSE,
        ..PointerEventInput::at(SID, click, TimestampUs(210), InteractionEvent::PointerMove, 25.0, 10.0)
    });
    jitter.push_event(
        TableEventInput {
            table: NV_TABLE_INTERACTION,
            surface: SID,
            node: click,
            timestamp: TimestampUs(220),
            flags: EventFlags::EMPTY,
            payload: [25f32.to_bits(), 10f32.to_bits(), 1, 0, 0, 0],
        },
        InteractionEvent::Press,
        &[],
    );
    surface.dispatch_events(jitter.as_validated());
    assert_eq!(
        surface.run_in_runtime(|| nav.current_route()),
        RegRoute::Details(2),
        "default OnClick link must tolerate 15px mouse jitter inside the link"
    );
}

// ---------------------------------------------------------------------------
// P1-9: NavigationSplitView handle deduction, stale overlay flag, and NaN
// ---------------------------------------------------------------------------

#[test]
fn p1_9_split_view_handle_budget_stale_overlay_and_nan_safety() {
    let ctrl_slot = Rc::new(Cell::new(None));
    let bubble_slot: Rc<RefCell<Option<BubbleNavigator>>> = Rc::new(RefCell::new(None));
    let cc = Rc::clone(&ctrl_slot);
    let bc = Rc::clone(&bubble_slot);

    let mut surface = ReactiveSurface::new(SID, move || {
        let cc = Rc::clone(&cc);
        let bc = Rc::clone(&bc);
        NavigationSplitView::three_column(
            Text("Sidebar"),
            Text("Content"),
            LazyChildren::new(move || {
                cc.set(Some(use_split_view()));
                *bc.borrow_mut() = Some(use_navigation_bubbling());
                Text("Detail")
            }),
        )
        .inspector(Text("Inspector"))
        .inspector_open(true)
    });
    surface.reconcile(FrameId(1));

    let ctrl = ctrl_slot.get().unwrap();
    let bubble = bubble_slot.borrow().clone().unwrap();

    // 1. Desktop (1280dp) with 3 visible resize handles (18dp total): detail width deducts 18dp
    //    so sidebar + content + detail + inspector + 3*6dp handles == 1280dp (zero overflow!).
    let det_node = surface.store().find_by_test_id("nv-split-detail").unwrap();
    let g = surface.run_in_runtime(|| ctrl.geometry());
    let detail_layout = surface.store().try_row::<Layout>(det_node).unwrap();
    assert_eq!(
        detail_layout.width(),
        Length::points(g.detail_width - 18.0),
        "detail width must deduct 18dp for 3 visible handles"
    );

    // 2. Open tablet sidebar overlay, then resize back to Desktop (1440dp): stale
    //    `sidebar_overlay_open` and docked desktop `inspector_open` MUST NOT swallow Back!
    surface.run_in_runtime(|| {
        ctrl.set_viewport_width(840.0);
        ctrl.set_sidebar_overlay_open(true);
    });
    surface.reconcile(FrameId(2));
    assert!(surface.run_in_runtime(|| bubble.can_go_back()));

    surface.run_in_runtime(|| ctrl.set_viewport_width(1440.0));
    surface.reconcile(FrameId(3));
    assert!(
        !surface.run_in_runtime(|| bubble.can_go_back()),
        "stale tablet sidebar_overlay_open + docked inspector must not claim Back on desktop"
    );
    assert_eq!(surface.run_in_runtime(|| bubble.go_back()), BubbleResult::Unhandled);

    // 3. NaN PointerDown on resize handle & NaN ideal fallback in SplitColumnWidths stay finite!
    let handle = surface.store().find_by_test_id("nv-split-sidebar-handle").unwrap();
    let before_w = surface.run_in_runtime(|| ctrl.sidebar_width());
    let mut bad_drag = EventBatchBuf::new();
    bad_drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        ..PointerEventInput::at(SID, handle, TimestampUs(10), InteractionEvent::PointerDown, f32::NAN, 50.0)
    });
    bad_drag.push_pointer(PointerEventInput {
        pointer_id: 1,
        ..PointerEventInput::at(SID, handle, TimestampUs(20), InteractionEvent::PointerMove, 300.0, 50.0)
    });
    surface.dispatch_events(bad_drag.as_validated());
    assert_eq!(surface.run_in_runtime(|| ctrl.sidebar_width()), before_w);

    let bad_widths = SplitColumnWidths {
        sidebar_ideal: f32::NAN,
        ..SplitColumnWidths::default()
    };
    let clamped = bad_widths.clamp_sidebar(f32::NAN);
    assert!(clamped.is_finite() && clamped >= bad_widths.sidebar_min);
}

// ---------------------------------------------------------------------------
// Pass 2 P1 #2: Non-zero-coord keyboard/a11y Press (detail == 0) and
// KeepStack synchronous focus-effect cleanup on OnPointerDown -> pop() -> Press
// ---------------------------------------------------------------------------

#[test]
fn pass2_p1_2_link_nonzero_coord_keyboard_press_and_keep_stack_fast_roundtrip() {
    // (a) Non-zero-coord keyboard/a11y Press (detail == 0, coords (120, 240)) within 750ms of
    //     both cancelled touch drag and mouse OnPointerDown MUST activate cleanly!
    {
        let nav_slot = Rc::new(Cell::new(None));
        let nc = Rc::clone(&nav_slot);
        let mut surface = ReactiveSurface::new(SID, move || {
            let nc = Rc::clone(&nc);
            RouterProvider::new(RegRoute::Home, move |r| {
                nc.set(Some(use_router::<RegRoute>()));
                Text(r.to_path())
            })
            .child(
                Node::new()
                    .child(
                        Link::new(RegRoute::Details(7), Text("Fast"))
                            .activation(LinkActivation::OnPointerDown)
                            .test_id("p2-fast-lnk"),
                    )
                    .child(Outlet::new()),
            )
        });
        surface.reconcile(FrameId(1));
        let nav = nav_slot.get().unwrap();
        let fast = surface.store().find_by_test_id("p2-fast-lnk").unwrap();

        // Cancelled touch drag sets cancelled=true at t=100; non-zero-coord keyboard Press
        // (detail == 0) at t=150 (50us < 750ms) MUST still activate!
        let mut cancel_then_kbd = EventBatchBuf::new();
        cancel_then_kbd.push_pointer(PointerEventInput {
            pointer_id: 1,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            ..PointerEventInput::at(
                SID,
                fast,
                TimestampUs(90),
                InteractionEvent::PointerDown,
                120.0,
                240.0,
            )
        });
        cancel_then_kbd.push_pointer(PointerEventInput {
            pointer_id: 1,
            pointer_type: NV_POINTER_TYPE_TOUCH,
            ..PointerEventInput::at(
                SID,
                fast,
                TimestampUs(100),
                InteractionEvent::PointerCancel,
                120.0,
                240.0,
            )
        });
        cancel_then_kbd.push_press(SID, fast, TimestampUs(150), 120.0, 240.0);
        surface.dispatch_events(cancel_then_kbd.as_validated());
        assert_eq!(
            surface.run_in_runtime(|| nav.current_route()),
            RegRoute::Details(7),
            "non-zero-coord keyboard/a11y Press (detail==0) after PointerCancel must activate"
        );

        // Mouse OnPointerDown at t=200 sets suppress_next_press=true; pop back, then non-zero-coord
        // keyboard Press (detail == 0) at t=250 (50us < 750ms) MUST activate!
        surface.run_in_runtime(|| nav.pop().unwrap());
        surface.reconcile(FrameId(2));
        let mut mdown = EventBatchBuf::new();
        mdown.push_pointer(PointerEventInput {
            pointer_id: 2,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            ..PointerEventInput::at(
                SID,
                fast,
                TimestampUs(200),
                InteractionEvent::PointerDown,
                120.0,
                240.0,
            )
        });
        surface.dispatch_events(mdown.as_validated());
        assert_eq!(surface.run_in_runtime(|| nav.current_route()), RegRoute::Details(7));

        surface.run_in_runtime(|| nav.pop().unwrap());
        surface.reconcile(FrameId(3));
        let mut kbd_press = EventBatchBuf::new();
        kbd_press.push_press(SID, fast, TimestampUs(250), 120.0, 240.0);
        surface.dispatch_events(kbd_press.as_validated());
        assert_eq!(
            surface.run_in_runtime(|| nav.current_route()),
            RegRoute::Details(7),
            "non-zero-coord keyboard/a11y Press (detail==0) after OnPointerDown must activate"
        );
    }

    // (b) KeepStack round-trip within 750ms: Link inside Home screen triggers mouse OnPointerDown
    //     at t=100 -> KeepStack hides Home (use_focus_effect synchronously clears suppress_next_press
    //     before RetainSet::hide suspends route_scope) -> pop() back to Home -> pointer Press
    //     (detail==1) at t=150 MUST activate instead of being swallowed!
    {
        let nav_slot = Rc::new(Cell::new(None));
        let nc = Rc::clone(&nav_slot);
        let mut surface = ReactiveSurface::new(SID, move || {
            let nc = Rc::clone(&nc);
            RouterProvider::new(RegRoute::Home, move |r| {
                nc.set(Some(use_router::<RegRoute>()));
                match r {
                    RegRoute::Home => Node::new().child(
                        Link::new(RegRoute::Details(8), Text("Go 8"))
                            .activation(LinkActivation::OnPointerDown)
                            .test_id("ks-home-lnk"),
                    ),
                    other => Node::new().child(Text(other.to_path())),
                }
            })
            .retention(RetentionPolicy::KeepStack { max_alive: 4 })
        });
        surface.reconcile(FrameId(1));
        let nav = nav_slot.get().unwrap();
        let home_lnk = surface.store().find_by_test_id("ks-home-lnk").unwrap();

        let mut down = EventBatchBuf::new();
        down.push_pointer(PointerEventInput {
            pointer_id: 3,
            pointer_type: NV_POINTER_TYPE_MOUSE,
            ..PointerEventInput::at(
                SID,
                home_lnk,
                TimestampUs(100),
                InteractionEvent::PointerDown,
                20.0,
                20.0,
            )
        });
        surface.dispatch_events(down.as_validated());
        assert_eq!(surface.run_in_runtime(|| nav.current_route()), RegRoute::Details(8));
        // Reconcile suspends Home under KeepStack -> use_focus_effect cleanup runs synchronously!
        surface.reconcile(FrameId(2));

        // Immediately pop back to Home and fire pointer Press (detail == 1) within 50us (< 750ms)!
        surface.run_in_runtime(|| nav.pop().unwrap());
        surface.reconcile(FrameId(3));

        let mut ptr_press = EventBatchBuf::new();
        ptr_press.push_press_with_detail(SID, home_lnk, TimestampUs(150), 20.0, 20.0, 1);
        surface.dispatch_events(ptr_press.as_validated());
        assert_eq!(
            surface.run_in_runtime(|| nav.current_route()),
            RegRoute::Details(8),
            "KeepStack synchronous blur cleanup must clear suppress_next_press before route_scope suspends"
        );
    }
}
