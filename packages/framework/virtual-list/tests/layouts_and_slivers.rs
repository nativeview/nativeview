//! Unit tests for `GridLayout` and `MasonryLayout`.

use nativeview_virtual_list::{
    Axis, InlineDirection, GridColumns, GridLayout, GridLayoutConfig, IndexCatalog, ItemKey,
    ItemLoadState, ItemSpanProvider, ItemType, LinearLayout, LinearLayoutConfig, MasonryLayout, MasonryLayoutConfig,
    MasonryPlacement, NavDirection, PositioningMode, Px16, Px16Sum, ScrollAlign, SizeModel, ViewportGeometry,
    VirtualLayout,
};

struct PatternSpans;
impl ItemSpanProvider for PatternSpans {
    fn col_span(&self, index: usize, columns: usize) -> usize {
        match index % 6 {
            0 => columns,
            3 => 2,
            _ => 1,
        }
    }
}

#[test]
fn grid_columns_autofit_and_fixed() {
    assert_eq!(
        GridColumns::Fixed(0).columns_for_width(Px16::from_px_u32(800), Px16::ZERO),
        1
    );
    assert_eq!(
        GridColumns::Fixed(4).columns_for_width(Px16::from_px_u32(200), Px16::ZERO),
        4
    );

    let auto = GridColumns::AutoFit {
        min_item_width_px: 200.0,
        max_columns: Some(5),
    };
    assert_eq!(
        auto.columns_for_width(Px16::from_px_u32(400), Px16::from_px_u32(10)),
        1
    );
    assert_eq!(
        auto.columns_for_width(Px16::from_px_u32(410), Px16::from_px_u32(10)),
        2
    );
    assert_eq!(
        auto.columns_for_width(Px16::from_px_u32(620), Px16::from_px_u32(10)),
        3
    );
    assert_eq!(
        auto.columns_for_width(Px16::from_px_u32(2000), Px16::from_px_u32(10)),
        5
    );
    assert_eq!(
        GridColumns::AutoFit {
            min_item_width_px: f32::NAN,
            max_columns: None,
        }
        .columns_for_width(Px16::from_px_u32(800), Px16::ZERO),
        1
    );
}

#[test]
fn grid_spans_variable_row_heights_ragged_tail_and_rtl() {
    let mut sizes = SizeModel::new(10, Px16::from_px_u32(40));
    let mut grid = GridLayout::synced(
        GridLayoutConfig {
            axis: Axis::Vertical,
            direction: InlineDirection::Ltr,
            columns: GridColumns::Fixed(3),
            main_gap_px16: Px16::from_px_u32(10),
            cross_gap_px16: Px16::from_px_u32(10),
            padding_start_px16: Px16::from_px_u32(16),
            padding_end_px16: Px16::from_px_u32(24),
            ..GridLayoutConfig::default()
        },
        &sizes,
        Px16::from_px_u32(320),
    );
    grid.set_spans_from_provider(&PatternSpans, &sizes);

    assert_eq!(grid.item_cell(0, 10), Some((0, 0, 3)));
    assert_eq!(grid.item_cell(1, 10), Some((1, 0, 1)));
    assert_eq!(grid.item_cell(2, 10), Some((1, 1, 1)));
    assert_eq!(grid.item_cell(3, 10), Some((2, 0, 2)));
    assert_eq!(grid.item_cell(4, 10), Some((2, 2, 1)));
    assert_eq!(grid.item_cell(6, 10), Some((4, 0, 3)));
    assert_eq!(grid.item_cell(9, 10), Some((6, 0, 2)));
    assert_eq!(grid.row_count(), 7);

    // Variable auto-measured row height: row 2 contains items 3 and 4.
    sizes.record_measurement(
        3,
        ItemKey::from_u64(3),
        ItemType::DEFAULT,
        Px16::from_px_u32(90),
        ItemLoadState::Ready,
    );
    grid.on_item_measured(3, &sizes);
    sizes.record_measurement(
        4,
        ItemKey::from_u64(4),
        ItemType::DEFAULT,
        Px16::from_px_u32(60),
        ItemLoadState::Ready,
    );
    grid.on_item_measured(4, &sizes);
    assert_eq!(grid.row_height(2, &sizes), Px16::from_px_u32(90));

    let catalog = IndexCatalog::new(10);
    let mut out = Vec::new();
    // Measuring items 3 (90px) and 4 (60px) updates default estimate to 75px, so row 6 starts past 500px.
    let vp_clipped = ViewportGeometry::new(
        Px16Sum::ZERO,
        Px16::from_px_u32(500),
        Px16::from_px_u32(320),
        Px16::ZERO,
        Px16::ZERO,
    );
    let win_clipped = grid.compute_visible(&sizes, &catalog, &vp_clipped, &mut out);
    assert!(win_clipped.is_conserved());
    assert_eq!(out.len(), 9);

    let vp = ViewportGeometry::new(
        Px16Sum::ZERO,
        Px16::from_px_u32(800),
        Px16::from_px_u32(320),
        Px16::ZERO,
        Px16::ZERO,
    );
    let win = grid.compute_visible(&sizes, &catalog, &vp, &mut out);
    assert!(win.is_conserved());
    assert_eq!(out.len(), 10);
    assert_eq!(out[0].cross_offset_px16, Px16::ZERO);
    assert_eq!(out[0].cross_size_px16, Px16::from_px_u32(320));
    assert_eq!(out[3].cross_offset_px16, Px16::ZERO);
    assert_eq!(out[3].cross_size_px16, Px16::from_px_u32(210));
    assert_eq!(out[3].main_size_px16, Px16::from_px_u32(90));
    assert_eq!(out[4].main_size_px16, Px16::from_px_u32(90));
    assert_eq!(out[4].cross_offset_px16, Px16::from_px_u32(220));

    // RTL cross-axis mirroring & navigation.
    let mut rtl_cfg = grid.config();
    rtl_cfg.direction = InlineDirection::Rtl;
    grid.set_config(rtl_cfg, &sizes);
    let f3 = grid
        .item_frame(3, &sizes, &catalog, Px16::from_px_u32(320))
        .expect("item 3");
    assert_eq!(f3.cross_offset_px16, Px16::from_px_u32(110));
    assert_eq!(f3.cross_size_px16, Px16::from_px_u32(210));
    assert_eq!(
        grid.navigate(4, NavDirection::Right, &sizes, Px16::from_px_u32(500)),
        Some(3)
    );
    assert_eq!(
        grid.navigate(3, NavDirection::Left, &sizes, Px16::from_px_u32(500)),
        Some(4)
    );
}

#[test]
fn grid_horizontal_autofit_resize_anchor_and_navigation() {
    let sizes = SizeModel::new(11, Px16::from_px_u32(100));
    let mut grid = GridLayout::synced(
        GridLayoutConfig {
            axis: Axis::Horizontal,
            direction: InlineDirection::Ltr,
            columns: GridColumns::AutoFit {
                min_item_width_px: 100.0,
                max_columns: Some(4),
            },
            main_gap_px16: Px16::from_px_u32(8),
            cross_gap_px16: Px16::from_px_u32(8),
            ..GridLayoutConfig::default()
        },
        &sizes,
        Px16::from_px_u32(320),
    );
    assert_eq!(grid.active_columns(), 3);
    assert_eq!(grid.row_count(), 4);

    assert_eq!(
        grid.navigate(0, NavDirection::Down, &sizes, Px16::from_px_u32(300)),
        Some(1)
    );
    assert_eq!(
        grid.navigate(2, NavDirection::Right, &sizes, Px16::from_px_u32(300)),
        Some(5)
    );
    assert_eq!(
        grid.navigate(8, NavDirection::Right, &sizes, Px16::from_px_u32(300)),
        Some(10)
    );
    assert_eq!(
        grid.navigate(5, NavDirection::Home, &sizes, Px16::from_px_u32(300)),
        Some(0)
    );
    assert_eq!(
        grid.navigate(5, NavDirection::End, &sizes, Px16::from_px_u32(300)),
        Some(10)
    );

    let new_scroll = grid
        .resize_cross_axis(
            Px16::from_px_u32(210),
            &sizes,
            6,
            Px16::from_px_u32(10).raw() as i64,
            Px16::from_px_u32(300),
        )
        .expect("column count changed");
    assert_eq!(grid.active_columns(), 2);
    let expected_row3 = grid.row_offset(3, &sizes);
    assert_eq!(
        new_scroll,
        expected_row3.saturating_sub_px16(Px16::from_px_u32(10))
    );
}

#[test]
fn masonry_shortest_vs_sequential_spans_incremental_and_prepend_stability() {
    let mut sizes = SizeModel::new(12, Px16::from_px_u32(50));
    let heights = [100u32, 40, 40, 80, 60, 120, 50, 70, 90, 30, 110, 45];
    for (i, &h) in heights.iter().enumerate() {
        sizes.record_measurement(
            i,
            ItemKey::from_u64(i as u64),
            ItemType::DEFAULT,
            Px16::from_px_u32(h),
            ItemLoadState::Ready,
        );
    }

    let cfg = MasonryLayoutConfig {
        columns: GridColumns::Fixed(3),
        placement: MasonryPlacement::ShortestColumn,
        main_gap_px16: Px16::from_px_u32(10),
        cross_gap_px16: Px16::from_px_u32(10),
        padding_start_px16: Px16::from_px_u32(12),
        padding_end_px16: Px16::from_px_u32(20),
        ..MasonryLayoutConfig::default()
    };
    let mut masonry = MasonryLayout::synced(cfg, &sizes, Px16::from_px_u32(320));
    assert_eq!(masonry.positioning(), PositioningMode::PositionedCanvas);

    assert_eq!(masonry.item_rect(0).expect("r0").col_start, 0);
    assert_eq!(masonry.item_rect(1).expect("r1").col_start, 1);
    assert_eq!(masonry.item_rect(2).expect("r2").col_start, 2);
    assert_eq!(masonry.item_rect(3).expect("r3").col_start, 1);
    assert_eq!(
        masonry.item_rect(3).expect("r3").main_offset_px16,
        Px16Sum::from_px_u64(62)
    );

    let seq = MasonryLayout::synced(
        MasonryLayoutConfig {
            placement: MasonryPlacement::Sequential,
            ..cfg
        },
        &sizes,
        Px16::from_px_u32(320),
    );
    assert_eq!(seq.item_rect(3).expect("seq r3").col_start, 0);

    // Multi-column span banner at index 4 (full-width span = 3).
    masonry.set_item_span(4, 3, &sizes);
    let r4 = masonry.item_rect(4).expect("r4");
    assert_eq!(r4.col_start, 0);
    assert_eq!(r4.col_span, 3);
    assert_eq!(r4.main_offset_px16, Px16Sum::from_px_u64(152));
    assert_eq!(
        masonry.item_rect(5).expect("r5").main_offset_px16,
        Px16Sum::from_px_u64(222)
    );

    // 2D spatial keyboard navigation across banner and columns.
    assert_eq!(
        masonry.navigate(5, NavDirection::Up, &sizes, Px16::from_px_u32(400)),
        Some(4)
    );
    assert_eq!(
        masonry.navigate(0, NavDirection::Right, &sizes, Px16::from_px_u32(400)),
        Some(1)
    );

    // Incremental dirty recompute (chunked) matches full rebuild identically.
    sizes.record_measurement(
        1,
        ItemKey::from_u64(1),
        ItemType::DEFAULT,
        Px16::from_px_u32(150),
        ItemLoadState::Ready,
    );
    assert!(!masonry.on_item_measured_chunked(1, &sizes, 4));
    assert!(masonry.is_dirty());
    while !masonry.recompute_chunk(&sizes, 4) {}
    assert!(!masonry.is_dirty());

    let mut fresh = MasonryLayout::synced(cfg, &sizes, Px16::from_px_u32(320));
    fresh.set_item_span(4, 3, &sizes);
    assert_eq!(masonry.total_extent(&sizes), fresh.total_extent(&sizes));
    for i in 0..12 {
        assert_eq!(masonry.item_rect(i), fresh.item_rect(i), "mismatch at {i}");
    }

    // Column-preserving prepend keeps existing items in their exact column assignments.
    let cols_before: Vec<u16> = (0..12)
        .map(|i| masonry.item_rect(i).expect("before").col_start)
        .collect();
    sizes.prepend(3);
    masonry.prepend_preserving_columns(3, &sizes);
    for (old_i, &old_col) in cols_before.iter().enumerate() {
        assert_eq!(
            masonry.item_rect(old_i + 3).expect("after").col_start,
            old_col,
            "item {old_i} jumped column on prepend"
        );
    }
}

#[test]
fn masonry_100k_slicing_matches_brute_force_oracle() {
    const N: usize = 100_000;
    let mut sizes = SizeModel::new(N, Px16::from_px_u32(60));
    for i in 0..N {
        let h = 30 + ((i * 37 + 13) % 140) as u32;
        sizes.record_measurement(
            i,
            ItemKey::from_u64(i as u64),
            ItemType::DEFAULT,
            Px16::from_px_u32(h),
            ItemLoadState::Ready,
        );
    }
    let mut masonry = MasonryLayout::synced(
        MasonryLayoutConfig {
            columns: GridColumns::Fixed(4),
            placement: MasonryPlacement::ShortestColumn,
            main_gap_px16: Px16::from_px_u32(8),
            cross_gap_px16: Px16::from_px_u32(8),
            ..MasonryLayoutConfig::default()
        },
        &sizes,
        Px16::from_px_u32(800),
    );
    struct PeriodicSpans;
    impl ItemSpanProvider for PeriodicSpans {
        fn col_span(&self, index: usize, columns: usize) -> usize {
            if index.is_multiple_of(500) {
                columns
            } else if index.is_multiple_of(173) {
                2
            } else {
                1
            }
        }
    }
    masonry.set_spans_from_provider(&PeriodicSpans, &sizes);

    let catalog = IndexCatalog::new(N);
    let total = masonry.total_extent(&sizes);
    let mut out = Vec::with_capacity(256);

    for &scroll_px in &[
        0u64,
        15_000,
        500_000,
        total.to_f64() as u64 / 2,
        (total.to_f64() as u64).saturating_sub(900),
    ] {
        let vp = ViewportGeometry::new(
            Px16Sum::from_px_u64(scroll_px),
            Px16::from_px_u32(900),
            Px16::from_px_u32(800),
            Px16::from_px_u32(150),
            Px16::from_px_u32(150),
        );
        let win = masonry.compute_visible(&sizes, &catalog, &vp, &mut out);
        assert!(win.is_conserved());

        let r_start = vp
            .scroll_offset_px16
            .saturating_sub_px16(vp.overscan_before_px16);
        let r_end = vp
            .scroll_offset_px16
            .saturating_add_px16(vp.viewport_main_px16)
            .saturating_add_px16(vp.overscan_after_px16);

        let expected: Vec<usize> = (0..N)
            .filter(|&i| {
                let rect = masonry.item_rect(i).expect("rect");
                rect.main_end_px16() > r_start && rect.main_offset_px16 < r_end
            })
            .collect();
        let actual: Vec<usize> = out.iter().map(|p| p.index).collect();
        assert_eq!(actual, expected, "oracle mismatch at scroll_px={scroll_px}");
    }
}

/// Whoever goes to the end of a list sees that it ends there, with the room that it has when nobody has scrolled.
#[test]
fn the_first_and_the_last_item_come_with_the_room_beside_them() {
    use ScrollAlign::{Center, End, Nearest, Start};
    let px = Px16::from_px_u32;
    let list = |count: usize| {
        let config = LinearLayoutConfig {
            gap_px16: px(10),
            padding_start_px16: px(16),
            padding_end_px16: px(24),
            ..LinearLayoutConfig::default()
        };
        (LinearLayout::new(config), SizeModel::new(count, px(50)))
    };
    // They are from 16 to 66, 76 to 126, 136 to 186, 196 to 246 and 256 to 306, and it ends at 330.
    let go = |count: usize, viewport: u32, current: u64, index: usize, align: ScrollAlign| {
        let (layout, sizes) = list(count);
        let target = layout.scroll_target_for_index(index, align, &sizes, px(viewport), Px16Sum::from_px_u64(current));
        target.expect("an item").to_f32()
    };
    for (index, current, align, target) in [
        (0, 100, Start, 0.0),
        (1, 0, Start, 76.0),
        (4, 0, End, 210.0),
        (3, 0, End, 126.0),
        (4, 0, Start, 210.0),
        (0, 100, End, 0.0),
        (0, 210, Center, 0.0),
        (2, 0, Center, 101.0),
        (4, 0, Center, 210.0),
        // It is on the screen, and what is beside it is not.
        (0, 16, Nearest, 0.0),
        (4, 186, Nearest, 210.0),
        (2, 100, Nearest, 100.0),
        (1, 100, Nearest, 76.0),
    ] {
        assert_eq!(go(5, 120, current, index, align), target, "{index} {current} {align:?}");
    }
    // The item comes first where there is no space for both, and one that is larger than the window begins at its edge.
    assert_eq!((go(5, 60, 0, 4, End), go(5, 60, 100, 0, Start)), (256.0, 6.0));
    assert_eq!((go(5, 40, 0, 4, End), go(5, 40, 100, 0, Start)), (266.0, 16.0));
    assert_eq!((go(1, 80, 10, 0, Nearest), go(1, 60, 30, 0, Nearest), go(1, 200, 0, 0, End)), (0.0, 6.0, 0.0));
    // Who asks twice stays there.
    for (count, viewport, current, index) in
        (1..4).flat_map(|n| (1..260).step_by(7).flat_map(move |v| (0..200).step_by(13).flat_map(move |c| (0..n).map(move |i| (n, v, c, i)))))
    {
        let (layout, sizes) = list(count);
        let go = |from| layout.scroll_target_for_index(index, Nearest, &sizes, px(viewport), from).expect("an item");
        let there = go(Px16Sum::from_px_u64(current));
        assert_eq!(go(there), there, "{count} {viewport} {current} {index}");
    }

    let grid = GridLayout::new(GridLayoutConfig {
        columns: GridColumns::Fixed(2),
        padding_start_px16: px(16),
        padding_end_px16: px(24),
        ..GridLayoutConfig::default()
    });
    let sizes = SizeModel::new(6, px(50));
    let go = |index, align| grid.scroll_target_for_index(index, align, &sizes, px(120), Px16Sum::from_px_u64(30)).map(Px16Sum::to_f32);
    assert_eq!([(1, Start), (1, Nearest), (4, End), (2, Start)].map(|(at, align)| go(at, align)), [0.0, 0.0, 70.0, 66.0].map(Some));
}
