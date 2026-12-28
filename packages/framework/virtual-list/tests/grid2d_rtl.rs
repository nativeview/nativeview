//! Exhaustive RTL layout, frozen-column/row/corner overlay, `scroll_to_cell`, and `CountingAlloc`
//! zero-allocation tests for [`Grid2DLayout`] and [`VirtualGrid2D`].

nativeview_test_support::install_counting_allocator!();

use std::cell::Cell;
use std::rc::Rc;

use nativeview_abi::{EventBatchBuf, FrameId, ScrollEventInput, SurfaceId, TimestampUs};
use nativeview_backend_headless::HeadlessBackend;
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_tables::TestIdExt;
use nativeview_tables::tables::{Direction, Display, Layout, Scroll, Transform};
use nativeview_test_support::measure_allocs;
use nativeview_view::{IntoAnyView, ReactiveSurface, Text};
use nativeview_virtual_list::{
    Axis, CellCoord, CellPin, Grid2DConfig, Grid2DControllerConfig, Grid2DLayout, InlineDirection,
    NavDirection, PlacedCell, PlacedItem, Px16, Px16Sum, RowContent, ScrollAlign, Viewport2D,
    VirtualGrid2D, VirtualGrid2DController,
};

fn expected_visual_x(total_w: Px16Sum, logical_x: Px16Sum, width: Px16) -> Px16Sum {
    // Must match `PlacedItem::visual_main_offset` (used by `VirtualList::item_visual_main_offset`).
    let dummy = PlacedItem {
        main_offset_px16: logical_x,
        main_size_px16: width,
        ..PlacedItem::default()
    };
    dummy.visual_main_offset(total_w, Axis::Horizontal, InlineDirection::Rtl)
}

#[test]
fn rtl_grid2d_layout_mirrors_body_frozen_cols_rows_and_corners_with_variable_widths_gaps_padding() {
    let mut grid = Grid2DLayout::new(
        20,
        12,
        Grid2DConfig {
            default_row_height_px16: Px16::from_px_u32(40),
            default_col_width_px16: Px16::from_px_u32(100),
            row_gap_px16: Px16::from_px_u32(4),
            col_gap_px16: Px16::from_px_u32(6),
            padding_top_px16: Px16::from_px_u32(8),
            padding_bottom_px16: Px16::from_px_u32(12),
            padding_left_px16: Px16::from_px_u32(16),
            padding_right_px16: Px16::from_px_u32(20),
            frozen_rows: 2,
            frozen_cols: 2,
            direction: InlineDirection::Rtl,
        },
    );
    grid.set_col_width(0, Px16::from_px_u32(80));
    grid.set_col_width(1, Px16::from_px_u32(120));
    grid.set_col_width(5, Px16::from_px_u32(150));

    let total_w = grid.total_width();
    let pad_l = Px16Sum::from_px16(grid.config().padding_left_px16);
    let vp_w = Px16::from_px_u32(450);
    let vp_h = Px16::from_px_u32(300);

    let mut body = Vec::new();
    let mut frozen = Vec::new();
    for scroll_x_px in [0u32, 8, 16, 150, 500, 900] {
        let sx = Px16Sum::from_px_u64(u64::from(scroll_x_px))
            .min(total_w.saturating_sub_px16(vp_w));
        let vp = Viewport2D::new(sx, Px16Sum::from_px_u64(60), vp_w, vp_h, 1, 1);
        let win = grid.compute_visible(&vp, &mut body, &mut frozen);
        assert!(win.is_conserved(), "conservation failed at sx={scroll_x_px}");
        assert!(!body.is_empty());
        assert!(!frozen.is_empty());

        for cell in body.iter().chain(&frozen) {
            let logical_x = grid.col_offset(cell.coord.col);
            let cw = grid.col_width(cell.coord.col);
            let exp_x = expected_visual_x(total_w, logical_x, cw);
            assert_eq!(
                cell.x_px16, exp_x,
                "cell {:?} ({:?}) x_px16 must mirror via visual_main_offset at sx={scroll_x_px}",
                cell.coord, cell.pin
            );

            let exp_px = match cell.pin {
                CellPin::FrozenCol | CellPin::FrozenCorner => {
                    let logical_px = if sx > pad_l {
                        sx.saturating_add(logical_x.saturating_sub(pad_l))
                    } else {
                        logical_x
                    };
                    expected_visual_x(total_w, logical_px, cw)
                }
                CellPin::Scrollable | CellPin::FrozenRow => exp_x,
            };
            assert_eq!(
                cell.pinned_x_px16, exp_px,
                "cell {:?} ({:?}) pinned_x_px16 mismatch at sx={scroll_x_px}",
                cell.coord, cell.pin
            );

            // `cell_rect` must agree bit-for-bit with `compute_visible`.
            let direct = grid
                .cell_rect(cell.coord, sx, vp.scroll_y_px16)
                .expect("valid cell_rect");
            assert_eq!(direct, *cell);
        }

        // Column 0 must sit to the RIGHT of column 1 (both natural and pinned).
        let c0 = frozen
            .iter()
            .find(|c| c.coord == CellCoord::new(0, 0))
            .expect("corner (0,0)");
        let c1 = frozen
            .iter()
            .find(|c| c.coord == CellCoord::new(0, 1))
            .expect("corner (0,1)");
        assert!(c0.x_px16 > c1.x_px16, "col 0 must sit right of col 1 in RTL");
        assert!(
            c0.pinned_x_px16 > c1.pinned_x_px16,
            "pinned col 0 must sit right of pinned col 1 in RTL"
        );
        // Once scrolled past leading padding, col 0's pinned right edge equals viewport right edge (total_w - sx).
        if sx > pad_l {
            assert_eq!(
                c0.pinned_x_px16.saturating_add_px16(c0.width_px16),
                total_w.saturating_sub(sx),
                "pinned col 0 right edge must track viewport right edge in RTL"
            );
        } else {
            assert_eq!(
                c0.pinned_x_px16.saturating_add_px16(c0.width_px16),
                total_w.saturating_sub(pad_l),
                "before scrolling past leading padding, col 0 sits inset by leading padding from right"
            );
        }
    }
}

#[test]
fn rtl_grid2d_all_frozen_cols_and_narrow_canvas_edge_cases() {
    let grid = Grid2DLayout::new(
        4,
        3,
        Grid2DConfig {
            default_row_height_px16: Px16::from_px_u32(30),
            default_col_width_px16: Px16::from_px_u32(60),
            col_gap_px16: Px16::from_px_u32(10),
            padding_left_px16: Px16::from_px_u32(5),
            padding_right_px16: Px16::from_px_u32(15),
            frozen_rows: 1,
            frozen_cols: 3,
            direction: InlineDirection::Rtl,
            ..Grid2DConfig::default()
        },
    );
    // total_w = 5 + 60 + 10 + 60 + 10 + 60 + 15 = 220
    assert_eq!(grid.total_width(), Px16Sum::from_px_u64(220));
    let mut body = Vec::new();
    let mut frozen = Vec::new();
    let vp = Viewport2D::new(
        Px16Sum::ZERO,
        Px16Sum::ZERO,
        Px16::from_px_u32(500),
        Px16::from_px_u32(300),
        0,
        0,
    );
    let win = grid.compute_visible(&vp, &mut body, &mut frozen);
    assert!(win.is_conserved());
    assert!(body.is_empty());
    let c0 = grid.cell_rect(CellCoord::new(0, 0), Px16Sum::ZERO, Px16Sum::ZERO).unwrap();
    let c1 = grid.cell_rect(CellCoord::new(0, 1), Px16Sum::ZERO, Px16Sum::ZERO).unwrap();
    let c2 = grid.cell_rect(CellCoord::new(0, 2), Px16Sum::ZERO, Px16Sum::ZERO).unwrap();
    // Col 0 at [155, 215], Col 1 at [85, 145], Col 2 at [15, 75] (15px trailing padding on left).
    assert_eq!(c0.x_px16, Px16Sum::from_px_u64(155));
    assert_eq!(c1.x_px16, Px16Sum::from_px_u64(85));
    assert_eq!(c2.x_px16, Px16Sum::from_px_u64(15));
}

#[test]
fn rtl_grid2d_scroll_target_for_cell_clears_frozen_cols_and_aligns_start_center_end_nearest() {
    let grid = Grid2DLayout::new(
        30,
        20,
        Grid2DConfig {
            default_row_height_px16: Px16::from_px_u32(40),
            default_col_width_px16: Px16::from_px_u32(100),
            col_gap_px16: Px16::from_px_u32(0),
            padding_left_px16: Px16::from_px_u32(10),
            padding_right_px16: Px16::from_px_u32(10),
            frozen_rows: 1,
            frozen_cols: 1,
            direction: InlineDirection::Rtl,
            ..Grid2DConfig::default()
        },
    );
    let vp_w = Px16::from_px_u32(400);
    let vp_h = Px16::from_px_u32(300);
    let total_w = grid.total_width(); // 2020
    let frozen_w = grid.frozen_cols_extent(); // 100

    // 1. ScrollAlign::Start places col 8's physical right edge flush against the frozen col's left edge.
    let (tx, _) = grid
        .scroll_target_for_cell(
            5,
            8,
            ScrollAlign::Start,
            ScrollAlign::Start,
            vp_w,
            vp_h,
            Px16Sum::ZERO,
            Px16Sum::ZERO,
        )
        .unwrap();
    let c8 = grid.cell_rect(CellCoord::new(5, 8), tx, Px16Sum::ZERO).unwrap();
    let fc0 = grid.cell_rect(CellCoord::new(5, 0), tx, Px16Sum::ZERO).unwrap();
    assert_eq!(
        c8.right_px16(),
        fc0.pinned_x_px16,
        "ScrollAlign::Start in RTL must align col 8 flush against the inner (left) edge of frozen col 0"
    );

    // 2. ScrollAlign::End places col 8's physical left edge flush against the viewport's left edge.
    let (tx_end, _) = grid
        .scroll_target_for_cell(
            5,
            8,
            ScrollAlign::End,
            ScrollAlign::Start,
            vp_w,
            vp_h,
            Px16Sum::ZERO,
            Px16Sum::ZERO,
        )
        .unwrap();
    let c8_end = grid.cell_rect(CellCoord::new(5, 8), tx_end, Px16Sum::ZERO).unwrap();
    let vp_left = total_w.saturating_sub(tx_end).saturating_sub_px16(vp_w);
    assert_eq!(
        c8_end.x_px16, vp_left,
        "ScrollAlign::End in RTL must align col 8 flush against viewport left edge"
    );

    // 3. ScrollAlign::Center centers col 8 inside the non-frozen viewport band.
    let (tx_mid, _) = grid
        .scroll_target_for_cell(
            5,
            8,
            ScrollAlign::Center,
            ScrollAlign::Start,
            vp_w,
            vp_h,
            Px16Sum::ZERO,
            Px16Sum::ZERO,
        )
        .unwrap();
    let c8_mid = grid.cell_rect(CellCoord::new(5, 8), tx_mid, Px16Sum::ZERO).unwrap();
    let vp_left_mid = total_w.saturating_sub(tx_mid).saturating_sub_px16(vp_w);
    let fc0_mid = grid.cell_rect(CellCoord::new(5, 0), tx_mid, Px16Sum::ZERO).unwrap();
    let left_margin = c8_mid.x_px16.saturating_sub(vp_left_mid);
    let right_margin = fc0_mid.pinned_x_px16.saturating_sub(c8_mid.right_px16());
    assert_eq!(left_margin, right_margin);
    assert_eq!(fc0_mid.pinned_x_px16.saturating_add(frozen_w), total_w.saturating_sub(tx_mid));

    // 4. ScrollAlign::Nearest does not scroll if cell is already visible clear of frozen cols.
    let (tx_near, _) = grid
        .scroll_target_for_cell(
            5,
            8,
            ScrollAlign::Nearest,
            ScrollAlign::Nearest,
            vp_w,
            vp_h,
            tx_mid,
            Px16Sum::ZERO,
        )
        .unwrap();
    assert_eq!(tx_near, tx_mid);

    // 5. Frozen column target leaves horizontal scroll unchanged.
    let (tx_frozen, _) = grid
        .scroll_target_for_cell(
            5,
            0,
            ScrollAlign::Start,
            ScrollAlign::Start,
            vp_w,
            vp_h,
            tx_mid,
            Px16Sum::ZERO,
        )
        .unwrap();
    assert_eq!(tx_frozen, tx_mid);
}

#[test]
fn rtl_virtual_grid2d_view_mirrors_body_overlays_scroll_to_cell_and_navigation() {
    let ctrl_slot: Rc<Cell<Option<VirtualGrid2DController>>> = Rc::new(Cell::new(None));
    let slot_c = Rc::clone(&ctrl_slot);
    let mut surface = ReactiveSurface::new(SurfaceId::ROOT, move || {
        let ctrl = VirtualGrid2DController::new(Grid2DControllerConfig {
            row_count: 10,
            col_count: 10,
            default_row_height: 40.0,
            default_col_width: 100.0,
            padding_top: 10.0,
            padding_bottom: 10.0,
            padding_left: 16.0,
            padding_right: 20.0,
            frozen_rows: 1,
            frozen_cols: 2,
            overscan_rows: 1,
            overscan_cols: 1,
            direction: InlineDirection::Rtl,
            row_content: RowContent::Exact,
            ..Grid2DControllerConfig::default()
        });
        slot_c.set(Some(ctrl));
        VirtualGrid2D::builder()
            .controller(ctrl)
            .viewport_width_override(400.0)
            .viewport_height_override(300.0)
            .test_id("rtl-grid")
            .render_cell(|(coord, _): (CellCoord, CellPin)| {
                Text(format!("r{}c{}", coord.row, coord.col)).into_any_view()
            })
            .build()
    });
    let mut backend = HeadlessBackend::new();
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 1.0,
        },
    );
    surface.commit_to(FrameId(1), &mut backend).unwrap();
    let ctrl = ctrl_slot.get().expect("controller");

    // 1. Scroll container carries `LayoutDirection::Rtl`.
    let scroll_id = surface.store().find_by_test_id("rtl-grid").unwrap();
    assert_eq!(
        surface.store().row::<Layout>(scroll_id).direction(),
        Direction::Rtl
    );

    // Total width = 16 + 10*100 + 20 = 1036; frozen_cols_extent = 200.
    let tw = surface.runtime().run(|| ctrl.total_width().get());
    assert!((tw - 1036.0).abs() < 0.01);

    // 2. Check frozen corner & frozen col overlays are anchored to RIGHT (`inset_right`), NOT left.
    let corner_id = surface.store().find_by_test_id("rtl-grid-frozen-corner").unwrap();
    let fc_id = surface.store().find_by_test_id("rtl-grid-frozen-cols").unwrap();
    let fr_id = surface.store().find_by_test_id("rtl-grid-frozen-rows").unwrap();
    {
        let corner_l = surface.store().row::<Layout>(corner_id);
        assert_eq!(corner_l.display(), Display::Flex);
        assert!((corner_l.inset_right().value() - 16.0).abs() < 0.01);
        assert!(corner_l.inset_left().is_auto());

        let fc_l = surface.store().row::<Layout>(fc_id);
        assert_eq!(fc_l.display(), Display::Flex);
        assert!((fc_l.inset_right().value() - 16.0).abs() < 0.01);
        assert!(fc_l.inset_left().is_auto());

        // Frozen rows clip on the right (`inset_right = 16 + 200 = 216`, `inset_left = 0`).
        let fr_l = surface.store().row::<Layout>(fr_id);
        assert_eq!(fr_l.display(), Display::Flex);
        assert!((fr_l.inset_left().value() - 0.0).abs() < 0.01);
        assert!((fr_l.inset_right().value() - 216.0).abs() < 0.01);

        // Frozen row inner translation at sx=0: `sx + vp_w - tw = 0 + 400 - 1036 = -636`.
        let fr_inner_id = surface.store().children(fr_id)[0];
        let tx = surface.store().row::<Transform>(fr_inner_id).translate_x();
        assert!((tx - (-636.0)).abs() < 0.01, "expected translate_x=-636, got {tx}");
    }

    // 3. Inside frozen corner band (width 200), col 0 sits on the RIGHT (inset_left=100) and col 1
    //    sits on the LEFT (inset_left=0).
    let c00 = surface.store().find_by_test_id("rtl-grid-cell-0-0").unwrap();
    let c01 = surface.store().find_by_test_id("rtl-grid-cell-0-1").unwrap();
    assert!((surface.store().row::<Layout>(c00).inset_left().value() - 100.0).abs() < 0.01);
    assert!((surface.store().row::<Layout>(c01).inset_left().value() - 0.0).abs() < 0.01);

    // 4. Scrollable body cell (1, 2) has mirrored canvas X = 1036 - (16 + 200) - 100 = 720, and
    //    frozen row cell (0, 2) has identical canvas X = 720 -> viewport X = 720 - 636 = 84,
    //    sitting immediately to the left of frozen cols (`[184, 384]` in viewport)!
    let body_1_2 = surface.store().find_by_test_id("rtl-grid-cell-1-2").unwrap();
    let hdr_0_2 = surface.store().find_by_test_id("rtl-grid-cell-0-2").unwrap();
    assert!((surface.store().row::<Layout>(body_1_2).inset_left().value() - 720.0).abs() < 0.01);
    assert!((surface.store().row::<Layout>(hdr_0_2).inset_left().value() - 720.0).abs() < 0.01);

    // 5. `scroll_to_cell` in RTL emits negative `requested_scroll_x` matching CSS RTL scrollers,
    //    pins frozen corner & frozen col flush to `inset_right = 0`, and keeps header aligned!
    surface.runtime().run(|| {
        ctrl.scroll_to_cell(3, 6, ScrollAlign::Start, ScrollAlign::Start);
    });
    surface.commit_to(FrameId(2), &mut backend).unwrap();
    let req_x = surface.store().row::<Scroll>(scroll_id).requested_scroll_x().expect("requested_scroll_x");
    // col 6 logical start = 16 + 600 = 616; after clearing frozen_w=200 => logical scroll = 416 -> req_x = -416.
    assert!((req_x - (-416.0)).abs() < 0.01, "expected req_x=-416, got {req_x}");
    assert!((surface.store().row::<Layout>(corner_id).inset_right().value() - 0.0).abs() < 0.01);
    assert!((surface.store().row::<Layout>(fc_id).inset_right().value() - 0.0).abs() < 0.01);
    assert!((surface.store().row::<Layout>(fr_id).inset_right().value() - 200.0).abs() < 0.01);

    // At sx=416, fr_inner translate_x = 416 + 400 - 1036 = -220.
    // col 6 canvas X = 1036 - 616 - 100 = 320 -> viewport X = 320 - 220 = 100 -> right edge = 200,
    // flush against frozen col band (`[200, 400]` in viewport)!
    let fr_inner_id = surface.store().children(fr_id)[0];
    let tx = surface.store().row::<Transform>(fr_inner_id).translate_x();
    assert!((tx - (-220.0)).abs() < 0.01, "expected translate_x=-220, got {tx}");
    let body_3_6 = surface.store().find_by_test_id("rtl-grid-cell-3-6").unwrap();
    assert!((surface.store().row::<Layout>(body_3_6).inset_left().value() - 320.0).abs() < 0.01);

    // 6. Host RTL scroll event (negative ev.x) updates logical scroll_x positively.
    let mut batch = EventBatchBuf::new();
    batch.push_scroll(ScrollEventInput {
        surface: SurfaceId::ROOT,
        node: scroll_id,
        timestamp: TimestampUs(100_000),
        x: -250.0,
        y: 80.0,
        content_width: 1036.0,
        content_height: 420.0,
    });
    surface.dispatch_events(batch.as_validated());
    surface.commit_to(FrameId(3), &mut backend).unwrap();
    surface.runtime().run(|| {
        assert!((ctrl.scroll_x().get() - 250.0).abs() < 0.1);
        assert!((ctrl.scroll_y().get() - 80.0).abs() < 0.1);

        // 7. RTL keyboard navigation moves Left -> col + 1, Right -> col - 1.
        assert_eq!(
            ctrl.navigate(CellCoord::new(2, 3), NavDirection::Left),
            Some(CellCoord::new(2, 4))
        );
        assert_eq!(
            ctrl.navigate(CellCoord::new(2, 3), NavDirection::Right),
            Some(CellCoord::new(2, 2))
        );
    });
}

#[test]
fn rtl_grid2d_compute_visible_and_compute_window_are_zero_alloc() {
    let grid = Grid2DLayout::new(
        10_000,
        2_000,
        Grid2DConfig {
            default_row_height_px16: Px16::from_px_u32(36),
            default_col_width_px16: Px16::from_px_u32(120),
            row_gap_px16: Px16::from_px_u32(2),
            col_gap_px16: Px16::from_px_u32(4),
            padding_top_px16: Px16::from_px_u32(8),
            padding_bottom_px16: Px16::from_px_u32(8),
            padding_left_px16: Px16::from_px_u32(12),
            padding_right_px16: Px16::from_px_u32(12),
            frozen_rows: 2,
            frozen_cols: 2,
            direction: InlineDirection::Rtl,
        },
    );
    let mut body: Vec<PlacedCell> = Vec::with_capacity(512);
    let mut frozen: Vec<PlacedCell> = Vec::with_capacity(256);
    let vp_w = Px16::from_px_u32(800);
    let vp_h = Px16::from_px_u32(600);

    // Warm up once.
    let _ = grid.compute_visible(
        &Viewport2D::new(Px16Sum::ZERO, Px16Sum::ZERO, vp_w, vp_h, 2, 2),
        &mut body,
        &mut frozen,
    );

    let (count, stats) = measure_allocs(|| {
        let mut total = 0usize;
        for step in 0..100u64 {
            let vp = Viewport2D::new(
                Px16Sum::from_px_u64(step * 430),
                Px16Sum::from_px_u64(step * 270),
                vp_w,
                vp_h,
                2,
                2,
            );
            let w = grid.compute_window(&vp);
            debug_assert!(w.is_conserved());
            let _ = grid.compute_visible(&vp, &mut body, &mut frozen);
            total += body.len() + frozen.len();
        }
        total
    });
    assert!(count > 0);
    assert_eq!(
        stats.allocs, 0,
        "RTL Grid2DLayout::compute_window + compute_visible must perform 0 heap allocations, got {stats:?}"
    );
}

#[test]
fn rtl_grid2d_scroll_target_for_cell_variable_widths_edge_clamping_and_zero_overflow() {
    let mut grid = Grid2DLayout::new(
        10,
        8,
        Grid2DConfig {
            default_row_height_px16: Px16::from_px_u32(32),
            default_col_width_px16: Px16::from_px_u32(100),
            col_gap_px16: Px16::from_px_u32(8),
            padding_left_px16: Px16::from_px_u32(12),
            padding_right_px16: Px16::from_px_u32(16),
            frozen_rows: 1,
            frozen_cols: 1,
            direction: InlineDirection::Rtl,
            ..Grid2DConfig::default()
        },
    );
    grid.set_col_width(0, Px16::from_px_u32(90));
    grid.set_col_width(2, Px16::from_px_u32(140));
    grid.set_col_width(5, Px16::from_px_u32(180));
    grid.set_col_width(7, Px16::from_px_u32(130));

    let total_w = grid.total_width();
    let vp_w = Px16::from_px_u32(360);
    let vp_h = Px16::from_px_u32(200);
    let max_scroll_x = total_w.saturating_sub_px16(vp_w);

    // 1. Variable-width col 5 aligned Start clears frozen col 0 + its trailing gap (8px).
    let (tx_start, _) = grid
        .scroll_target_for_cell(
            3,
            5,
            ScrollAlign::Start,
            ScrollAlign::Start,
            vp_w,
            vp_h,
            Px16Sum::ZERO,
            Px16Sum::ZERO,
        )
        .unwrap();
    let c5 = grid.cell_rect(CellCoord::new(3, 5), tx_start, Px16Sum::ZERO).unwrap();
    let fc0 = grid.cell_rect(CellCoord::new(3, 0), tx_start, Px16Sum::ZERO).unwrap();
    assert_eq!(
        c5.right_px16().saturating_add_px16(grid.config().col_gap_px16),
        fc0.pinned_x_px16,
        "variable-width RTL Start alignment must place col 5 exactly col_gap left of frozen col 0"
    );

    // 2. Last column (col 7) clamps cleanly to `max_scroll_x` on both Start and End.
    let (tx_last_start, _) = grid
        .scroll_target_for_cell(
            3,
            7,
            ScrollAlign::Start,
            ScrollAlign::Start,
            vp_w,
            vp_h,
            Px16Sum::ZERO,
            Px16Sum::ZERO,
        )
        .unwrap();
    let (tx_last_end, _) = grid
        .scroll_target_for_cell(
            3,
            7,
            ScrollAlign::End,
            ScrollAlign::Start,
            vp_w,
            vp_h,
            Px16Sum::ZERO,
            Px16Sum::ZERO,
        )
        .unwrap();
    assert!(tx_last_start <= max_scroll_x);
    assert!(tx_last_end <= max_scroll_x);

    // 3. Zero-overflow (viewport wider than total_width): scroll target clamps to 0 for every col.
    let wide_vp_w = Px16::from_px_u32(2000);
    for col in 0..grid.col_count() {
        for align in [
            ScrollAlign::Start,
            ScrollAlign::Center,
            ScrollAlign::End,
            ScrollAlign::Nearest,
        ] {
            let (tx, _) = grid
                .scroll_target_for_cell(
                    2,
                    col,
                    align,
                    ScrollAlign::Nearest,
                    wide_vp_w,
                    vp_h,
                    Px16Sum::ZERO,
                    Px16Sum::ZERO,
                )
                .unwrap();
            assert_eq!(
                tx,
                Px16Sum::ZERO,
                "zero-overflow RTL scroll_target_for_cell(col={col}, {align:?}) must clamp to 0"
            );
        }
    }
}
