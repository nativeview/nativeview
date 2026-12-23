//! AnchorEngine, scroll helpers (`CoordMapper`, `VelocityTracker`, `EdgeLatch`,
//! `ViewabilityTracker`), `RenderStack`, and `StickyHeaderEngine` edge-case & regression tests.

use nativeview_virtual_list::{
    AdjustmentReason, AnchorAction, AnchorConfig, AnchorEngine, CoordMapper, EdgeLatch,
    EdgeLatchConfig, EdgeThreshold, IndexCatalog, InitialAnchor, ItemKey, ItemLoadState, ItemType,
    LinearLayout, LinearLayoutConfig, MvcpConfig, OverscanConfig, PlacedItem, PrefetchConfig, Px16,
    Px16Sum, ReconcileTrigger, RecycleMode, RecyclePoolConfig, RenderStack, RevealPhase,
    ScrollAlign, SizeModel, SliceCatalog, StickToEndConfig, StickyHeaderEngine,
    StickyHeaderPlacement, StickyMode, StickySpec, TravelDirection, UserScrollState,
    VelocityTracker, ViewabilityConfig, ViewabilityEvent, ViewabilityTracker, ViewportGeometry,
    VirtualLayout, WebAnchorLockConfig,
};

#[test]
fn anchor_engine_ux_gesture_guard_mvcp_bounce_and_web_lock() {
    let layout = LinearLayout::new(LinearLayoutConfig::default());
    let mut sizes = SizeModel::new(100, Px16::from_px_u32(50));
    let mut keys: Vec<ItemKey> = (0..100).map(|i| ItemKey::from_u64(1000 + i)).collect();

    let cfg = AnchorConfig {
        mvcp: MvcpConfig::default(),
        web_lock: WebAnchorLockConfig::web_default(),
        ..AnchorConfig::default()
    };
    let mut engine = AnchorEngine::new(cfg, Px16::from_px_u32(300));
    engine.on_user_scroll(UserScrollState::Idle, Px16Sum::from_px_u64(500).raw() as i64);

    let catalog_pairs: Vec<(ItemKey, ItemType)> =
        keys.iter().map(|&k| (k, ItemType::DEFAULT)).collect();
    let mut visible = Vec::new();
    let vp = ViewportGeometry::new(
        Px16Sum::from_px_u64(500),
        Px16::from_px_u32(300),
        Px16::from_px_u32(360),
        Px16::ZERO,
        Px16::ZERO,
    );
    layout.compute_visible(&sizes, &SliceCatalog::new(&catalog_pairs), &vp, &mut visible);
    let snap = engine.capture_anchor(&visible).expect("anchor captured");
    assert_eq!(snap.key, ItemKey::from_u64(1010));

    // Active fling: routine above-fold measurement MUST NEVER yank scroll offset.
    engine.set_user_state(UserScrollState::Flinging);
    sizes.record_measurement(
        2,
        keys[2],
        ItemType::DEFAULT,
        Px16::from_px_u32(120),
        ItemLoadState::Ready,
    );
    let fling_act = engine.reconcile(
        &layout,
        &sizes,
        ReconcileTrigger::Measurement,
        10,
        |k, _| keys.iter().position(|&x| x == k),
    );
    assert_eq!(fling_act, AnchorAction::SuppressedActiveGesture);
    assert_eq!(engine.session().scroll_signed_px16, Px16Sum::from_px_u64(500).raw() as i64);

    // Return to Idle -> prepend 5 items -> MVCP shifts scroll by prepended height + engages Web lock.
    engine.set_user_state(UserScrollState::Idle);
    let pairs2: Vec<(ItemKey, ItemType)> = keys.iter().map(|&k| (k, ItemType::DEFAULT)).collect();
    layout.compute_visible(&sizes, &SliceCatalog::new(&pairs2), &vp, &mut visible);
    engine.capture_anchor(&visible);

    sizes.prepend(5);
    for i in 0..5u64 {
        keys.insert(0, ItemKey::from_u64(500 + i));
    }
    let prepend_act = engine.reconcile(
        &layout,
        &sizes,
        ReconcileTrigger::Prepend { count: 5 },
        100,
        |k, _| keys.iter().position(|&x| x == k),
    );
    assert!(matches!(
        prepend_act,
        AnchorAction::Adjust {
            reason: AdjustmentReason::Mvcp,
            delta_px16,
            ..
        } if delta_px16 > 0
    ));
    assert!(engine.is_web_lock_active());

    // Two quiet passes release the Web anchor lock.
    assert_eq!(
        engine.reconcile(&layout, &sizes, ReconcileTrigger::Tick, 116, |k, _| keys
            .iter()
            .position(|&x| x == k)),
        AnchorAction::None
    );
    assert!(engine.is_web_lock_active());
    assert_eq!(
        engine.reconcile(&layout, &sizes, ReconcileTrigger::Tick, 132, |k, _| keys
            .iter()
            .position(|&x| x == k)),
        AnchorAction::None
    );
    assert!(!engine.is_web_lock_active());

    // User scroll immediately cancels an active Web lock.
    engine.engage_web_lock(200);
    assert!(engine.is_web_lock_active());
    engine.on_user_scroll(UserScrollState::Dragging, engine.session().scroll_signed_px16 + 160);
    assert!(!engine.is_web_lock_active());

    // Top rubber-band bounce defers reconciliation.
    engine.on_user_scroll(UserScrollState::Idle, -160);
    let bounce = engine.reconcile(&layout, &sizes, ReconcileTrigger::Measurement, 250, |k, _| {
        keys.iter().position(|&x| x == k)
    });
    assert_eq!(bounce, AnchorAction::DeferredBounce);

    // Content shrink near end produces predicted native clamp compensation.
    let near_end = layout
        .total_extent(&sizes)
        .saturating_sub_px16(Px16::from_px_u32(300));
    engine.on_user_scroll(UserScrollState::Idle, near_end.raw() as i64);
    engine.reconcile(&layout, &sizes, ReconcileTrigger::Tick, 260, |_, _| None);
    sizes.truncate(20);
    keys.truncate(20);
    let shrink = engine.reconcile(&layout, &sizes, ReconcileTrigger::Mutation, 270, |_, _| None);
    assert!(matches!(
        shrink,
        AnchorAction::Adjust {
            reason: AdjustmentReason::NativeClampShrink,
            clamped_delta_px16: 0,
            delta_px16,
            ..
        } if delta_px16 < 0
    ));
}

#[test]
fn anchor_shrink_under_web_lock_and_empty_to_populated_initial_end() {
    let layout = LinearLayout::new(LinearLayoutConfig::default());

    // 1. InitialAnchor::End starting empty -> stays Settling until items populate, then settles.
    let mut empty_sizes = SizeModel::new(0, Px16::from_px_u32(50));
    let mut chat = AnchorEngine::new(
        AnchorConfig {
            initial_anchor: InitialAnchor::End,
            stick_to_end: StickToEndConfig {
                enabled: true,
                threshold_px16: Px16::from_px_u32(48),
                on_append: true,
                on_tail_grow: true,
            },
            ..AnchorConfig::default()
        },
        Px16::from_px_u32(400),
    );
    assert_eq!(
        chat.reconcile(&layout, &empty_sizes, ReconcileTrigger::Tick, 0, |_, _| None),
        AnchorAction::None
    );
    assert_eq!(chat.reveal_phase(), RevealPhase::Settling);

    empty_sizes.append(30);
    let jump = chat.reconcile(&layout, &empty_sizes, ReconcileTrigger::Mutation, 16, |_, _| None);
    assert!(matches!(
        jump,
        AnchorAction::Adjust {
            target_scroll_px16,
            reason: AdjustmentReason::InitialAnchor,
            ..
        } if target_scroll_px16 == Px16Sum::from_px_u64(1100)
    ));
    assert_eq!(
        chat.reconcile(&layout, &empty_sizes, ReconcileTrigger::Tick, 32, |_, _| None),
        AnchorAction::None
    );
    assert_eq!(chat.reveal_phase(), RevealPhase::Revealed);
    assert!(chat.is_stuck_to_end());

    // Scrolling up within threshold disengages stick-to-end; lifting finger (delta == 0) must NOT re-engage it.
    let top_drag = chat.session().scroll_signed_px16 - Px16::from_px_u32(16).raw() as i64;
    chat.on_user_scroll(UserScrollState::Dragging, top_drag);
    assert!(!chat.is_stuck_to_end());
    chat.on_user_scroll(UserScrollState::Idle, top_drag);
    assert!(
        !chat.is_stuck_to_end(),
        "releasing touch at same offset after scrolling up must not re-engage stick_to_end"
    );

    // 2. Content shrink while WebAnchorLock is active must clamp scroll_signed_px16 cleanly
    //    instead of stranding scroll > max_scroll and wedging into DeferredBounce on next tick.
    let mut sizes = SizeModel::new(40, Px16::from_px_u32(50));
    let keys: Vec<ItemKey> = (0..40).map(ItemKey::from_u64).collect();
    let pairs: Vec<(ItemKey, ItemType)> = keys.iter().map(|&k| (k, ItemType::DEFAULT)).collect();
    let mut engine = AnchorEngine::new(
        AnchorConfig {
            mvcp: MvcpConfig::default(),
            web_lock: WebAnchorLockConfig::web_default(),
            ..AnchorConfig::default()
        },
        Px16::from_px_u32(400),
    );
    let end_scroll = Px16Sum::from_px_u64(1600);
    engine.on_user_scroll(UserScrollState::Idle, end_scroll.raw() as i64);
    engine.reconcile(&layout, &sizes, ReconcileTrigger::Tick, 0, |_, _| None);
    let mut vis = Vec::new();
    let vp = ViewportGeometry::new(
        end_scroll,
        Px16::from_px_u32(400),
        Px16::from_px_u32(300),
        Px16::ZERO,
        Px16::ZERO,
    );
    layout.compute_visible(&sizes, &SliceCatalog::new(&pairs), &vp, &mut vis);
    engine.capture_anchor(&vis);
    engine.engage_web_lock(10);
    assert!(engine.is_web_lock_active());

    // Shrink list so new max_scroll = 1000 < prev_scroll (1600) while anchor still maps >= 1000.
    sizes.truncate(28);
    let shrink_act = engine.reconcile(&layout, &sizes, ReconcileTrigger::Mutation, 26, |k, _| {
        keys.iter().take(28).position(|&x| x == k)
    });
    assert!(matches!(
        shrink_act,
        AnchorAction::Adjust {
            target_scroll_px16,
            reason: AdjustmentReason::NativeClampShrink,
            ..
        } if target_scroll_px16 == Px16Sum::from_px_u64(1000)
    ));
    assert_eq!(engine.session().scroll_signed_px16, Px16Sum::from_px_u64(1000).raw() as i64);
    let next_act = engine.reconcile(&layout, &sizes, ReconcileTrigger::Tick, 42, |k, _| {
        keys.iter().take(28).position(|&x| x == k)
    });
    assert_ne!(
        next_act,
        AnchorAction::DeferredBounce,
        "post-shrink reconcile must never wedge into DeferredBounce"
    );
}

#[test]
fn un_inverted_streaming_chat_stick_to_end_and_scroll_to_index() {
    let layout = LinearLayout::new(LinearLayoutConfig::default());
    let mut sizes = SizeModel::new(3, Px16::from_px_u32(50));
    let chat_cfg = AnchorConfig {
        initial_anchor: InitialAnchor::End,
        stick_to_end: StickToEndConfig {
            enabled: true,
            threshold_px16: Px16::from_px_u32(48),
            on_append: true,
            on_tail_grow: true,
        },
        align_items_at_end: true,
        ..AnchorConfig::default()
    };
    let mut engine = AnchorEngine::new(chat_cfg, Px16::from_px_u32(400));
    assert_eq!(engine.reveal_phase(), RevealPhase::Settling);

    // Short conversation (150px < 400px viewport) aligns at end via 250px spacer.
    assert_eq!(
        engine.align_items_at_end_spacer(layout.total_extent(&sizes)),
        Px16Sum::from_px_u64(250)
    );

    // Populate 30 messages (1500px > 400px viewport) -> initial settle jumps to max_scroll (1100px).
    sizes.append(27);
    let step1 = engine.reconcile(&layout, &sizes, ReconcileTrigger::Tick, 0, |_, _| None);
    assert!(matches!(
        step1,
        AnchorAction::Adjust {
            target_scroll_px16,
            reason: AdjustmentReason::InitialAnchor,
            ..
        } if target_scroll_px16 == Px16Sum::from_px_u64(1100)
    ));
    let step2 = engine.reconcile(&layout, &sizes, ReconcileTrigger::Tick, 16, |_, _| None);
    assert_eq!(step2, AnchorAction::None);
    assert_eq!(engine.reveal_phase(), RevealPhase::Revealed);
    assert!(engine.is_stuck_to_end());

    // Appending a new chat message follows to new end.
    sizes.append(1);
    let app = engine.reconcile(
        &layout,
        &sizes,
        ReconcileTrigger::Append { count: 1 },
        32,
        |_, _| None,
    );
    assert!(matches!(
        app,
        AnchorAction::Adjust {
            target_scroll_px16,
            reason: AdjustmentReason::StickToEnd,
            ..
        } if target_scroll_px16 == Px16Sum::from_px_u64(1150)
    ));

    // Streaming tail token growth follows smoothly.
    sizes.record_measurement(
        30,
        ItemKey::from_u64(30),
        ItemType::DEFAULT,
        Px16::from_px_u32(130),
        ItemLoadState::Ready,
    );
    let grow = engine.reconcile(&layout, &sizes, ReconcileTrigger::TailGrow, 48, |_, _| None);
    assert!(matches!(
        grow,
        AnchorAction::Adjust {
            reason: AdjustmentReason::StickToEnd,
            ..
        }
    ));

    // Upward user scroll immediately disengages stick-to-end.
    engine.on_user_scroll(UserScrollState::Dragging, engine.session().scroll_signed_px16 - 320);
    assert!(!engine.is_stuck_to_end());

    // Multi-step scroll_to_index converges and cancels on user input.
    engine.set_user_state(UserScrollState::Idle);
    engine.request_scroll_to_index(5, ScrollAlign::Start);
    assert!(engine.is_scroll_to_active());
    let jump = engine.reconcile(&layout, &sizes, ReconcileTrigger::Tick, 64, |_, _| None);
    assert!(matches!(
        jump,
        AnchorAction::Adjust {
            reason: AdjustmentReason::ScrollToIndex,
            ..
        }
    ));
    engine.on_user_scroll(UserScrollState::Dragging, engine.session().scroll_signed_px16 + 16);
    assert!(!engine.is_scroll_to_active());
}

#[test]
fn scroll_helpers_10m_coord_mapper_velocity_edge_latch_and_viewability() {
    // 10,000,000 rows * 50px = 500,000,000 px logical height on Web (capped at 8,000,000 px).
    let mut mapper = CoordMapper::web_default();
    let total_10m = Px16Sum::from_px_u64(500_000_000);
    let vp_main = Px16::from_px_u32(800);
    mapper.update_metrics(total_10m, vp_main);
    assert!(mapper.is_compressed());
    assert_eq!(mapper.visual_extent(), Px16Sum::from_px_u64(8_000_000));

    // Jump to middle (~250M logical px) and verify lossless 1:1 roundtrip inside active page.
    let mid_vis = mapper.logical_to_visual(Px16Sum::from_px_u64(250_000_000));
    assert!(mid_vis <= mapper.max_visual_scroll());
    for delta_px in [0u64, 17, 500, 12_345] {
        let vis = mid_vis.saturating_add(Px16Sum::from_px_u64(delta_px));
        let log = mapper.visual_to_logical(vis);
        assert_eq!(log, Px16Sum::from_px_u64(250_000_000 + delta_px));
        assert_eq!(mapper.logical_to_visual(log), vis);
    }
    // Exact start & end boundaries.
    assert_eq!(mapper.visual_to_logical(Px16Sum::ZERO), Px16Sum::ZERO);
    assert_eq!(
        mapper.visual_to_logical(mapper.max_visual_scroll()),
        mapper.max_logical_scroll()
    );

    // Page boundary continuity & strict monotonicity (no million-pixel teleports or backward jumps).
    let mut mono = CoordMapper::web_default();
    mono.update_metrics(Px16Sum::from_px_u64(100_000_000), Px16::from_px_u32(1000));
    let at_edge = mono.visual_to_logical(Px16Sum::from_px_u64(1_000_000));
    assert_eq!(at_edge, Px16Sum::from_px_u64(1_000_000));
    let past_edge = mono.visual_to_logical(Px16Sum::from_px_u64(1_000_001));
    assert!(past_edge > at_edge);
    assert!(
        past_edge.raw() - at_edge.raw() < Px16Sum::from_px_u64(100).raw(),
        "1px step across page boundary must not teleport: {at_edge} -> {past_edge}"
    );
    // Sweeping visual scroll across the full scrollbar stays strictly monotonic without teleports.
    let mut prev_l = past_edge;
    for step in 11..=80u64 {
        let v = Px16Sum::from_px_u64(step * 100_000).min(mono.max_visual_scroll());
        let l = mono.visual_to_logical(v);
        assert!(l >= prev_l, "visual_to_logical regressed: {prev_l} -> {l} at {v}");
        prev_l = l;
    }
    assert_eq!(prev_l, mono.max_logical_scroll());

    // Programmatic logical jumps stay strictly monotonic, proportional, and exact-roundtrip.
    let mut prog = CoordMapper::web_default();
    prog.update_metrics(Px16Sum::from_px_u64(100_000_000), Px16::from_px_u32(1000));
    let mut prev_v = Px16Sum::ZERO;
    for step in 0..=40u64 {
        let l = Px16Sum::from_px_u64(step * 2_500_000);
        let v = prog.logical_to_visual(l);
        assert!(v >= prev_v, "logical_to_visual regressed: {prev_v} -> {v} at {l}");
        assert_eq!(prog.visual_to_logical(v), l.min(prog.max_logical_scroll()));
        prev_v = v;
    }
    // Shrinking while compressed clamps page origins cleanly.
    prog.update_metrics(Px16Sum::from_px_u64(12_000_000), Px16::from_px_u32(1000));
    assert!(prog.logical_to_visual(Px16Sum::from_px_u64(6_000_000)) <= prog.max_visual_scroll());

    // VelocityTracker directional overscan, lazy prefetch bias, and immediate post-pause recovery.
    let mut vel = VelocityTracker::new();
    vel.record(Px16Sum::from_px_u64(1000), 0);
    vel.record(Px16Sum::from_px_u64(1500), 100);
    assert_eq!(vel.direction(), TravelDirection::Forward);
    let (ov_before, ov_after) = vel.overscan_px16(&OverscanConfig::default());
    assert!(ov_after > ov_before);
    let pf = vel.prefetch_range(20, 30, 1000, &PrefetchConfig::default());
    assert!(pf.end - 30 > 20 - pf.start);
    // After a 1-second pause, the second sample of a new fling immediately reports live velocity.
    assert_eq!(vel.record(Px16Sum::from_px_u64(1500), 1100), 0.0);
    let post_pause = vel.record(Px16Sum::from_px_u64(1580), 1116);
    assert!(post_pause > 4000.0, "post-pause fling velocity must recover immediately: {post_pause}");
    // Duplicate-millisecond scroll events mid-fling preserve velocity instead of collapsing to 0.
    let dup_ms = vel.record(Px16Sum::from_px_u64(1660), 1116);
    assert!(dup_ms > 4000.0, "same-ms scroll event must not collapse velocity to 0: {dup_ms}");
    // Seeded resting offset reacts immediately on frame 1 of a flick.
    let mut onset = VelocityTracker::new();
    onset.seed_offset(Px16Sum::from_px_u64(0));
    let frame1 = onset.record(Px16Sum::from_px_u64(240), 16);
    assert!(frame1 > 10_000.0, "frame-1 flick onset must react immediately: {frame1}");

    // EdgeLatch hysteresis and dataset-growth re-arm.
    let mut latch = EdgeLatch::new(EdgeLatchConfig {
        start_threshold: EdgeThreshold::Px(Px16::from_px_u32(100)),
        end_threshold: EdgeThreshold::ViewportFraction(0.5),
        hysteresis_px16: Px16::from_px_u32(40),
    });
    let ev1 = latch.update(Px16Sum::from_px_u64(1800), Px16::from_px_u32(400), Px16Sum::from_px_u64(2300), 40);
    assert!(ev1.end_reached);
    let ev2 = latch.update(Px16Sum::from_px_u64(1810), Px16::from_px_u32(400), Px16Sum::from_px_u64(2300), 40);
    assert!(!ev2.end_reached);
    latch.on_dataset_changed(60);
    let ev3 = latch.update(Px16Sum::from_px_u64(2800), Px16::from_px_u32(400), Px16Sum::from_px_u64(3300), 60);
    assert!(ev3.end_reached);

    // ViewabilityTracker dwell gating & departure.
    let mut vt = ViewabilityTracker::new(ViewabilityConfig {
        min_visible_pct: 0.5,
        min_dwell_ms: 200,
    });
    let placed = vec![PlacedItem {
        index: 0,
        key: ItemKey::from_u64(42),
        item_type: ItemType::DEFAULT,
        main_offset_px16: Px16Sum::from_px_u64(100),
        cross_offset_px16: Px16::ZERO,
        main_size_px16: Px16::from_px_u32(100),
        cross_size_px16: Px16::from_px_u32(300),
        measured: true,
    }];
    let mut evs: Vec<ViewabilityEvent> = Vec::new();
    vt.update(&placed, Px16Sum::from_px_u64(100), Px16Sum::from_px_u64(500), 0, &mut evs);
    assert!(evs.is_empty());
    vt.update(&placed, Px16Sum::from_px_u64(100), Px16Sum::from_px_u64(500), 250, &mut evs);
    assert_eq!(evs.len(), 1);
    assert!(evs[0].viewable);
    vt.update(&placed, Px16Sum::from_px_u64(600), Px16Sum::from_px_u64(1000), 300, &mut evs);
    assert_eq!(evs.len(), 1);
    assert!(!evs[0].viewable);
}

#[test]
fn render_stack_two_pass_preservation_typed_isolation_and_zero_pool() {
    let mk = |idx: usize, ty: u16| PlacedItem {
        index: idx,
        key: ItemKey::from_u64(idx as u64),
        item_type: ItemType::new(ty),
        main_offset_px16: Px16Sum::from_px_u64(idx as u64 * 40),
        cross_offset_px16: Px16::ZERO,
        main_size_px16: Px16::from_px_u32(40),
        cross_size_px16: Px16::from_px_u32(300),
        measured: true,
    };

    let mut stack = RenderStack::new(RecycleMode::Recycled(RecyclePoolConfig {
        max_pool_size: 8,
        max_per_type: 4,
        ..RecyclePoolConfig::default()
    }));
    let frame1 = [mk(0, 0), mk(1, 0), mk(2, 1)];
    let s1 = stack.sync(&frame1).to_vec();
    let slot_of_1 = s1[1].slot_id;
    let slot_of_0 = s1[0].slot_id;

    // Frame 2: item 0 (type 0) departs, item 1 stays, item 3 (type 0) enters, item 4 (type 2) enters.
    let frame2 = [mk(1, 0), mk(2, 1), mk(3, 0), mk(4, 2)];
    let s2 = stack.sync(&frame2).to_vec();
    assert_eq!(s2[0].slot_id, slot_of_1);
    assert_eq!(s2[0].recycle_epoch, 0);
    assert!(!s2[0].reused);
    assert_eq!(s2[2].slot_id, slot_of_0);
    assert_eq!(s2[2].recycle_epoch, 1);
    assert!(s2[2].reused);
    assert!(!s2[3].reused);

    // Same ItemKey changing ItemType must retire old-type slot and assign a new-type slot.
    let mut changed_type = mk(1, 5);
    changed_type.key = ItemKey::from_u64(1);
    let s3 = stack.sync(&[changed_type]).to_vec();
    assert_ne!(s3[0].slot_id, slot_of_1);
    assert_eq!(s3[0].item_type, ItemType::new(5));

    // max_pool_size == 0 discards retired slots cleanly without recycling.
    let mut zero_pool = RenderStack::new(RecycleMode::Recycled(RecyclePoolConfig {
        max_pool_size: 0,
        max_per_type: 4,
        ..RecyclePoolConfig::default()
    }));
    let z1 = zero_pool.sync(&[mk(0, 0)]).to_vec();
    let z2 = zero_pool.sync(&[mk(1, 0)]).to_vec();
    assert_ne!(z1[0].slot_id, z2[0].slot_id);
    assert!(!z2[0].reused);
    assert_eq!(zero_pool.pooled_count(), 0);

    // Keyed mode (opt-out) never recycles.
    let mut keyed = RenderStack::new(RecycleMode::Keyed);
    let k1 = keyed.sync(&[mk(0, 0)]).to_vec();
    let k2 = keyed.sync(&[mk(1, 0)]).to_vec();
    assert_ne!(k1[0].slot_id, k2[0].slot_id);
    assert!(!k2[0].reused);
    assert_eq!(keyed.pooled_count(), 0);
}

#[test]
fn sticky_headers_push_stack_and_max_level_edge_case() {
    let sizes = SizeModel::new(40, Px16::from_px_u32(40));
    let catalog = IndexCatalog::new(40);
    let headers = [0usize, 10, 20];
    let mut out: Vec<StickyHeaderPlacement> = Vec::new();

    // Push mode: header 0 pinned at scroll=100px, then pushed out as header 10 (at 400px) enters [360..400].
    let push_engine = StickyHeaderEngine::new(StickyMode::Push);
    push_engine.compute(
        &headers,
        &sizes,
        &catalog,
        Px16::ZERO,
        Px16::ZERO,
        Px16Sum::from_px_u64(380),
        &mut out,
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].index, 0);
    assert_eq!(out[0].pushed_by_px16, Px16::from_px_u32(20));
    assert_eq!(out[0].pinned_offset_px16, Px16Sum::from_px_u64(360));

    // Stack mode: scrolled past header 0 and header 10 -> both stacked cumulatively.
    let stack_engine = StickyHeaderEngine::new(StickyMode::Stack { max_depth: 3 });
    stack_engine.compute(
        &headers,
        &sizes,
        &catalog,
        Px16::ZERO,
        Px16::ZERO,
        Px16Sum::from_px_u64(500),
        &mut out,
    );
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].index, 0);
    assert_eq!(out[0].pinned_offset_px16, Px16Sum::from_px_u64(500));
    assert_eq!(out[1].index, 10);
    assert_eq!(out[1].pinned_offset_px16, Px16Sum::from_px_u64(540));

    // Leveled stack: level 0 (0) + level 1 (5) stacked; approaching level 1 (10) pushes level 1 only.
    let specs = [
        StickySpec { index: 0, level: 0 },
        StickySpec { index: 5, level: 1 },
        StickySpec { index: 10, level: 1 },
        StickySpec { index: 20, level: 0 },
    ];
    stack_engine.compute_leveled(
        &specs,
        &sizes,
        &catalog,
        Px16::ZERO,
        Px16::ZERO,
        Px16Sum::from_px_u64(340),
        &mut out,
    );
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].index, 0);
    assert_eq!(out[0].pushed_by_px16, Px16::ZERO);
    assert_eq!(out[1].index, 5);
    assert_eq!(out[1].pushed_by_px16, Px16::from_px_u32(20));

    // Level == u16::MAX must not underflow chain_len.
    let max_level_specs = [
        StickySpec { index: 0, level: u16::MAX },
        StickySpec { index: 5, level: u16::MAX },
    ];
    stack_engine.compute_leveled(
        &max_level_specs,
        &sizes,
        &catalog,
        Px16::ZERO,
        Px16::ZERO,
        Px16Sum::from_px_u64(60),
        &mut out,
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].index, 0);
}

#[test]
fn prepend_immediately_after_scroll_to_index_cancels_stale_index_and_applies_mvcp() {
    let mut sizes = SizeModel::new(1_000, Px16::from_px_u32(47));
    for i in 0..1_000 {
        let h = [38u32, 48, 58, 44][i % 4];
        let _ = sizes.record_measurement(
            i,
            ItemKey::from_u64((i as u64) + 1_000),
            ItemType::DEFAULT,
            Px16::from_px_u32(h),
            ItemLoadState::Ready,
        );
    }
    let mut layout = LinearLayout::new(LinearLayoutConfig::default());
    layout.sync_sizes(&sizes);
    let mut engine = AnchorEngine::new(AnchorConfig::default(), Px16::from_px_u32(240));
    engine.request_scroll_to_index(500, ScrollAlign::Start);
    let jump = engine.reconcile(&layout, &sizes, ReconcileTrigger::Tick, 16, |_, _| None);
    assert!(matches!(jump, AnchorAction::Adjust { target_scroll_px16, reason: AdjustmentReason::ScrollToIndex, .. } if target_scroll_px16 == Px16Sum::from_px_u64(23_500)));
    engine.capture_anchor(&[PlacedItem {
        index: 500,
        key: ItemKey::from_u64(1_500),
        item_type: ItemType::DEFAULT,
        main_offset_px16: Px16Sum::from_px_u64(23_500),
        cross_offset_px16: Px16::ZERO,
        main_size_px16: Px16::from_px_u32(38),
        cross_size_px16: Px16::from_px_u32(300),
        measured: true,
    }]);
    sizes.prepend(3);
    for (idx, h) in [40u32, 56, 64].into_iter().enumerate() {
        let _ = sizes.record_measurement(idx, ItemKey::from_u64(999 - idx as u64), ItemType::DEFAULT, Px16::from_px_u32(h), ItemLoadState::Ready);
    }
    layout.sync_sizes(&sizes);
    let prepend = engine.reconcile(&layout, &sizes, ReconcileTrigger::Prepend { count: 3 }, 32, |k, _| (k.raw() == 1_500).then_some(503));
    assert!(!engine.is_scroll_to_active());
    assert!(matches!(prepend, AnchorAction::Adjust { target_scroll_px16, reason: AdjustmentReason::Mvcp, .. } if target_scroll_px16 == Px16Sum::from_px_u64(23_660)));
}
