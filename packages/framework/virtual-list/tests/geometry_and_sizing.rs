//! Geometry, Fenwick sizing, estimator, `SizeModel`, and `LinearLayout` edge-case tests.

use nativeview_virtual_list::{
    AverageWindow, Axis, InlineDirection, FenwickSizeTree, HYSTERESIS_PX16, IndexCatalog, ItemKey,
    ItemLoadState, ItemType, LayoutSignature, LinearLayout, LinearLayoutConfig, MIN_ITEM_PX16,
    MeasuredSizeCache, MultiTypeAverageWindow, NavDirection, PositioningMode, Px16, Px16Sum,
    SizeModel, ViewportGeometry, VirtualLayout,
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
fn fenwick_lower_bound_with_gap_exact_end_boundary() {
    let est = Px16::from_px_u32(100);
    let gap = Px16::from_px_u32(20);
    let tree = FenwickSizeTree::new(2);
    // Item 0: [0, 100), gap: [100, 120), Item 1: [120, 220). Total = 220 (no trailing gap).
    assert_eq!(
        tree.lower_bound_with_gap(Px16Sum::from_px_u64(0), est, gap),
        (0, Px16Sum::ZERO)
    );
    assert_eq!(
        tree.lower_bound_with_gap(Px16Sum::from_px_u64(99), est, gap),
        (0, Px16Sum::ZERO)
    );
    assert_eq!(
        tree.lower_bound_with_gap(Px16Sum::from_px_u64(119), est, gap),
        (0, Px16Sum::ZERO)
    );
    assert_eq!(
        tree.lower_bound_with_gap(Px16Sum::from_px_u64(120), est, gap),
        (1, Px16Sum::from_px_u64(120))
    );
    assert_eq!(
        tree.lower_bound_with_gap(Px16Sum::from_px_u64(219), est, gap),
        (1, Px16Sum::from_px_u64(120))
    );
    // Exact total and targets inside [total, total + gap) MUST return (len, total).
    assert_eq!(
        tree.lower_bound_with_gap(Px16Sum::from_px_u64(220), est, gap),
        (2, Px16Sum::from_px_u64(220))
    );
    assert_eq!(
        tree.lower_bound_with_gap(Px16Sum::from_px_u64(230), est, gap),
        (2, Px16Sum::from_px_u64(220))
    );
    assert_eq!(
        tree.lower_bound_with_gap(Px16Sum::from_px_u64(500), est, gap),
        (2, Px16Sum::from_px_u64(220))
    );

    // Single item with gap: total = 100 (0 gaps).
    let single = FenwickSizeTree::new(1);
    assert_eq!(
        single.lower_bound_with_gap(Px16Sum::from_px_u64(100), est, gap),
        (1, Px16Sum::from_px_u64(100))
    );
    assert_eq!(
        single.lower_bound_with_gap(Px16Sum::from_px_u64(110), est, gap),
        (1, Px16Sum::from_px_u64(100))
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
        direction: InlineDirection::Rtl,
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
    let vis_x = first.visual_main_offset(win.total_extent_px16, Axis::Horizontal, InlineDirection::Rtl);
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
