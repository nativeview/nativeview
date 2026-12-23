use super::*;

#[test]
fn uninverted_chat_initial_end_stick_to_end_tail_grow_disengage_and_align_end() {
    // Subcase A: short chat history with align_items_at_end pushes items to viewport bottom.
    let h_short = Harness::new(400.0, 300.0, || {
        VirtualList::builder()
            .item_count(3usize)
            .fixed_item_size(40.0)
            .viewport_override(300.0)
            .align_items_at_end(true)
            .test_id("short-chat")
            .render_item(|idx| Text(format!("hi {idx}")).into_any_view())
            .build()
    });
    let short_scroller = h_short.find("short-chat");
    let short_sr = h_short.scroll_row(short_scroller);
    assert_eq!(short_sr.virtual_top_spacer(), None);
    let short_leading = h_short.find("short-chat-leading-spacer");
    assert_eq!(
        h_short
            .surface
            .store()
            .try_row::<Layout>(short_leading)
            .expect("leading spacer layout")
            .height(),
        nativeview_store::Length::points(180.0),
        "3*40=120px content in 300px viewport needs 180px top align spacer"
    );

    // Subcase B: long chat with InitialAnchor::End + StickToEnd + streaming tail grow + disengage.
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let tail_h_slot: Rc<Cell<Option<LocalSignal<f32>>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let tail_cap = Rc::clone(&tail_h_slot);

    let mut h = Harness::new(400.0, 240.0, move || {
        let tail_h = LocalSignal::new(48.0f32);
        tail_cap.set(Some(tail_h));
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 30,
            item_size_estimate: 48.0,
            anchor: AnchorConfig {
                initial_anchor: InitialAnchor::End,
                stick_to_end: StickToEndConfig {
                    enabled: true,
                    threshold_px16: Px16::from_px_u32(48),
                    on_append: true,
                    on_tail_grow: true,
                },
                ..AnchorConfig::default()
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(240.0)
            .test_id("chat-list")
            .render_item(move |idx| {
                Node::new()
                    .style(move || {
                        let ht = if idx == 31 { tail_h.get() } else { 48.0 };
                        TypedStyle::new().width_pct(100.0).height_px(ht)
                    })
                    .into_any_view()
            })
            .build()
    });

    h.pump_layout(4);
    let ctrl = ctrl_slot.get().expect("ctrl");
    let tail_h = tail_h_slot.get().expect("tail_h");
    let scroller = h.find("chat-list");

    // Converged at bottom and revealed.
    let (scroll0, at_end0, phase0) = h.surface.in_root_scope(|| {
        (
            untrack(|| ctrl.scroll_offset().get()),
            untrack(|| ctrl.is_at_end().get()),
            untrack(|| ctrl.reveal_phase().get()),
        )
    });
    assert!(at_end0, "chat must start stuck to end");
    assert_eq!(phase0, RevealPhase::Revealed);
    assert!((scroll0 - 1200.0).abs() < 1.0, "30*48 - 240 = 1200, got {scroll0}");

    // Append 2 new messages -> automatically sticks to new bottom (32*48 - 240 = 1296).
    h.surface.in_root_scope(|| ctrl.append(2));
    h.render();
    h.pump_layout(3);
    let scroll_after_append = h.surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get()));
    assert!(
        (scroll_after_append - 1296.0).abs() < 1.0,
        "stick_to_end must follow appends: {scroll_after_append}"
    );

    // Streaming tail item (index 31) grows from 48px -> 120px (+72px, plus running-average update
    // for unmeasured offscreen items) -> StickToEnd pins to the exact new `max_scroll`.
    h.surface.in_root_scope(|| tail_h.set(120.0));
    h.render();
    h.pump_layout(3);
    let (scroll_after_grow, total_after_grow, at_end_after_grow) = h.surface.in_root_scope(|| {
        (
            untrack(|| ctrl.scroll_offset().get()),
            untrack(|| ctrl.total_extent().get()),
            untrack(|| ctrl.is_at_end().get()),
        )
    });
    assert!(at_end_after_grow, "must remain stuck to end after tail grow");
    assert!(
        scroll_after_grow >= scroll_after_append + 72.0 - 0.5,
        "stick_to_end must follow tail growth by at least +72px: before={scroll_after_append}, after={scroll_after_grow}"
    );
    assert!(
        (scroll_after_grow - (total_after_grow - 240.0)).abs() < 0.5,
        "must pin to exact max_scroll: scroll={scroll_after_grow}, max={}",
        total_after_grow - 240.0
    );

    // User scrolls upward -> disengages stick_to_end; further appends do NOT yank user down!
    let scroll_up_target = (scroll_after_grow - 300.0) as f32;
    h.dispatch_scroll(scroller, 0.0, scroll_up_target, 16);
    let at_end_up = h.surface.in_root_scope(|| untrack(|| ctrl.is_at_end().get()));
    assert!(!at_end_up, "upward scroll must disengage stick_to_end");

    h.surface.in_root_scope(|| ctrl.append(5));
    h.render();
    let scroll_after_disengaged_append =
        h.surface.in_root_scope(|| untrack(|| ctrl.scroll_offset().get()));
    assert!(
        (scroll_after_disengaged_append - f64::from(scroll_up_target)).abs() < 1.0,
        "disengaged chat must not yank scroll on append: {scroll_after_disengaged_append}"
    );
}

#[test]
fn horizontal_and_rtl_list_sets_axes_requested_scroll_x_and_virtual_total_width() {
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let selected_log: Rc<RefCell<Vec<usize>>> = Rc::new(RefCell::new(Vec::new()));
    let sel_cap = Rc::clone(&selected_log);

    let mut h = Harness::new(320.0, 120.0, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 100,
            fixed_item_size: Some(80.0),
            axis: Axis::Horizontal,
            direction: InlineDirection::Rtl,
            positioning: PositioningMode::PositionedCanvas,
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(320.0)
            .selected_index(0usize)
            .on_select(move |idx| sel_cap.borrow_mut().push(idx))
            .test_id("horiz-rtl")
            .render_item(|idx| Text(format!("card {idx}")).into_any_view())
            .build()
    });

    let ctrl = ctrl_slot.get().expect("ctrl");
    let scroller = h.find("horiz-rtl");
    let sr = h.scroll_row(scroller);
    assert_eq!(sr.axes(), ScrollAxes::Horizontal);
    assert_eq!(sr.virtual_total_width(), Some(8000.0));
    assert_eq!(sr.virtual_total_height(), None);
    assert_eq!(sr.virtual_top_spacer(), None);

    let layout_row = h.surface.store().try_row::<Layout>(scroller).expect("layout");
    assert_eq!(layout_row.direction(), LayoutDirection::Rtl);

    h.surface.in_root_scope(|| ctrl.scroll_to_offset(640.0));
    h.render();
    let sr2 = h.scroll_row(scroller);
    // W3C / Core / Web RTL horizontal scrollLeft uses negative offsets `[-max_x, 0.0]`.
    assert_eq!(sr2.requested_scroll_x(), Some(-640.0));
    assert_eq!(sr2.requested_scroll_y(), None);
    assert!(sr2.requested_scroll_seq() > 0);

    // Host RTL user scroll emits negative `ev.x()` which maps to positive logical scroll offset.
    h.dispatch_scroll(scroller, -1200.0, 0.0, 16);
    let (rtl_offset, rtl_range) = h.surface.in_root_scope(|| {
        (
            untrack(|| ctrl.scroll_offset().get()),
            untrack(|| ctrl.visible_range().get()),
        )
    });
    assert!(
        (rtl_offset - 1200.0).abs() < 0.5,
        "RTL negative host scroll -1200 must map to +1200 logical offset, got {rtl_offset}"
    );
    assert!(
        rtl_range.contains(&15),
        "RTL scroll to 1200px (15 * 80px) must mount index 15, got {rtl_range:?}"
    );

    // RTL keyboard navigation: ArrowLeft advances forward (0 -> 1), ArrowRight goes backward (1 -> 0).
    h.dispatch_key(scroller, "ArrowLeft");
    h.dispatch_key(scroller, "ArrowRight");
    assert_eq!(*selected_log.borrow(), vec![1, 0]);
}

#[test]
fn recycled_lifecycle_zero_node_churn_and_use_recycling_state_auto_reset() {
    type SlotStates = Rc<RefCell<Vec<(RecycledSlot, LocalSignal<u32>)>>>;
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let slot_states: SlotStates = Rc::new(RefCell::new(Vec::new()));

    let ctrl_cap = Rc::clone(&ctrl_slot);
    let states_cap = Rc::clone(&slot_states);

    let mut h = Harness::new(400.0, 240.0, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 10_000,
            fixed_item_size: Some(48.0),
            positioning: PositioningMode::PositionedCanvas,
            lifecycle: LifecycleMode::Recycled(RecyclePoolConfig {
                max_pool_size: 32,
                max_per_type: 32,
                ..RecyclePoolConfig::default()
            }),
            overscan: OverscanConfig {
                base_px16: Px16::from_px_u32(96),
                trailing_px16: Px16::from_px_u32(48),
                max_leading_px16: Px16::from_px_u32(192),
                lookahead_secs: 0.0,
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));

        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(240.0)
            .test_id("recycled-list")
            .render_recycled_item(move |slot: RecycledSlot| {
                let local_counter = use_recycling_state(slot, || 0u32);
                states_cap.borrow_mut().push((slot, local_counter));
                Node::new()
                    .child(Text(move || format!("item-{}", slot.index.get())))
                    .into_any_view()
            })
            .build()
    });

    let scroller = h.find("recycled-list");
    // Warm up the pool with two initial scroll steps so trailing + leading overscan slots exist.
    h.dispatch_scroll(scroller, 0.0, 240.0, 16);
    h.dispatch_scroll(scroller, 0.0, 480.0, 16);

    // Mutate every mounted slot's `use_recycling_state` to 42.
    h.surface.in_root_scope(|| {
        for &(_, sig) in slot_states.borrow().iter() {
            sig.set(42);
        }
    });
    h.render();

    let live_before = h.surface.store().stats().live_nodes;
    let slot_mounts_before = slot_states.borrow().len();
    assert!(slot_mounts_before > 0 && slot_mounts_before <= 24);

    // Scroll 20 consecutive steps across 200+ items and prove ZERO NodeStore node create/destroy!
    let mut created_during_scroll = 0usize;
    let mut destroyed_during_scroll = 0usize;
    for step in 1..=20u32 {
        h.dispatch_scroll(scroller, 0.0, 480.0 + (step as f32) * 144.0, 16);
        for m in h.backend.last_mutations() {
            match m {
                HeadlessMutation::Create(..) => created_during_scroll += 1,
                HeadlessMutation::Remove(..) => destroyed_during_scroll += 1,
                _ => {}
            }
        }
    }

    assert_eq!(created_during_scroll, 0, "steady-state recycled scroll created nodes");
    assert_eq!(destroyed_during_scroll, 0, "steady-state recycled scroll destroyed nodes");
    assert_eq!(h.surface.store().stats().live_nodes, live_before);
    assert_eq!(
        slot_states.borrow().len(),
        slot_mounts_before,
        "render_recycled_item must never re-mount during steady-state scroll"
    );

    // Every recycled slot had its epoch advance and `use_recycling_state` auto-reset to 0!
    let (max_epoch, all_reset) = h.surface.in_root_scope(|| {
        let mut max_ep = 0u64;
        let mut reset_ok = true;
        for &(slot, sig) in slot_states.borrow().iter() {
            let ep = untrack(|| slot.epoch.get());
            max_ep = max_ep.max(ep);
            if ep > 0 && untrack(|| sig.get()) != 0 {
                reset_ok = false;
            }
        }
        (max_ep, reset_ok)
    });
    assert!(max_epoch >= 1, "expected slots to recycle at least once");
    assert!(all_reset, "use_recycling_state must auto-reset to 0 when epoch advances");
}

#[test]
fn sticky_push_stack_headless_aria_set_semantics_and_web_coord_compression() {
    // 1. StickyMode::Push collision push-out + headless AriaConfig (NO hardcoded ListBox!).
    let specs = sticky_specs_from_indices(&[0, 5, 10]);
    let mut h_push = Harness::new(400.0, 240.0, move || {
        VirtualList::builder()
            .item_count(30usize)
            .fixed_item_size(40.0)
            .viewport_override(240.0)
            .sticky_mode(StickyMode::Push)
            .sticky_headers(specs)
            .render_sticky_header(|p: StickyHeaderPlacement| {
                Text(format!("sec {}", p.index)).into_any_view()
            })
            .render_item(|idx| Text(format!("row {idx}")).into_any_view())
            .test_id("sticky-push")
            .build()
    });
    let scroller_push = h_push.find("sticky-push");

    // Verify zero hardcoded AriaRole::ListBox when default AriaConfig is used!
    let a11y_role = h_push
        .surface
        .store()
        .try_row::<Accessibility>(scroller_push)
        .and_then(|a| a.role());
    assert_eq!(a11y_role, None, "default headless AriaConfig must not hardcode AriaRole::ListBox");

    // Scroll to 180px: header 0 is pinned at 180..220, header 5 starts at 200px -> pushed by 20px!
    h_push.dispatch_scroll(scroller_push, 0.0, 180.0, 16);
    let sticky0 = h_push.find("sticky-push-sticky-0");
    let tr = h_push
        .surface
        .store()
        .try_row::<Transform>(sticky0)
        .expect("sticky Transform");
    assert!(
        (tr.translate_y() - (-20.0)).abs() < 0.5,
        "push-out translate_y should be -20px, got {}",
        tr.translate_y()
    );

    // 2. StickyMode::Stack { max_depth: 2 }: both header 0 and header 5 pinned simultaneously!
    let specs_stack = sticky_specs_from_indices(&[0, 5, 10]);
    let mut h_stack = Harness::new(400.0, 240.0, move || {
        VirtualList::builder()
            .item_count(30usize)
            .fixed_item_size(40.0)
            .viewport_override(240.0)
            .sticky_mode(StickyMode::Stack { max_depth: 2 })
            .sticky_headers(specs_stack)
            .aria(AriaConfig::list("Sections"))
            .render_sticky_header(|p: StickyHeaderPlacement| {
                Text(format!("sec {}", p.index)).into_any_view()
            })
            .render_item(|idx| Text(format!("row {idx}")).into_any_view())
            .test_id("sticky-stack")
            .build()
    });
    let scroller_stack = h_stack.find("sticky-stack");
    h_stack.dispatch_scroll(scroller_stack, 0.0, 220.0, 16);
    let s0 = h_stack.find("sticky-stack-sticky-0");
    let s5 = h_stack.find("sticky-stack-sticky-5");
    let ty0 = h_stack.surface.store().try_row::<Transform>(s0).expect("t0").translate_y();
    let ty5 = h_stack.surface.store().try_row::<Transform>(s5).expect("t5").translate_y();
    assert!((ty0 - 0.0).abs() < 0.5, "depth-0 stacked header at y=0, got {ty0}");
    assert!((ty5 - 40.0).abs() < 0.5, "depth-1 stacked header at y=40, got {ty5}");

    // 3. Web CoordMapper compression for huge lists.
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let mut h_web = Harness::new(400.0, 400.0, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 10_000,
            fixed_item_size: Some(50.0), // 500,000px logical > 100,000px test cap
            enable_web_coord_compression: true,
            web_max_safe_scroll_px: 100_000,
            web_page_span_px: 20_000,
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(400.0)
            .test_id("web-huge")
            .render_item(|idx| Text(format!("{idx}")).into_any_view())
            .build()
    });
    let ctrl = ctrl_slot.get().expect("ctrl");
    let scroller_web = h_web.find("web-huge");
    assert!(h_web.surface.in_root_scope(|| ctrl.is_web_compressed()));
    assert_eq!(h_web.scroll_row(scroller_web).virtual_total_height(), Some(100_000.0));

    h_web.surface.in_root_scope(|| ctrl.scroll_to_index(5_000, ScrollAlign::Start));
    h_web.render();
    let vis = h_web.surface.in_root_scope(|| untrack(|| ctrl.visible_range().get()));
    assert!(vis.contains(&5_000), "compressed huge list must scroll accurately to index 5000: {vis:?}");
}

#[test]
fn surface_runtime_live_two_pass_pre_publish_zero_mismeasured_intermediate_frame() {
    struct PublishSpy {
        published_virtual_totals: Arc<Mutex<Vec<Option<f32>>>>,
    }
    impl FrameTickHook for PublishSpy {
        fn demand(&self) -> TickDemand {
            TickDemand::Idle
        }
        fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32, _now_ms: u64) -> TickDemand {
            TickDemand::Idle
        }
        fn on_layout(
            &mut self,
            store: &NodeStore,
            _rects: &[NvLayoutRect],
            _kinds: &[u8],
            _frame: u32,
        ) -> TickDemand {
            if let Some(scroller) = store.find_by_test_id("rt-vlist")
                && let Some(sr) = store.try_row::<Scroll>(scroller)
            {
                self.published_virtual_totals
                    .lock()
                    .expect("lock")
                    .push(sr.virtual_total_height());
            }
            TickDemand::Idle
        }
    }

    let spy_totals = Arc::new(Mutex::new(Vec::new()));
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        Node::new()
            .style(TypedStyle::new().width_px(400.0).height_px(300.0).flex_col())
            .child(
                VirtualList::builder()
                    .item_count(20usize)
                    // Intentionally wrong initial estimate (40px) vs real child height (100px)!
                    .item_size_estimate(40.0)
                    .viewport_override(300.0)
                    .overscan(OverscanConfig {
                        base_px16: Px16::from_px_u32(0),
                        trailing_px16: Px16::from_px_u32(0),
                        max_leading_px16: Px16::from_px_u32(0),
                        lookahead_secs: 0.0,
                    })
                    .test_id("rt-vlist")
                    .render_item(|idx| {
                        Node::new()
                            .style(TypedStyle::new().width_pct(100.0).height_px(100.0))
                            .child(Text(format!("row {idx}")))
                            .into_any_view()
                    })
                    .build(),
            )
    });

    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        })
        .tick_hook(Box::new(PublishSpy {
            published_virtual_totals: Arc::clone(&spy_totals),
        }))
        .app(Box::new(app))
        .build();

    let out = rt.tick_ex(1.0 / 60.0, 100).expect("initial 2-pass tick");
    assert!(out.changed);

    // Exactly ONE published frame (`frame_id == 1`), and its published virtual_total_height MUST
    // ALREADY reflect the converged 100px measured items (NOT the initial 20 * 40 = 800px guess!).
    assert_eq!(rt.acquire_scene().expect("scene").view().frame_id, 1);
    let totals = spy_totals.lock().expect("lock").clone();
    assert_eq!(totals.len(), 1, "expected exactly 1 published frame, saw {totals:?}");
    let published_total = totals[0].expect("virtual_total_height present on frame 1");
    assert!(
        (published_total - 2000.0).abs() < 1.0,
        "2-pass pre-publish must converge 20 * 100px = 2000px before Frame 1 publish, got {published_total}"
    );
}

#[test]
fn sixteen_simultaneous_resize_measurements_coalesce_to_one_reconcile_and_converge_pass_one() {
    // 1. Direct batch proof: 16 simultaneous `LayoutEvent::Resize` item measurements in ONE
    //    `EventBatchBuf` must invoke `reconcile_and_sync` EXACTLY 1 time (not 16)!
    let ctrl_slot: Rc<Cell<Option<VirtualListController>>> = Rc::new(Cell::new(None));
    let ctrl_cap = Rc::clone(&ctrl_slot);
    let mut h = Harness::new(400.0, 640.0, move || {
        let ctrl = VirtualListController::new(VirtualListControllerConfig {
            item_count: 40,
            item_size_estimate: 40.0,
            overscan: OverscanConfig {
                base_px16: Px16::from_px_u32(0),
                trailing_px16: Px16::from_px_u32(0),
                max_leading_px16: Px16::from_px_u32(0),
                lookahead_secs: 0.0,
            },
            ..VirtualListControllerConfig::default()
        });
        ctrl_cap.set(Some(ctrl));
        VirtualList::builder()
            .controller(ctrl)
            .viewport_override(640.0)
            .test_id("coal16")
            .render_item(|idx| {
                Node::new()
                    .style(TypedStyle::new().width_pct(100.0).height_px(40.0))
                    .child(Text(format!("row {idx}")))
                    .into_any_view()
            })
            .build()
    });
    h.pump_layout(2);
    let ctrl = ctrl_slot.get().expect("ctrl");

    let item_nodes: Vec<NodeId> = (0..16).map(|i| h.find(&format!("coal16-item-{i}"))).collect();
    let reconciles_before = h.surface.in_root_scope(|| ctrl.reconcile_count());
    let mut batch = EventBatchBuf::with_capacity(16, 0);
    h.ts_us += 16_000;
    for (i, &nid) in item_nodes.iter().enumerate() {
        batch.push_resize(
            SurfaceId::ROOT,
            nid,
            TimestampUs(h.ts_us),
            400.0,
            50.0 + (i as f32) * 4.0,
        );
    }
    assert!(h.surface.dispatch_events(batch.as_validated()));
    let reconciles_after = h.surface.in_root_scope(|| ctrl.reconcile_count());
    assert_eq!(
        reconciles_after - reconciles_before,
        1,
        "16 simultaneous item Resize events in one batch must coalesce into exactly 1 reconcile, saw {}",
        reconciles_after - reconciles_before
    );
    for i in 0..16 {
        let measured = h.surface.in_root_scope(|| ctrl.item_size(i));
        let expected = 50.0 + (i as f32) * 4.0;
        assert!(
            (measured - expected).abs() < 0.5,
            "item {i} must converge to {expected}px in the single batch flush, got {measured}"
        );
    }

    // 2. Live `SurfaceRuntime` Pass-1 convergence proof for 16 variable-height auto-measured items.
    let expected_total: f32 = (0..16).map(|i| 48.0 + (i as f32) * 2.0).sum();
    let spy_totals = Arc::new(Mutex::new(Vec::new()));
    struct TotalsSpy(Arc<Mutex<Vec<Option<f32>>>>);
    impl FrameTickHook for TotalsSpy {
        fn demand(&self) -> TickDemand { TickDemand::Idle }
        fn tick(&mut self, _: &mut Transaction<'_>, _: f32, _: u64) -> TickDemand { TickDemand::Idle }
        fn on_layout(&mut self, store: &NodeStore, _: &[NvLayoutRect], _: &[u8], _: u32) -> TickDemand {
            if let Some(sc) = store.find_by_test_id("rt-coal16")
                && let Some(sr) = store.try_row::<Scroll>(sc)
            {
                self.0.lock().expect("lock").push(sr.virtual_total_height());
            }
            TickDemand::Idle
        }
    }
    let app = ReactiveRuntimeApp::from_view(SurfaceId::ROOT, || {
        Node::new()
            .style(TypedStyle::new().width_px(400.0).height_px(640.0).flex_col())
            .child(
                VirtualList::builder()
                    .item_count(16usize)
                    .item_size_estimate(40.0)
                    .viewport_override(640.0)
                    .overscan(OverscanConfig {
                        base_px16: Px16::from_px_u32(0),
                        trailing_px16: Px16::from_px_u32(0),
                        max_leading_px16: Px16::from_px_u32(0),
                        lookahead_secs: 0.0,
                    })
                    .test_id("rt-coal16")
                    .render_item(|idx| {
                        Node::new()
                            .style(TypedStyle::new().width_pct(100.0).height_px(48.0 + (idx as f32) * 2.0))
                            .child(Text(format!("rt row {idx}")))
                            .into_any_view()
                    })
                    .build(),
            )
    });
    let mut rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 640.0, scale_factor: 1.0 })
        .tick_hook(Box::new(TotalsSpy(Arc::clone(&spy_totals))))
        .app(Box::new(app))
        .build();
    let out = rt.tick_ex(1.0 / 60.0, 100).expect("pass-1 tick");
    assert!(out.changed);
    assert_eq!(rt.acquire_scene().expect("scene").view().frame_id, 1);
    let published = spy_totals.lock().expect("lock");
    assert_eq!(published.len(), 1, "expected 1 published frame, got {published:?}");
    assert!(
        published[0].is_some_and(|tot| (tot - expected_total).abs() <= 1.0),
        "all 16 items must converge in Pass 1 to exact total {expected_total}px, got {:?}",
        published[0]
    );
}
