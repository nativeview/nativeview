//! Unit tests for `Grid2DLayout` and `SliverCoordinator`.

use nativeview_virtual_list::{
    Axis, CellCoord, CellPin, DefaultSliverCatalogs, InlineDirection, Grid2DConfig, Grid2DLayout,
    GridColumns, GridLayout, GridLayoutConfig, ItemCatalog, ItemKey, ItemLoadState, ItemType,
    LinearLayout, LinearLayoutConfig, MasonryLayout, MasonryLayoutConfig, NavDirection, PlacedCell,
    PlacedItem, PositioningMode, Px16, Px16Sum, ScrollAlign, SizeModel, SliverCoordinator,
    SliverCoordinatorConfig, SliverKind, SliverSliceBuffers, StickyMode, Viewport2D,
    ViewportGeometry, VirtualLayout, VisibleWindow,
};

#[test]
fn grid2d_100k_by_10k_frozen_resize_conservation_and_nav() {
    let mut grid = Grid2DLayout::new(
        100_000,
        10_000,
        Grid2DConfig {
            default_row_height_px16: Px16::from_px_u32(32),
            default_col_width_px16: Px16::from_px_u32(100),
            row_gap_px16: Px16::from_px_u32(2),
            col_gap_px16: Px16::from_px_u32(4),
            padding_top_px16: Px16::from_px_u32(8),
            padding_bottom_px16: Px16::from_px_u32(12),
            padding_left_px16: Px16::from_px_u32(6),
            padding_right_px16: Px16::from_px_u32(10),
            frozen_rows: 2,
            frozen_cols: 1,
            direction: InlineDirection::Ltr,
        },
    );

    grid.set_row_height(0, Px16::from_px_u32(48));
    grid.set_row_height(50_000, Px16::from_px_u32(96));
    grid.set_col_width(0, Px16::from_px_u32(160));
    grid.set_col_width(5_000, Px16::from_px_u32(240));

    let vp = Viewport2D::new(
        grid.col_offset(5_000)
            .saturating_sub_px16(Px16::from_px_u32(200)),
        grid.row_offset(50_000)
            .saturating_sub_px16(Px16::from_px_u32(100)),
        Px16::from_px_u32(900),
        Px16::from_px_u32(600),
        2,
        1,
    );
    let mut body: Vec<PlacedCell> = Vec::with_capacity(256);
    let mut frozen: Vec<PlacedCell> = Vec::with_capacity(64);
    let win = grid.compute_visible(&vp, &mut body, &mut frozen);

    assert!(win.is_conserved());
    assert_eq!(win.frozen_rows, 2);
    assert_eq!(win.frozen_cols, 1);
    assert!(win.rows.start_index <= 50_000 && win.rows.end_index > 50_000);
    assert!(win.cols.start_index <= 5_000 && win.cols.end_index > 5_000);

    let expected_frozen = 2
        + 2 * (win.cols.end_index - win.cols.start_index)
        + (win.rows.end_index - win.rows.start_index);
    assert_eq!(frozen.len(), expected_frozen);
    assert!(
        frozen
            .iter()
            .any(|c| c.pin == CellPin::FrozenCorner && c.coord == CellCoord::new(0, 0))
    );
    assert!(
        frozen
            .iter()
            .any(|c| c.pin == CellPin::FrozenRow && c.coord == CellCoord::new(0, 5_000))
    );
    assert!(
        frozen
            .iter()
            .any(|c| c.pin == CellPin::FrozenCol && c.coord == CellCoord::new(50_000, 0))
    );

    let target_cell = body
        .iter()
        .find(|c| c.coord == CellCoord::new(50_000, 5_000))
        .expect("target cell visible");
    assert_eq!(target_cell.width_px16, Px16::from_px_u32(240));
    assert_eq!(target_cell.height_px16, Px16::from_px_u32(96));
    assert!(target_cell.row_measured && target_cell.col_measured);

    // Dual-axis scroll_target_for_cell accounts for frozen header & pinned column.
    let (sx, sy) = grid
        .scroll_target_for_cell(
            50_000,
            5_000,
            ScrollAlign::Start,
            ScrollAlign::Start,
            Px16::from_px_u32(900),
            Px16::from_px_u32(600),
            Px16Sum::ZERO,
            Px16Sum::ZERO,
        )
        .expect("target");
    assert_eq!(
        sx,
        grid.col_offset(5_000)
            .saturating_sub(grid.frozen_cols_extent())
    );
    assert_eq!(
        sy,
        grid.row_offset(50_000)
            .saturating_sub(grid.frozen_rows_extent())
    );

    let start = CellCoord::new(50_000, 5_000);
    assert_eq!(
        grid.navigate(start, NavDirection::Up, Px16::from_px_u32(600)),
        Some(CellCoord::new(49_999, 5_000))
    );
    assert_eq!(
        grid.navigate(start, NavDirection::Right, Px16::from_px_u32(600)),
        Some(CellCoord::new(50_000, 5_001))
    );
    let paged = grid
        .navigate(start, NavDirection::PageDown, Px16::from_px_u32(600))
        .expect("page down");
    assert!(paged.row > 50_005 && paged.col == 5_000);
    assert_eq!(
        grid.navigate(start, NavDirection::Home, Px16::from_px_u32(600)),
        Some(CellCoord::new(0, 0))
    );
    assert_eq!(
        grid.navigate(start, NavDirection::End, Px16::from_px_u32(600)),
        Some(CellCoord::new(99_999, 9_999))
    );
}

struct DummyCustomLayout;
impl VirtualLayout for DummyCustomLayout {
    fn axis(&self) -> Axis {
        Axis::Vertical
    }
    fn direction(&self) -> InlineDirection {
        InlineDirection::Ltr
    }
    fn positioning(&self) -> PositioningMode {
        PositioningMode::FlowSpacers
    }
    fn total_extent(&self, sizes: &SizeModel) -> Px16Sum {
        sizes.total_extent()
    }
    fn item_frame(
        &self,
        i: usize,
        sizes: &SizeModel,
        cat: &dyn ItemCatalog,
        cross: Px16,
    ) -> Option<PlacedItem> {
        (i < sizes.len()).then(|| PlacedItem {
            index: i,
            key: cat.key(i),
            item_type: cat.item_type(i),
            main_offset_px16: sizes.offset_of(i),
            cross_offset_px16: Px16::ZERO,
            main_size_px16: sizes.size_of(i),
            cross_size_px16: cross,
            measured: sizes.is_measured(i),
        })
    }
    fn item_start(&self, i: usize, sizes: &SizeModel) -> Option<Px16Sum> {
        (i < sizes.len()).then(|| sizes.offset_of(i))
    }
    fn compute_visible(
        &self,
        sizes: &SizeModel,
        cat: &dyn ItemCatalog,
        vp: &ViewportGeometry,
        out: &mut Vec<PlacedItem>,
    ) -> VisibleWindow {
        LinearLayout::new(LinearLayoutConfig::default()).compute_visible(sizes, cat, vp, out)
    }
    fn scroll_target_for_index(
        &self,
        i: usize,
        a: ScrollAlign,
        s: &SizeModel,
        v: Px16,
        c: Px16Sum,
    ) -> Option<Px16Sum> {
        LinearLayout::new(LinearLayoutConfig::default()).scroll_target_for_index(i, a, s, v, c)
    }
    fn navigate(&self, i: usize, d: NavDirection, s: &SizeModel, v: Px16) -> Option<usize> {
        LinearLayout::new(LinearLayoutConfig::default()).navigate(i, d, s, v)
    }
}

#[test]
fn sliver_coordinator_heterogeneous_sticky_push_and_mvcp() {
    let mut coord = SliverCoordinator::new(SliverCoordinatorConfig {
        axis: Axis::Vertical,
        direction: InlineDirection::Ltr,
        sliver_gap_px16: Px16::ZERO,
        padding_start_px16: Px16::from_px_u32(10),
        padding_end_px16: Px16::from_px_u32(20),
        sticky_mode: StickyMode::Push,
    });

    let hero = coord.push_sliver(
        ItemKey::from_u64(100),
        SliverKind::Box {
            extent: Px16::from_px_u32(200),
        },
    );
    let hdr_a = coord.push_sliver(
        ItemKey::from_u64(101),
        SliverKind::StickyHeader {
            extent: Px16::from_px_u32(40),
            mode: StickyMode::Push,
            level: 0,
        },
    );
    let list_s = coord.push_sliver(
        ItemKey::from_u64(102),
        SliverKind::Linear {
            layout: LinearLayout::new(LinearLayoutConfig::default()),
            sizes: SizeModel::new(10, Px16::from_px_u32(50)),
        },
    );
    let hdr_b = coord.push_sliver(
        ItemKey::from_u64(103),
        SliverKind::StickyHeader {
            extent: Px16::from_px_u32(40),
            mode: StickyMode::Push,
            level: 0,
        },
    );
    let grid_sizes = SizeModel::new(12, Px16::from_px_u32(80));
    let grid_layout = GridLayout::synced(
        GridLayoutConfig {
            columns: GridColumns::Fixed(3),
            ..GridLayoutConfig::default()
        },
        &grid_sizes,
        Px16::from_px_u32(600),
    );
    let grid_s = coord.push_sliver(
        ItemKey::from_u64(104),
        SliverKind::Grid {
            layout: grid_layout,
            sizes: grid_sizes,
        },
    );
    let mas_sizes = SizeModel::new(6, Px16::from_px_u32(60));
    let mas_layout = MasonryLayout::synced(
        MasonryLayoutConfig {
            columns: GridColumns::Fixed(2),
            ..MasonryLayoutConfig::default()
        },
        &mas_sizes,
        Px16::from_px_u32(600),
    );
    coord.push_sliver(
        ItemKey::from_u64(105),
        SliverKind::Masonry {
            layout: mas_layout,
            sizes: mas_sizes,
        },
    );
    coord.push_sliver(
        ItemKey::from_u64(106),
        SliverKind::Custom {
            layout: Box::new(DummyCustomLayout),
            sizes: SizeModel::new(4, Px16::from_px_u32(25)),
        },
    );
    coord.push_sliver(
        ItemKey::from_u64(107),
        SliverKind::Box {
            extent: Px16::from_px_u32(80),
        },
    );

    assert_eq!(coord.total_extent(), Px16Sum::from_px_u64(1490));
    assert_eq!(coord.sliver_offset(hdr_a), Px16Sum::from_px_u64(210));
    assert_eq!(coord.sliver_offset(hdr_b), Px16Sum::from_px_u64(750));

    let mut bufs = SliverSliceBuffers::with_capacity(16, 64, 4);

    // Mid-section A: Sticky Header A pinned cleanly at 400 with 0 push.
    let vp_mid = ViewportGeometry::new(
        Px16Sum::from_px_u64(400),
        Px16::from_px_u32(300),
        Px16::from_px_u32(600),
        Px16::ZERO,
        Px16::ZERO,
    );
    let slice = coord.compute_slice(&vp_mid, &DefaultSliverCatalogs, &mut bufs);
    assert!(slice.is_conserved());
    assert_eq!(bufs.sticky_headers.len(), 1);
    assert_eq!(bufs.sticky_headers[0].sliver_index, hdr_a);
    assert_eq!(
        bufs.sticky_headers[0].pinned_offset_px16,
        Px16Sum::from_px_u64(400)
    );
    assert_eq!(bufs.sticky_headers[0].pushed_by_px16, Px16::ZERO);
    assert_eq!(bufs.sticky_headers[0].translate_offset_px16, 0);

    // Smooth push collision: scroll = 725 -> push = 15px.
    let vp_push = ViewportGeometry::new(
        Px16Sum::from_px_u64(725),
        Px16::from_px_u32(300),
        Px16::from_px_u32(600),
        Px16::ZERO,
        Px16::ZERO,
    );
    let slice_push = coord.compute_slice(&vp_push, &DefaultSliverCatalogs, &mut bufs);
    assert!(slice_push.is_conserved());
    assert_eq!(bufs.sticky_headers.len(), 1);
    assert_eq!(bufs.sticky_headers[0].sliver_index, hdr_a);
    assert_eq!(bufs.sticky_headers[0].pushed_by_px16, Px16::from_px_u32(15));
    assert_eq!(
        bufs.sticky_headers[0].pinned_offset_px16,
        Px16Sum::from_px_u64(710)
    );
    assert_eq!(
        bufs.sticky_headers[0].translate_offset_px16,
        -(Px16::from_px_u32(15).raw() as i64)
    );

    // Global scroll_to_sliver_item for grid item 6 -> global 790 + 160 = 950.
    let target = coord
        .scroll_to_sliver_item(
            grid_s,
            6,
            ScrollAlign::Start,
            Px16::from_px_u32(300),
            Px16Sum::ZERO,
        )
        .expect("grid item 6");
    assert_eq!(target, Px16Sum::from_px_u64(950));

    // MVCP anchor capture & restore across dynamic upstream growth.
    let vp_grid = ViewportGeometry::new(
        Px16Sum::from_px_u64(900),
        Px16::from_px_u32(300),
        Px16::from_px_u32(600),
        Px16::ZERO,
        Px16::ZERO,
    );
    coord.compute_slice(&vp_grid, &DefaultSliverCatalogs, &mut bufs);
    let snap = coord
        .capture_anchor(Px16Sum::from_px_u64(900), &bufs, false)
        .expect("anchor");
    assert_eq!(snap.last_sliver_index, grid_s);

    let grid_offset_before = coord.sliver_offset(grid_s);
    assert!(coord.set_box_extent(hero, Px16::from_px_u32(300)));
    coord.record_item_measurement(
        list_s,
        0,
        ItemKey::from_u64(0),
        ItemType::DEFAULT,
        Px16::from_px_u32(80),
        ItemLoadState::Ready,
    );
    let upstream_shift = coord
        .sliver_offset(grid_s)
        .saturating_sub(grid_offset_before);
    // Hero grew +100px and list_s's first measurement updated its running estimate 50->80px (+300px).
    assert_eq!(upstream_shift, Px16Sum::from_px_u64(400));
    let restored = coord
        .restore_anchor(snap, Px16::from_px_u32(300), |_, key, _| {
            Some(key.raw() as usize)
        })
        .expect("restored");
    assert_eq!(restored, Px16Sum::from_px_u64(1300));
}

#[test]
fn sliver_sticky_multilevel_stack_and_section_span_unpin() {
    let mut coord = SliverCoordinator::new(SliverCoordinatorConfig {
        sticky_mode: StickyMode::Stack { max_depth: 2 },
        ..SliverCoordinatorConfig::default()
    });
    let y_hdr = coord.push_sliver(
        ItemKey::from_u64(1),
        SliverKind::StickyHeader {
            extent: Px16::from_px_u32(40),
            mode: StickyMode::Stack { max_depth: 2 },
            level: 0,
        },
    );
    let m_hdr = coord.push_sliver(
        ItemKey::from_u64(2),
        SliverKind::StickyHeader {
            extent: Px16::from_px_u32(30),
            mode: StickyMode::Stack { max_depth: 2 },
            level: 1,
        },
    );
    coord.push_sliver(
        ItemKey::from_u64(3),
        SliverKind::Box {
            extent: Px16::from_px_u32(200),
        },
    );
    coord.set_sticky_section_span(y_hdr, Some(2));
    coord.set_sticky_section_span(m_hdr, Some(1));
    coord.push_sliver(
        ItemKey::from_u64(4),
        SliverKind::Box {
            extent: Px16::from_px_u32(300),
        },
    );

    let mut bufs = SliverSliceBuffers::with_capacity(8, 16, 4);

    let vp1 = ViewportGeometry::new(
        Px16Sum::from_px_u64(100),
        Px16::from_px_u32(200),
        Px16::from_px_u32(400),
        Px16::ZERO,
        Px16::ZERO,
    );
    coord.compute_slice(&vp1, &DefaultSliverCatalogs, &mut bufs);
    assert_eq!(bufs.sticky_headers.len(), 2);
    assert_eq!(bufs.sticky_headers[0].sliver_index, y_hdr);
    assert_eq!(
        bufs.sticky_headers[0].pinned_offset_px16,
        Px16Sum::from_px_u64(100)
    );
    assert_eq!(bufs.sticky_headers[1].sliver_index, m_hdr);
    assert_eq!(
        bufs.sticky_headers[1].pinned_offset_px16,
        Px16Sum::from_px_u64(140)
    );
    assert_eq!(bufs.sticky_headers[1].stack_depth, 1);

    let vp2 = ViewportGeometry::new(
        Px16Sum::from_px_u64(300),
        Px16::from_px_u32(200),
        Px16::from_px_u32(400),
        Px16::ZERO,
        Px16::ZERO,
    );
    coord.compute_slice(&vp2, &DefaultSliverCatalogs, &mut bufs);
    assert!(bufs.sticky_headers.is_empty());
}
