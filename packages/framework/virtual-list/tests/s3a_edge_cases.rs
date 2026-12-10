//! Adversarial edge-case and regression tests for Slice S3a (`GridLayout`, `MasonryLayout`,
//! `Grid2DLayout`, and `SliverCoordinator`).

use std::collections::HashSet;

use nativeview_virtual_list::{
    Axis, CellCoord, CellPin, DefaultSliverCatalogs, InlineDirection, Grid2DConfig, Grid2DLayout,
    GridColumns, GridLayout, GridLayoutConfig, IndexCatalog, ItemKey, ItemLoadState, ItemType,
    LinearLayout, LinearLayoutConfig, MasonryLayout, MasonryLayoutConfig, MasonryPlacement,
    NavDirection, PlacedCell, Px16, Px16Sum, ScrollAlign, SizeModel, SliverCoordinator,
    SliverCoordinatorConfig, SliverKind, SliverSliceBuffers, StickyMode, Viewport2D,
    ViewportGeometry, VirtualLayout,
};

fn measure(sizes: &mut SizeModel, idx: usize, px: u32) {
    sizes.record_measurement(
        idx,
        ItemKey::from_u64(idx as u64),
        ItemType::DEFAULT,
        Px16::from_px_u32(px),
        ItemLoadState::Ready,
    );
}

#[test]
fn grid_row_shrink_and_default_estimate_tracking() {
    let mut sizes = SizeModel::new(9, Px16::from_px_u32(50));
    let mut grid = GridLayout::synced(
        GridLayoutConfig {
            columns: GridColumns::Fixed(3),
            ..GridLayoutConfig::default()
        },
        &sizes,
        Px16::from_px_u32(600),
    );

    for (i, h) in [(0usize, 40u32), (1, 100), (2, 70)] {
        measure(&mut sizes, i, h);
        grid.on_item_measured(i, &sizes);
    }
    assert_eq!(grid.row_height(0, &sizes), Px16::from_px_u32(100));

    // Shrinking tallest item 1 from 100 -> 50 shrinks row 0 to second-tallest (70).
    measure(&mut sizes, 1, 50);
    grid.on_item_measured(1, &sizes);
    assert_eq!(grid.row_height(0, &sizes), Px16::from_px_u32(70));

    // Row 1 has item 3 measured smaller than default estimate and items 4..6 unmeasured.
    measure(&mut sizes, 3, 20);
    grid.on_item_measured(3, &sizes);
    let def_after_small = sizes.default_estimate();
    assert_eq!(grid.row_height(1, &sizes), def_after_small);

    // Measuring tall items in row 2 raises default_estimate; row 1 tracks it automatically.
    for i in 6..9 {
        measure(&mut sizes, i, 200);
        grid.on_item_measured(i, &sizes);
    }
    let def_raised = sizes.default_estimate();
    assert!(def_raised > def_after_small);
    assert_eq!(grid.row_height(1, &sizes), def_raised);
}

#[test]
fn grid_hostile_inputs_spans_rtl_padding_and_paging() {
    for spec in [
        GridColumns::Fixed(0),
        GridColumns::Fixed(usize::MAX),
        GridColumns::AutoFit { min_item_width_px: f32::NAN, max_columns: None },
        GridColumns::AutoFit { min_item_width_px: f32::INFINITY, max_columns: None },
        GridColumns::AutoFit { min_item_width_px: f32::NEG_INFINITY, max_columns: None },
        GridColumns::AutoFit { min_item_width_px: -10.0, max_columns: Some(0) },
        GridColumns::AutoFit { min_item_width_px: f32::MIN_POSITIVE, max_columns: None },
    ] {
        let cols = spec.columns_for_width(Px16::from_px_u32(1000), Px16::ZERO);
        assert!((1..=(u16::MAX as usize - 1)).contains(&cols));
    }

    let vp = ViewportGeometry::new(
        Px16Sum::ZERO,
        Px16::from_px_u32(400),
        Px16::from_px_u32(400),
        Px16::ZERO,
        Px16::ZERO,
    );
    let mut out = Vec::new();
    let empty_sizes = SizeModel::new(0, Px16::from_px_u32(40));
    let empty_grid =
        GridLayout::synced(GridLayoutConfig::default(), &empty_sizes, Px16::from_px_u32(400));
    let w0 = empty_grid.compute_visible(&empty_sizes, &IndexCatalog::new(0), &vp, &mut out);
    assert!(w0.is_conserved() && out.is_empty());
    assert_eq!(empty_grid.navigate(0, NavDirection::Down, &empty_sizes, Px16::from_px_u32(400)), None);

    // Empty catalog with non-empty sizes still conserves window spacers.
    let mut sizes = SizeModel::new(6, Px16::from_px_u32(40));
    let mut grid = GridLayout::synced(
        GridLayoutConfig {
            columns: GridColumns::Fixed(3),
            direction: InlineDirection::Rtl,
            cross_gap_px16: Px16::from_px_u32(10),
            cross_padding_start_px16: Px16::from_px_u32(12),
            cross_padding_end_px16: Px16::from_px_u32(28),
            padding_start_px16: Px16::from_px_u32(8),
            padding_end_px16: Px16::from_px_u32(16),
            ..GridLayoutConfig::default()
        },
        &sizes,
        Px16::from_px_u32(360),
    );
    let w_empty_cat = grid.compute_visible(&sizes, &IndexCatalog::new(0), &vp, &mut out);
    assert!(w_empty_cat.is_conserved() && out.is_empty());

    // Span wrapping + span > columns clamping + RTL asymmetric cross padding mirroring.
    // avail = 360 - 12 - 28 = 320, 3 cols, gap 10 => col_w = 100.
    grid.set_item_span(1, 10, &sizes);
    grid.set_item_span(2, 2, &sizes);
    grid.set_item_span(3, 2, &sizes);
    assert_eq!(grid.item_cell(0, 6), Some((0, 0, 1)));
    assert_eq!(grid.item_cell(1, 6), Some((1, 0, 3)));
    assert_eq!(grid.item_cell(2, 6), Some((2, 0, 2)));
    assert_eq!(grid.item_cell(3, 6), Some((3, 0, 2)));

    let cat = IndexCatalog::new(6);
    // In RTL: logical pad_end (28) sits on the left, pad_start (12) on the right.
    let f0 = grid.item_frame(0, &sizes, &cat, Px16::from_px_u32(360)).expect("f0");
    assert_eq!(f0.cross_offset_px16, Px16::from_px_u32(248));
    assert_eq!(f0.cross_size_px16, Px16::from_px_u32(100));
    let f2 = grid.item_frame(2, &sizes, &cat, Px16::from_px_u32(360)).expect("f2");
    assert_eq!(f2.cross_offset_px16, Px16::from_px_u32(138));
    assert_eq!(f2.cross_size_px16, Px16::from_px_u32(210));

    // Unsynced sizes growth after spans must not panic or break conservation.
    sizes.append(6);
    measure(&mut sizes, 0, 500);
    let w_unsynced = grid.compute_visible(&sizes, &IndexCatalog::new(12), &vp, &mut out);
    assert!(w_unsynced.is_conserved());
    let _ = grid.navigate(10, NavDirection::Up, &sizes, Px16::from_px_u32(200));

    // Variable-height PageUp / PageDown advances even when current row > viewport height.
    grid.sync(&sizes);
    assert_eq!(grid.navigate(0, NavDirection::PageDown, &sizes, Px16::from_px_u32(100)), Some(1));
    let last_idx = sizes.len() - 1;
    let paged_up = grid
        .navigate(last_idx, NavDirection::PageUp, &sizes, Px16::from_px_u32(100))
        .expect("page up");
    assert!(paged_up < last_idx);
}

#[test]
fn masonry_partial_chunked_recompute_consistency_and_dirty_clear() {
    let mut sizes = SizeModel::new(400, Px16::from_px_u32(50));
    for i in 0..400 {
        measure(&mut sizes, i, 40 + ((i * 19) % 80) as u32);
    }
    let mut masonry = MasonryLayout::synced(
        MasonryLayoutConfig {
            columns: GridColumns::Fixed(3),
            main_gap_px16: Px16::from_px_u32(6),
            ..MasonryLayoutConfig::default()
        },
        &sizes,
        Px16::from_px_u32(600),
    );
    masonry.set_item_span(10, 3, &sizes);
    masonry.set_item_span(250, 2, &sizes);

    // Process only 60 items of recompute -> frontier at 60.
    measure(&mut sizes, 5, 140);
    assert!(!masonry.on_item_measured_chunked(5, &sizes, 60));
    assert!(masonry.is_dirty());

    // Viewport past frontier (around item 300) stays populated, conserved, and duplicate-free.
    let target_y = masonry.item_rect(300).expect("r300").main_offset_px16;
    let vp = ViewportGeometry::new(
        target_y,
        Px16::from_px_u32(400),
        Px16::from_px_u32(600),
        Px16::from_px_u32(50),
        Px16::from_px_u32(50),
    );
    let cat = IndexCatalog::new(400);
    let mut out = Vec::new();
    let win = masonry.compute_visible(&sizes, &cat, &vp, &mut out);
    assert!(win.is_conserved());
    assert!(!out.is_empty(), "partial chunked recompute blanked viewport past frontier");
    let unique: HashSet<usize> = out.iter().map(|p| p.index).collect();
    assert_eq!(unique.len(), out.len(), "duplicate items emitted during partial recompute");

    // Mutate item 300 past frontier mid-recompute, then finish -> is_dirty() must clear!
    measure(&mut sizes, 300, 120);
    let _ = masonry.on_item_measured_chunked(300, &sizes, 60);
    while !masonry.recompute_chunk(&sizes, 60) {}
    assert!(!masonry.is_dirty());
    assert_eq!(masonry.dirty_from(), None);

    // Spanned item 250 is emitted exactly once when visible.
    let r250 = masonry.item_rect(250).expect("r250");
    let vp250 = ViewportGeometry::new(
        r250.main_offset_px16,
        Px16::from_px_u32(300),
        Px16::from_px_u32(600),
        Px16::ZERO,
        Px16::ZERO,
    );
    let win250 = masonry.compute_visible(&sizes, &cat, &vp250, &mut out);
    assert!(win250.is_conserved());
    assert_eq!(out.iter().filter(|p| p.index == 250).count(), 1);

    // Growing `sizes` mid-chunk hides unplaced tail from `item_rect` and never panics in `navigate`.
    sizes.append(20);
    assert!(!masonry.on_item_measured_chunked(0, &sizes, 50));
    assert_eq!(masonry.item_rect(415), None);
    let _ = masonry.navigate(415, NavDirection::Right, &sizes, Px16::from_px_u32(400));
    while !masonry.recompute_chunk(&sizes, 100) {}
    assert!(masonry.item_rect(415).is_some());

    // Prepend preserving columns with spans keeps both col_start and col_span.
    let before_10 = masonry.item_rect(10).expect("before 10");
    let before_250 = masonry.item_rect(250).expect("before 250");
    sizes.prepend(4);
    masonry.prepend_preserving_columns(4, &sizes);
    let after_14 = masonry.item_rect(14).expect("after 14");
    let after_254 = masonry.item_rect(254).expect("after 254");
    assert_eq!((after_14.col_start, after_14.col_span), (before_10.col_start, before_10.col_span));
    assert_eq!((after_254.col_start, after_254.col_span), (before_250.col_start, before_250.col_span));
}

#[test]
fn masonry_2d_nav_multi_span_separated_and_sparse_columns() {
    // 0: span 3 (0..50), 1: col 0 (50..80), 2: col 1 (50..300), 3: col 2 (50..300),
    // 4: col 0 (80..120), 5: col 0 (120..160), 6: span 3 (300..350).
    let mut sizes = SizeModel::new(7, Px16::from_px_u32(50));
    for (i, h) in [(0, 50), (1, 30), (2, 250), (3, 250), (4, 40), (5, 40), (6, 50)] {
        measure(&mut sizes, i, h);
    }
    let mut masonry = MasonryLayout::synced(
        MasonryLayoutConfig {
            columns: GridColumns::Fixed(3),
            placement: MasonryPlacement::ShortestColumn,
            ..MasonryLayoutConfig::default()
        },
        &sizes,
        Px16::from_px_u32(600),
    );
    masonry.set_item_span(0, 3, &sizes);
    masonry.set_item_span(6, 3, &sizes);

    assert_eq!(masonry.item_rect(2).expect("r2").col_start, 1);
    assert_eq!(masonry.item_rect(6).expect("r6").col_span, 3);
    // Down/Up from item 2 (col 1) must walk past span=1 items in col 0 to reach banners 6 and 0.
    assert_eq!(masonry.navigate(2, NavDirection::Down, &sizes, Px16::from_px_u32(400)), Some(6));
    assert_eq!(masonry.navigate(2, NavDirection::Up, &sizes, Px16::from_px_u32(400)), Some(0));

    // Sparse columns: col 0..2 spanned by item 0, item 1 in col 2 (col 1's own list is empty).
    let sparse_sizes = SizeModel::new(2, Px16::from_px_u32(60));
    let mut sparse = MasonryLayout::synced(
        MasonryLayoutConfig {
            columns: GridColumns::Fixed(3),
            placement: MasonryPlacement::Sequential,
            ..MasonryLayoutConfig::default()
        },
        &sparse_sizes,
        Px16::from_px_u32(600),
    );
    sparse.set_item_span(0, 2, &sparse_sizes);
    assert_eq!(sparse.navigate(0, NavDirection::Right, &sparse_sizes, Px16::from_px_u32(400)), Some(1));
    assert_eq!(sparse.navigate(1, NavDirection::Left, &sparse_sizes, Px16::from_px_u32(400)), Some(0));
}

#[test]
fn grid2d_frozen_edge_cases_and_tiny_viewport() {
    let mut body: Vec<PlacedCell> = Vec::new();
    let mut frozen: Vec<PlacedCell> = Vec::new();

    // row_count <= frozen_rows && col_count <= frozen_cols -> zero duplicates/overlap.
    let small = Grid2DLayout::new(
        2,
        2,
        Grid2DConfig { frozen_rows: 5, frozen_cols: 4, ..Grid2DConfig::default() },
    );
    let vp_std = Viewport2D::new(
        Px16Sum::ZERO,
        Px16Sum::ZERO,
        Px16::from_px_u32(400),
        Px16::from_px_u32(300),
        2,
        2,
    );
    let win_small = small.compute_visible(&vp_std, &mut body, &mut frozen);
    assert!(win_small.is_conserved() && body.is_empty() && frozen.len() == 4);
    assert!(frozen.iter().all(|c| c.pin == CellPin::FrozenCorner));
    assert_eq!(frozen.iter().map(|c| c.coord).collect::<HashSet<_>>().len(), 4);

    // Viewport smaller than frozen headers -> zero scrollable body cells emitted underneath.
    let grid = Grid2DLayout::new(
        20,
        10,
        Grid2DConfig {
            default_row_height_px16: Px16::from_px_u32(50),
            default_col_width_px16: Px16::from_px_u32(100),
            row_gap_px16: Px16::from_px_u32(4),
            col_gap_px16: Px16::from_px_u32(6),
            padding_top_px16: Px16::from_px_u32(20),
            padding_left_px16: Px16::from_px_u32(10),
            frozen_rows: 2, // 108px
            frozen_cols: 2, // 212px
            ..Grid2DConfig::default()
        },
    );
    let vp_tiny = Viewport2D::new(
        Px16Sum::ZERO,
        Px16Sum::ZERO,
        Px16::from_px_u32(150),
        Px16::from_px_u32(60),
        2,
        2,
    );
    let win_tiny = grid.compute_visible(&vp_tiny, &mut body, &mut frozen);
    assert!(win_tiny.is_conserved() && body.is_empty() && frozen.len() == 4);

    // scroll < padding_top with viewport ending before first scrollable row.
    let vp_pad = Viewport2D::new(
        Px16Sum::ZERO,
        Px16Sum::ZERO,
        Px16::from_px_u32(500),
        Px16::from_px_u32(120),
        0,
        0,
    );
    let win_pad = grid.compute_visible(&vp_pad, &mut body, &mut frozen);
    assert!(win_pad.is_conserved() && body.is_empty());

    // scroll_target_for_cell clears frozen rows & cols.
    let (sx, sy) = grid
        .scroll_target_for_cell(
            5,
            4,
            ScrollAlign::Start,
            ScrollAlign::Start,
            Px16::from_px_u32(600),
            Px16::from_px_u32(400),
            Px16Sum::from_px_u64(500),
            Px16Sum::from_px_u64(500),
        )
        .expect("target");
    let cell = grid.cell_rect(CellCoord::new(5, 4), sx, sy).expect("cell");
    let last_fr = grid.cell_rect(CellCoord::new(1, 4), sx, sy).expect("fr");
    let last_fc = grid.cell_rect(CellCoord::new(5, 1), sx, sy).expect("fc");
    assert!(cell.y_px16 >= last_fr.pinned_y_px16.saturating_add_px16(last_fr.height_px16));
    assert!(cell.x_px16 >= last_fc.pinned_x_px16.saturating_add_px16(last_fc.width_px16));
}

#[test]
fn sliver_sticky_flat_stack_smooth_push_nested_transition_and_horizontal() {
    let vp = |scroll: u64| {
        ViewportGeometry::new(
            Px16Sum::from_px_u64(scroll),
            Px16::from_px_u32(300),
            Px16::from_px_u32(400),
            Px16::ZERO,
            Px16::ZERO,
        )
    };
    let mut bufs = SliverSliceBuffers::with_capacity(8, 16, 4);

    // 1. Flat Stack { max_depth: 2 }: smooth push-out of H0 (300..350) + seamless dock of H2 (350).
    let mut flat = SliverCoordinator::new(SliverCoordinatorConfig {
        sticky_mode: StickyMode::Stack { max_depth: 2 },
        ..SliverCoordinatorConfig::default()
    });
    let h0 = flat.push_sliver(
        ItemKey::from_u64(1),
        SliverKind::StickyHeader {
            extent: Px16::from_px_u32(50),
            mode: StickyMode::Stack { max_depth: 2 },
            level: 0,
        },
    );
    flat.push_sliver(ItemKey::from_u64(2), SliverKind::Box { extent: Px16::from_px_u32(150) });
    let h1 = flat.push_sliver(
        ItemKey::from_u64(3),
        SliverKind::StickyHeader {
            extent: Px16::from_px_u32(50),
            mode: StickyMode::Stack { max_depth: 2 },
            level: 0,
        },
    );
    flat.push_sliver(ItemKey::from_u64(4), SliverKind::Box { extent: Px16::from_px_u32(150) });
    let h2 = flat.push_sliver(
        ItemKey::from_u64(5),
        SliverKind::StickyHeader {
            extent: Px16::from_px_u32(50),
            mode: StickyMode::Stack { max_depth: 2 },
            level: 0,
        },
    );
    flat.push_sliver(ItemKey::from_u64(6), SliverKind::Box { extent: Px16::from_px_u32(300) });

    flat.compute_slice(&vp(325), &DefaultSliverCatalogs, &mut bufs);
    assert_eq!(bufs.sticky_headers.len(), 2);
    assert_eq!((bufs.sticky_headers[0].sliver_index, bufs.sticky_headers[0].pinned_offset_px16), (h0, Px16Sum::from_px_u64(300)));
    assert_eq!((bufs.sticky_headers[1].sliver_index, bufs.sticky_headers[1].pinned_offset_px16), (h1, Px16Sum::from_px_u64(350)));

    flat.compute_slice(&vp(350), &DefaultSliverCatalogs, &mut bufs);
    assert_eq!(bufs.sticky_headers.len(), 2);
    assert_eq!((bufs.sticky_headers[0].sliver_index, bufs.sticky_headers[0].pinned_offset_px16), (h1, Px16Sum::from_px_u64(350)));
    assert_eq!((bufs.sticky_headers[1].sliver_index, bufs.sticky_headers[1].pinned_offset_px16), (h2, Px16Sum::from_px_u64(400)));

    // 2. Nested Stack { max_depth: 2 }: L1b seamlessly docks under L0 at scroll=170 (no gap!).
    let mut nested = SliverCoordinator::new(SliverCoordinatorConfig {
        sticky_mode: StickyMode::Stack { max_depth: 2 },
        ..SliverCoordinatorConfig::default()
    });
    let l0 = nested.push_sliver(
        ItemKey::from_u64(10),
        SliverKind::StickyHeader {
            extent: Px16::from_px_u32(50),
            mode: StickyMode::Stack { max_depth: 2 },
            level: 0,
        },
    );
    nested.push_sliver(
        ItemKey::from_u64(11),
        SliverKind::StickyHeader {
            extent: Px16::from_px_u32(40),
            mode: StickyMode::Stack { max_depth: 2 },
            level: 1,
        },
    );
    nested.push_sliver(ItemKey::from_u64(12), SliverKind::Box { extent: Px16::from_px_u32(110) });
    let l1b = nested.push_sliver(
        ItemKey::from_u64(13),
        SliverKind::StickyHeader {
            extent: Px16::from_px_u32(40),
            mode: StickyMode::Stack { max_depth: 2 },
            level: 1,
        },
    );
    nested.push_sliver(ItemKey::from_u64(14), SliverKind::Box { extent: Px16::from_px_u32(360) });

    nested.compute_slice(&vp(170), &DefaultSliverCatalogs, &mut bufs);
    assert_eq!(bufs.sticky_headers.len(), 2);
    assert_eq!((bufs.sticky_headers[0].sliver_index, bufs.sticky_headers[0].pinned_offset_px16), (l0, Px16Sum::from_px_u64(170)));
    assert_eq!((bufs.sticky_headers[1].sliver_index, bufs.sticky_headers[1].pinned_offset_px16), (l1b, Px16Sum::from_px_u64(220)));

    // 3. Horizontal Push mode with nested L0 + short-span L1 (section == header extent).
    let mut horiz = SliverCoordinator::new(SliverCoordinatorConfig {
        axis: Axis::Horizontal,
        sticky_mode: StickyMode::Push,
        ..SliverCoordinatorConfig::default()
    });
    let hl0 = horiz.push_sliver(
        ItemKey::from_u64(20),
        SliverKind::StickyHeader {
            extent: Px16::from_px_u32(50),
            mode: StickyMode::Push,
            level: 0,
        },
    );
    horiz.push_sliver(ItemKey::from_u64(21), SliverKind::Box { extent: Px16::from_px_u32(50) });
    let hl1 = horiz.push_sliver(
        ItemKey::from_u64(22),
        SliverKind::StickyHeader {
            extent: Px16::from_px_u32(40),
            mode: StickyMode::Push,
            level: 1,
        },
    );
    horiz.set_sticky_section_span(hl1, Some(0));
    horiz.push_sliver(
        ItemKey::from_u64(23),
        SliverKind::Linear {
            layout: LinearLayout::new(LinearLayoutConfig {
                axis: Axis::Horizontal,
                ..LinearLayoutConfig::default()
            }),
            sizes: SizeModel::new(10, Px16::from_px_u32(40)),
        },
    );

    // Approaching hl1 pushes hl0 smoothly in Push mode.
    horiz.compute_slice(&vp(75), &DefaultSliverCatalogs, &mut bufs);
    assert_eq!(bufs.sticky_headers.len(), 1);
    assert_eq!((bufs.sticky_headers[0].sliver_index, bufs.sticky_headers[0].pushed_by_px16), (hl0, Px16::from_px_u32(25)));

    // Short-span hl1 pushes cleanly against its own end boundary (140).
    horiz.compute_slice(&vp(120), &DefaultSliverCatalogs, &mut bufs);
    assert_eq!(bufs.sticky_headers.len(), 1);
    assert_eq!((bufs.sticky_headers[0].sliver_index, bufs.sticky_headers[0].pushed_by_px16), (hl1, Px16::from_px_u32(20)));

    // After hl1 expires at 140, enclosing hl0 remains pinned.
    horiz.compute_slice(&vp(200), &DefaultSliverCatalogs, &mut bufs);
    assert_eq!(bufs.sticky_headers.len(), 1);
    assert_eq!((bufs.sticky_headers[0].sliver_index, bufs.sticky_headers[0].pushed_by_px16), (hl0, Px16::ZERO));
}

#[test]
fn sliver_capture_anchor_ignores_leading_overscan_items_above_viewport() {
    let mut coord = SliverCoordinator::new(SliverCoordinatorConfig::default());
    let list_idx = coord.push_sliver(
        ItemKey::from_u64(1),
        SliverKind::Linear {
            layout: LinearLayout::new(LinearLayoutConfig::default()),
            sizes: SizeModel::new(10, Px16::from_px_u32(50)), // 0..500
        },
    );
    let box_idx = coord.push_sliver(
        ItemKey::from_u64(2),
        SliverKind::Box { extent: Px16::from_px_u32(1000) }, // 500..1500
    );

    let vp = ViewportGeometry::new(
        Px16Sum::from_px_u64(600),
        Px16::from_px_u32(400),
        Px16::from_px_u32(600),
        Px16::from_px_u32(200),
        Px16::ZERO,
    );
    let mut bufs = SliverSliceBuffers::with_capacity(4, 32, 4);
    coord.compute_slice(&vp, &DefaultSliverCatalogs, &mut bufs);
    assert!(!bufs.items.is_empty());

    let snap = coord.capture_anchor(Px16Sum::from_px_u64(600), &bufs, false).expect("anchor");
    assert_eq!(snap.last_sliver_index, box_idx);
    assert_eq!(snap.item_anchor, None);

    // Prepending 4 items (+200px) to the earlier Linear sliver shifts restored scroll to 800.
    if let Some(SliverKind::Linear { sizes, .. }) = coord.sliver_mut(list_idx) {
        sizes.prepend(4);
    }
    coord.sync_sliver_extent(list_idx);
    let restored = coord
        .restore_anchor(snap, Px16::from_px_u32(400), |_, k, _| Some(k.raw() as usize))
        .expect("restored");
    assert_eq!(restored, Px16Sum::from_px_u64(800));
}
