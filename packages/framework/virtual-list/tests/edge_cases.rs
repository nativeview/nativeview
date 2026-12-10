//! Exhaustive edge-case tests covering every module of `nativeview-virtual-list`.

use nativeview_virtual_list::{
    AdjustmentReason, AnchorAction, AnchorConfig, AnchorEngine, AverageWindow, Axis, CoordMapper,
    Direction, EdgeLatch, EdgeLatchConfig, EdgeThreshold, FenwickSizeTree, HYSTERESIS_PX16,
    IndexCatalog, InitialAnchor, ItemKey, ItemLoadState, ItemType, LayoutSignature, LinearLayout,
    LinearLayoutConfig, MIN_ITEM_PX16, MeasuredSizeCache, MultiTypeAverageWindow, MvcpConfig,
    NavDirection, OverscanConfig, PlacedItem, PositioningMode, PrefetchConfig, Px16, Px16Sum,
    ReconcileTrigger, RecycleMode, RecyclePoolConfig, RenderStack, RevealPhase, ScrollAlign,
    SizeModel, SliceCatalog, StickToEndConfig, StickyHeaderEngine, StickyHeaderPlacement,
    StickyMode, StickySpec, TravelDirection, UserScrollState, VelocityTracker, ViewabilityConfig,
    ViewabilityEvent, ViewabilityTracker, ViewportGeometry, VirtualLayout, WebAnchorLockConfig,
};

#[test]
fn px16_sanitization_subpixel_and_hysteresis() {
    assert_eq!(Px16::from_f32(f32::NAN), Px16::ZERO);
    assert_eq!(Px16::from_f32(f32::INFINITY), Px16::ZERO);
    assert_eq!(Px16::from_f32(f32::NEG_INFINITY), Px16::ZERO);
    assert_eq!(Px16::from_f32(-0.0), Px16::ZERO);
    assert_eq!(Px16::from_f32(-42.5), Px16::ZERO);

    assert_eq!(Px16::from_f32_item(f32::NAN), MIN_ITEM_PX16);
    assert_eq!(Px16::from_f32_item(f32::INFINITY), MIN_ITEM_PX16);
    assert_eq!(Px16::from_f32_item(0.25), MIN_ITEM_PX16);

    // Exact 1/16 px (0.0625) precision across DPR fractions.
    let dpi_frac = Px16::from_f64(48.3125);
    assert_eq!(dpi_frac.raw(), 48 * 16 + 5);
    assert!((dpi_frac.to_f64() - 48.3125).abs() < 1e-12);

    // 0.5 px hysteresis boundary (8 px16).
    let base = Px16::from_f32(50.0);
    assert!(base.within_hysteresis(Px16::from_f32(50.5), HYSTERESIS_PX16));
    assert!(base.within_hysteresis(Px16::from_f32(49.5), HYSTERESIS_PX16));
    assert!(!base.within_hysteresis(Px16::from_f32(50.5625), HYSTERESIS_PX16));

    // Cumulative sum signed diff & clamping.
    let a = Px16Sum::from_px_u64(100);
    let b = Px16Sum::from_px_u64(140);
    assert_eq!(a.signed_diff(b), -40 * 16);
    assert_eq!(a.apply_signed_delta(-200 * 16), Px16Sum::ZERO);
}

#[test]
fn fenwick_zero_one_100k_and_o1_estimate_shift() {
    let est40 = Px16::from_px_u32(40);
    let est60 = Px16::from_px_u32(60);

    // 0 items.
    let empty = FenwickSizeTree::new(0);
    assert_eq!(empty.total_extent(est40), Px16Sum::ZERO);
    assert_eq!(empty.lower_bound_with_offset(Px16Sum::ZERO, est40), (0, Px16Sum::ZERO));

    // 1 item.
    let mut single = FenwickSizeTree::new(1);
    assert_eq!(single.total_extent(est40), Px16Sum::from_px_u64(40));
    single.set_measured(0, Px16::from_px_u32(75));
    assert_eq!(single.total_extent(est40), Px16Sum::from_px_u64(75));
    assert_eq!(single.total_extent(est60), Px16Sum::from_px_u64(75));

    // 100k items: changing default_estimate shifts all unmeasured rows in O(1).
    let mut big = FenwickSizeTree::new(100_000);
    assert_eq!(big.total_extent(est40), Px16Sum::from_px_u64(4_000_000));
    big.set_measured(50_000, Px16::from_px_u32(100));
    assert_eq!(big.measured_count(), 1);
    assert_eq!(big.unmeasured_count(), 99_999);
    assert_eq!(
        big.total_extent(est60),
        Px16Sum::from_px_u64(99_999 * 60 + 100)
    );
    assert_eq!(
        big.lower_bound_with_offset(Px16Sum::from_px_u64(50_000 * 60 + 50), est60),
        (50_000, Px16Sum::from_px_u64(50_000 * 60))
    );
    assert_eq!(
        big.lower_bound_with_offset(Px16Sum::from_px_u64(50_000 * 60 + 100), est60),
        (50_001, Px16Sum::from_px_u64(50_000 * 60 + 100))
    );
}

#[test]
fn fenwick_bitset_word_boundaries_mutations() {
    // Exercise 64-bit word boundaries (63, 64, 65, 127, 128).
    let est = Px16::from_px_u32(20);
    let mut tree = FenwickSizeTree::new(130);
    let mut reference = vec![(false, est); 130];

    for idx in [0usize, 1, 63, 64, 65, 127, 128, 129] {
        let sz = Px16::from_px_u32(30 + idx as u32);
        tree.set_measured(idx, sz);
        reference[idx] = (true, sz);
    }

    tree.prepend(7);
    reference.splice(0..0, std::iter::repeat_n((false, est), 7));

    tree.insert_at(64, 13);
    reference.splice(64..64, std::iter::repeat_n((false, est), 13));

    tree.remove_at(60, 11);
    reference.drain(60..71);

    tree.append(5);
    reference.extend(std::iter::repeat_n((false, est), 5));

    tree.truncate(120);
    reference.truncate(120);

    assert_eq!(tree.len(), reference.len());
    let mut acc = 0u64;
    for (i, &(m, sz)) in reference.iter().enumerate() {
        assert_eq!(tree.is_measured(i), m, "measured mismatch at {i}");
        assert_eq!(tree.size_of(i, est), sz, "size mismatch at {i}");
        assert_eq!(tree.offset_of(i, est).raw(), acc, "offset mismatch at {i}");
        acc += u64::from(sz.raw());
    }
    assert_eq!(tree.total_extent(est).raw(), acc);
}

#[test]
fn estimator_lru_signature_invalidation_and_multi_type_averages() {
    let mut win = AverageWindow::new(Px16::from_px_u32(50), 4);
    assert_eq!(win.average(), Px16::from_px_u32(50));
    win.push(Px16::from_px_u32(40));
    win.push(Px16::from_px_u32(60));
    assert_eq!(win.average(), Px16::from_px_u32(50));
    for _ in 0..4 {
        win.push(Px16::from_px_u32(100));
    }
    assert_eq!(win.average(), Px16::from_px_u32(100));

    let mut multi = MultiTypeAverageWindow::with_default_window(Px16::from_px_u32(48));
    let header_ty = ItemType::new(1);
    multi.set_type_fallback(header_ty, Px16::from_px_u32(32));
    assert_eq!(multi.estimate_for(header_ty), Px16::from_px_u32(32));
    multi.record(ItemType::DEFAULT, Px16::from_px_u32(80));
    assert_eq!(multi.default_estimate(), Px16::from_px_u32(80));
    assert_eq!(multi.estimate_for(header_ty), Px16::from_px_u32(32));
    multi.record(header_ty, Px16::from_px_u32(28));
    assert_eq!(multi.estimate_for(header_ty), Px16::from_px_u32(28));

    // LRU capacity = 2 & LayoutSignature invalidation.
    let sig_a = LayoutSignature::compute(Px16::from_px_u32(360), 100, 1, Px16::ZERO, 0);
    let sig_b = LayoutSignature::compute(Px16::from_px_u32(720), 100, 1, Px16::ZERO, 0);
    assert_ne!(sig_a, sig_b);

    let mut cache = MeasuredSizeCache::new(2);
    let k1 = ItemKey::from_str_hash("msg-1");
    let k2 = ItemKey::from_str_hash("msg-2");
    let k3 = ItemKey::from_str_hash("msg-3");
    cache.insert(k1, Px16::from_px_u32(44), sig_a);
    cache.insert(k2, Px16::from_px_u32(88), sig_a);
    // Touch k1 so k2 is LRU.
    assert_eq!(cache.get(k1, sig_a), Some(Px16::from_px_u32(44)));
    cache.insert(k3, Px16::from_px_u32(66), sig_a);
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.get(k2, sig_a), None);
    // Stale signature auto-discards k1.
    assert_eq!(cache.get(k1, sig_b), None);
    assert_eq!(cache.len(), 1);
}

#[test]
fn size_model_loading_placeholder_never_poisons_average_or_cache() {
    let mut model = SizeModel::new(10, Px16::from_px_u32(50));
    let k0 = ItemKey::from_u64(0);
    let k1 = ItemKey::from_u64(1);

    model.record_measurement(0, k0, ItemType::DEFAULT, Px16::from_px_u32(80), ItemLoadState::Ready);
    assert_eq!(model.default_estimate(), Px16::from_px_u32(80));
    assert_eq!(model.measured_count(), 1);

    // Loading skeleton at 20px must NOT poison the running average or cache.
    let loading = model.record_measurement(
        1,
        k1,
        ItemType::DEFAULT,
        Px16::from_px_u32(20),
        ItemLoadState::Loading,
    );
    assert!(loading.changed);
    assert_eq!(model.default_estimate(), Px16::from_px_u32(80));
    assert!(!model.is_measured(1));
    assert_eq!(model.load_state(1), ItemLoadState::Loading);
    assert_eq!(model.cache().peek(k1, model.layout_signature()), None);

    // Re-measuring Ready item 0 within 0.5px hysteresis is suppressed.
    let jitter = model.record_measurement(
        0,
        k0,
        ItemType::DEFAULT,
        Px16::from_f32(80.5),
        ItemLoadState::Ready,
    );
    assert!(!jitter.changed);
    assert_eq!(jitter.delta_px16, 0);
}

#[test]
fn linear_layout_conservation_rtl_and_positioning_modes() {
    let mut sizes = SizeModel::new(50, Px16::from_px_u32(100));
    sizes.record_measurement(
        2,
        ItemKey::from_u64(2),
        ItemType::DEFAULT,
        Px16::from_px_u32(150),
        ItemLoadState::Ready,
    );

    let cfg = LinearLayoutConfig {
        axis: Axis::Horizontal,
        direction: Direction::Rtl,
        positioning: PositioningMode::PositionedCanvas,
        gap_px16: Px16::from_px_u32(10),
        padding_start_px16: Px16::from_px_u32(20),
        padding_end_px16: Px16::from_px_u32(30),
    };
    let layout = LinearLayout::new(cfg);
    let catalog = IndexCatalog::new(50);
    let vp = ViewportGeometry::new(
        Px16Sum::from_px_u64(200),
        Px16::from_px_u32(300),
        Px16::from_px_u32(200),
        Px16::from_px_u32(50),
        Px16::from_px_u32(50),
    );
    let mut out = Vec::new();
    let win = layout.compute_visible(&sizes, &catalog, &vp, &mut out);
    assert!(win.is_conserved());
    assert_eq!(win.positioning, PositioningMode::PositionedCanvas);
    assert!(!out.is_empty());

    // RTL visual mirror places index 0 near the right edge (`total - offset - size`).
    let first = layout
        .item_frame(0, &sizes, &catalog, Px16::from_px_u32(200))
        .expect("item 0 exists");
    let vis_x = first.visual_main_offset(win.total_extent_px16, Axis::Horizontal, Direction::Rtl);
    assert_eq!(
        vis_x,
        win.total_extent_px16
            .saturating_sub(Px16Sum::from_px_u64(20))
            .saturating_sub_px16(first.main_size_px16)
    );

    // RTL horizontal keyboard navigation: Left advances index, Right moves back.
    assert_eq!(layout.navigate(5, NavDirection::Left, &sizes, Px16::from_px_u32(300)), Some(6));
    assert_eq!(layout.navigate(5, NavDirection::Right, &sizes, Px16::from_px_u32(300)), Some(4));
    assert_eq!(layout.navigate(5, NavDirection::Up, &sizes, Px16::from_px_u32(300)), None);
    assert_eq!(layout.navigate(5, NavDirection::Home, &sizes, Px16::from_px_u32(300)), Some(0));
    assert_eq!(layout.navigate(5, NavDirection::End, &sizes, Px16::from_px_u32(300)), Some(49));
}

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
    // Re-capture anchor at current scroll 500px before prepend.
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

    // VelocityTracker directional overscan and lazy prefetch bias.
    let mut vel = VelocityTracker::new();
    vel.record(Px16Sum::from_px_u64(1000), 0);
    vel.record(Px16Sum::from_px_u64(1500), 100);
    assert_eq!(vel.direction(), TravelDirection::Forward);
    let (ov_before, ov_after) = vel.overscan_px16(&OverscanConfig::default());
    assert!(ov_after > ov_before);
    let pf = vel.prefetch_range(20, 30, 1000, &PrefetchConfig::default());
    assert!(pf.end - 30 > 20 - pf.start);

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
fn render_stack_two_pass_preservation_typed_isolation_and_keyed_mode() {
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
    }));
    let frame1 = [mk(0, 0), mk(1, 0), mk(2, 1)];
    let s1 = stack.sync(&frame1).to_vec();
    assert_eq!(s1.len(), 3);
    let slot_of_1 = s1[1].slot_id;
    let slot_of_0 = s1[0].slot_id;

    // Frame 2: item 0 (type 0) departs, item 1 (type 0) stays, item 3 (type 0) enters, item 4 (type 2) enters.
    let frame2 = [mk(1, 0), mk(2, 1), mk(3, 0), mk(4, 2)];
    let s2 = stack.sync(&frame2).to_vec();
    // Item 1 preserved its exact SlotId with epoch 0!
    assert_eq!(s2[0].slot_id, slot_of_1);
    assert_eq!(s2[0].recycle_epoch, 0);
    assert!(!s2[0].reused);
    // Item 3 (type 0) reused departed item 0's slot with epoch 1!
    assert_eq!(s2[2].slot_id, slot_of_0);
    assert_eq!(s2[2].recycle_epoch, 1);
    assert!(s2[2].reused);
    // Item 4 (type 2) never steals a mismatched type's slot.
    assert!(!s2[3].reused);
    assert_eq!(s2[3].recycle_epoch, 0);

    // Keyed mode (opt-out) never recycles.
    let mut keyed = RenderStack::new(RecycleMode::Keyed);
    let k1 = keyed.sync(&[mk(0, 0)]).to_vec();
    let k2 = keyed.sync(&[mk(1, 0)]).to_vec();
    assert_ne!(k1[0].slot_id, k2[0].slot_id);
    assert!(!k2[0].reused);
    assert_eq!(keyed.pooled_count(), 0);
}

#[test]
fn sticky_headers_push_and_stack_modes() {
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
}
