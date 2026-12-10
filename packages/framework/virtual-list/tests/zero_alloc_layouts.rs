//! Zero-allocation verification for `GridLayout`, `MasonryLayout`, `Grid2DLayout`, and
//! `SliverCoordinator` on steady-state 100k hot paths.

nativeview_test_support::install_counting_allocator!();

use nativeview_test_support::measure_process_allocs;
use nativeview_virtual_list::{
    CellCoord, DefaultSliverCatalogs, Grid2DConfig, Grid2DLayout, GridColumns, GridLayout,
    GridLayoutConfig, IndexCatalog, ItemKey, ItemLoadState, ItemType, LinearLayout,
    LinearLayoutConfig, MasonryLayout, MasonryLayoutConfig, MasonryPlacement, NavDirection,
    PlacedCell, PlacedItem, Px16, Px16Sum, ScrollAlign, SizeModel, SliverCoordinator,
    SliverCoordinatorConfig, SliverKind, SliverSliceBuffers, StickyMode, Viewport2D,
    ViewportGeometry, VirtualLayout,
};

#[test]
fn layouts_and_slivers_perform_zero_heap_allocations_at_100k() {
    const N: usize = 100_000;
    let est = Px16::from_px_u32(48);
    let catalog = IndexCatalog::new(N);

    // 1. GridLayout at N = 100,000.
    let mut grid_sizes = SizeModel::new(N, est);
    let mut grid = GridLayout::synced(
        GridLayoutConfig {
            columns: GridColumns::Fixed(4),
            main_gap_px16: Px16::from_px_u32(8),
            cross_gap_px16: Px16::from_px_u32(8),
            padding_start_px16: Px16::from_px_u32(16),
            padding_end_px16: Px16::from_px_u32(16),
            ..GridLayoutConfig::default()
        },
        &grid_sizes,
        Px16::from_px_u32(800),
    );
    let mut placed: Vec<PlacedItem> = Vec::with_capacity(256);

    let (_, stats_grid) = measure_process_allocs(|| {
        for step in 0..200u64 {
            let idx = 20_000 + step as usize;
            grid_sizes.record_measurement(
                idx,
                ItemKey::from_u64(idx as u64),
                ItemType::DEFAULT,
                Px16::from_px_u32(44 + (step as u32 % 32)),
                ItemLoadState::Ready,
            );
            grid.on_item_measured(idx, &grid_sizes);
            let vp = ViewportGeometry::new(
                Px16Sum::from_px_u64(250_000 + step * 40),
                Px16::from_px_u32(800),
                Px16::from_px_u32(800),
                Px16::from_px_u32(160),
                Px16::from_px_u32(160),
            );
            let _ = grid.compute_visible(&grid_sizes, &catalog, &vp, &mut placed);
            let _ = grid.scroll_target_for_index(
                idx,
                ScrollAlign::Center,
                &grid_sizes,
                Px16::from_px_u32(800),
                vp.scroll_offset_px16,
            );
            let _ = grid.navigate(idx, NavDirection::Down, &grid_sizes, Px16::from_px_u32(800));
            let _ = grid.item_frame(idx, &grid_sizes, &catalog, Px16::from_px_u32(800));
        }
    });
    assert_eq!(
        stats_grid.allocs, 0,
        "GridLayout hot path allocated: {stats_grid:?}"
    );

    // 2. MasonryLayout at N = 100,000 (slicing + O(1) item_rect + nav + bounded dirty recompute).
    let mut mas_sizes = SizeModel::new(N, Px16::from_px_u32(64));
    let mut masonry = MasonryLayout::synced(
        MasonryLayoutConfig {
            columns: GridColumns::Fixed(4),
            placement: MasonryPlacement::ShortestColumn,
            main_gap_px16: Px16::from_px_u32(8),
            cross_gap_px16: Px16::from_px_u32(8),
            ..MasonryLayoutConfig::default()
        },
        &mas_sizes,
        Px16::from_px_u32(800),
    );

    let (_, stats_masonry) = measure_process_allocs(|| {
        for step in 0..200u64 {
            let vp = ViewportGeometry::new(
                Px16Sum::from_px_u64(400_000 + step * 50),
                Px16::from_px_u32(800),
                Px16::from_px_u32(800),
                Px16::from_px_u32(160),
                Px16::from_px_u32(160),
            );
            let _ = masonry.compute_visible(&mas_sizes, &catalog, &vp, &mut placed);
            let idx = 25_000 + step as usize;
            let _ = masonry.item_rect(idx);
            let _ = masonry.scroll_target_for_index(
                idx,
                ScrollAlign::Nearest,
                &mas_sizes,
                Px16::from_px_u32(800),
                vp.scroll_offset_px16,
            );
            let _ = masonry.navigate(idx, NavDirection::Right, &mas_sizes, Px16::from_px_u32(800));
        }
        // Bounded incremental dirty recompute near the tail performs 0 heap allocations.
        let tail_idx = N - 200;
        mas_sizes.record_measurement(
            tail_idx,
            ItemKey::from_u64(tail_idx as u64),
            ItemType::DEFAULT,
            Px16::from_px_u32(96),
            ItemLoadState::Ready,
        );
        let done = masonry.on_item_measured_chunked(tail_idx, &mas_sizes, 512);
        assert!(done);
    });
    assert_eq!(
        stats_masonry.allocs, 0,
        "MasonryLayout hot path allocated: {stats_masonry:?}"
    );

    // 3. Grid2DLayout at 100,000 rows × 10,000 cols with frozen rows & cols.
    let mut grid2d = Grid2DLayout::new(
        100_000,
        10_000,
        Grid2DConfig {
            default_row_height_px16: Px16::from_px_u32(32),
            default_col_width_px16: Px16::from_px_u32(100),
            row_gap_px16: Px16::from_px_u32(2),
            col_gap_px16: Px16::from_px_u32(2),
            frozen_rows: 2,
            frozen_cols: 1,
            ..Grid2DConfig::default()
        },
    );
    let mut body_cells: Vec<PlacedCell> = Vec::with_capacity(1024);
    let mut frozen_cells: Vec<PlacedCell> = Vec::with_capacity(256);

    let (_, stats_grid2d) = measure_process_allocs(|| {
        for step in 0..200u64 {
            let r = 40_000 + step as usize;
            let c = 4_000 + step as usize;
            grid2d.set_row_height(r, Px16::from_px_u32(36 + (step as u32 % 20)));
            grid2d.set_col_width(c, Px16::from_px_u32(110 + (step as u32 % 40)));
            let vp = Viewport2D::new(
                Px16Sum::from_px_u64(400_000 + step * 25),
                Px16Sum::from_px_u64(1_300_000 + step * 30),
                Px16::from_px_u32(900),
                Px16::from_px_u32(600),
                2,
                2,
            );
            let win_only = grid2d.compute_window(&vp);
            let win_full = grid2d.compute_visible(&vp, &mut body_cells, &mut frozen_cells);
            assert_eq!(win_only, win_full);
            assert!(win_only.is_conserved());
            let _ = grid2d.scroll_target_for_cell(
                r,
                c,
                ScrollAlign::Center,
                ScrollAlign::Center,
                Px16::from_px_u32(900),
                Px16::from_px_u32(600),
                vp.scroll_x_px16,
                vp.scroll_y_px16,
            );
            let _ = grid2d.navigate(
                CellCoord::new(r, c),
                NavDirection::PageDown,
                Px16::from_px_u32(600),
            );
        }
    });
    assert_eq!(
        stats_grid2d.allocs, 0,
        "Grid2DLayout hot path allocated: {stats_grid2d:?}"
    );

    // 4. SliverCoordinator with heterogeneous 100k Linear + 100k Grid + 100k Masonry + StickyHeaders.
    let mut coord = SliverCoordinator::new(SliverCoordinatorConfig {
        sliver_gap_px16: Px16::from_px_u32(8),
        sticky_mode: StickyMode::Push,
        ..SliverCoordinatorConfig::default()
    });
    coord.push_sliver(
        ItemKey::from_u64(1),
        SliverKind::Box {
            extent: Px16::from_px_u32(200),
        },
    );
    coord.push_sliver(
        ItemKey::from_u64(2),
        SliverKind::StickyHeader {
            extent: Px16::from_px_u32(44),
            mode: StickyMode::Push,
            level: 0,
        },
    );
    coord.push_sliver(
        ItemKey::from_u64(3),
        SliverKind::Linear {
            layout: LinearLayout::new(LinearLayoutConfig::default()),
            sizes: SizeModel::new(N, est),
        },
    );
    coord.push_sliver(
        ItemKey::from_u64(4),
        SliverKind::StickyHeader {
            extent: Px16::from_px_u32(44),
            mode: StickyMode::Push,
            level: 0,
        },
    );
    let gs = SizeModel::new(N, est);
    let gl = GridLayout::synced(
        GridLayoutConfig {
            columns: GridColumns::Fixed(4),
            ..GridLayoutConfig::default()
        },
        &gs,
        Px16::from_px_u32(800),
    );
    coord.push_sliver(
        ItemKey::from_u64(5),
        SliverKind::Grid {
            layout: gl,
            sizes: gs,
        },
    );
    let ms = SizeModel::new(N, Px16::from_px_u32(64));
    let ml = MasonryLayout::synced(
        MasonryLayoutConfig {
            columns: GridColumns::Fixed(3),
            ..MasonryLayoutConfig::default()
        },
        &ms,
        Px16::from_px_u32(800),
    );
    coord.push_sliver(
        ItemKey::from_u64(6),
        SliverKind::Masonry {
            layout: ml,
            sizes: ms,
        },
    );

    let mut bufs = SliverSliceBuffers::with_capacity(16, 512, 8);
    let grid_start = coord.sliver_offset(4);
    let mas_start = coord.sliver_offset(5);

    let (_, stats_sliver) = measure_process_allocs(|| {
        for step in 0..200u64 {
            let scroll = match step % 3 {
                0 => Px16Sum::from_px_u64(50_000 + step * 40),
                1 => grid_start.saturating_add(Px16Sum::from_px_u64(20_000 + step * 40)),
                _ => mas_start.saturating_add(Px16Sum::from_px_u64(20_000 + step * 40)),
            };
            let vp = ViewportGeometry::new(
                scroll,
                Px16::from_px_u32(800),
                Px16::from_px_u32(800),
                Px16::from_px_u32(160),
                Px16::from_px_u32(160),
            );
            let _ = coord.compute_slice(&vp, &DefaultSliverCatalogs, &mut bufs);
            coord.set_box_extent(0, Px16::from_px_u32(200 + (step as u32 % 40)));
            let idx = 10_000 + step as usize;
            coord.record_item_measurement(
                2,
                idx,
                ItemKey::from_u64(idx as u64),
                ItemType::DEFAULT,
                Px16::from_px_u32(52 + (step as u32 % 20)),
                ItemLoadState::Ready,
            );
            coord.record_item_measurement(
                4,
                idx,
                ItemKey::from_u64(idx as u64),
                ItemType::DEFAULT,
                Px16::from_px_u32(52 + (step as u32 % 20)),
                ItemLoadState::Ready,
            );
            let _ = coord.scroll_to_sliver_item(
                4,
                idx,
                ScrollAlign::Center,
                Px16::from_px_u32(800),
                scroll,
            );
            if let Some(snap) = coord.capture_anchor(scroll, &bufs, false) {
                let _ = coord.restore_anchor(snap, Px16::from_px_u32(800), |_, k, _| {
                    Some(k.raw() as usize)
                });
            }
        }
    });
    assert_eq!(
        stats_sliver.allocs, 0,
        "SliverCoordinator hot path allocated: {stats_sliver:?}"
    );
}
