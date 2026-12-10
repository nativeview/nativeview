//! Seeded randomized stress tests verifying exact oracle invariants for `GridLayout`,
//! `MasonryLayout`, `Grid2DLayout`, and `SliverCoordinator`.

use nativeview_virtual_list::{
    DefaultSliverCatalogs, Grid2DConfig, Grid2DLayout, GridColumns, GridLayout, GridLayoutConfig,
    IndexCatalog, ItemKey, ItemLoadState, ItemType, LinearLayout, LinearLayoutConfig,
    MasonryLayout, MasonryLayoutConfig, MasonryPlacement, PlacedCell, PlacedItem, Px16, Px16Sum,
    SizeModel, SliverCoordinator, SliverCoordinatorConfig, SliverKind, SliverSliceBuffers,
    StickyMode, Viewport2D, ViewportGeometry, VirtualLayout,
};

struct Rng(u64);
impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn range(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next_u64() as usize) % bound
        }
    }
}

#[test]
fn stress_masonry_randomized_mutations_chunked_and_oracle() {
    let mut rng = Rng(0x5eed_cafe_1234_5678);
    let mut len = 600usize;
    let mut sizes = SizeModel::new(len, Px16::from_px_u32(48));
    let mut spans = vec![1usize; len];

    let cfg = MasonryLayoutConfig {
        columns: GridColumns::Fixed(4),
        placement: MasonryPlacement::ShortestColumn,
        main_gap_px16: Px16::from_px_u32(6),
        cross_gap_px16: Px16::from_px_u32(8),
        padding_start_px16: Px16::from_px_u32(10),
        padding_end_px16: Px16::from_px_u32(14),
        ..MasonryLayoutConfig::default()
    };
    let mut masonry = MasonryLayout::synced(cfg, &sizes, Px16::from_px_u32(640));
    let mut out: Vec<PlacedItem> = Vec::with_capacity(256);

    for step in 0..80 {
        match rng.range(5) {
            0 => {
                // Random item height measurement + chunked recompute.
                if len > 0 {
                    let idx = rng.range(len);
                    let h = Px16::from_px_u32(20 + rng.range(180) as u32);
                    sizes.record_measurement(
                        idx,
                        ItemKey::from_u64(idx as u64),
                        ItemType::DEFAULT,
                        h,
                        ItemLoadState::Ready,
                    );
                    let budget = 32 + rng.range(160);
                    let mut done = masonry.on_item_measured_chunked(idx, &sizes, budget);
                    while !done {
                        done = masonry.recompute_chunk(&sizes, budget);
                    }
                }
            }
            1 => {
                // Random span change (1, 2, or 4).
                if len > 0 {
                    let idx = rng.range(len);
                    let sp = [1, 1, 2, 4][rng.range(4)];
                    spans[idx] = sp;
                    masonry.set_item_span(idx, sp, &sizes);
                }
            }
            2 => {
                // Insert small batch.
                let pos = rng.range(len + 1);
                let cnt = 1 + rng.range(5);
                sizes.insert_at(pos, cnt);
                spans.splice(pos..pos, core::iter::repeat_n(1, cnt));
                len += cnt;
                masonry.insert_at(pos, cnt, &sizes);
            }
            3 => {
                // Remove small batch.
                if len > 10 {
                    let pos = rng.range(len - 5);
                    let cnt = 1 + rng.range(5);
                    sizes.remove_at(pos, cnt);
                    spans.drain(pos..(pos + cnt));
                    len -= cnt;
                    masonry.remove_at(pos, cnt, &sizes);
                }
            }
            _ => {
                // Prepend 2 items.
                sizes.prepend(2);
                spans.splice(0..0, core::iter::repeat_n(1, 2));
                len += 2;
                masonry.prepend(2, &sizes);
            }
        }

        // Verify against brute-force visibility oracle at a random scroll offset.
        let total = masonry.total_extent(&sizes);
        let max_s = total.raw().saturating_sub(1);
        let scroll = Px16Sum::from_raw(if max_s == 0 { 0 } else { rng.next_u64() % max_s });
        let vp = ViewportGeometry::new(
            scroll,
            Px16::from_px_u32(450),
            Px16::from_px_u32(640),
            Px16::from_px_u32(80),
            Px16::from_px_u32(80),
        );
        let catalog = IndexCatalog::new(len);
        let win = masonry.compute_visible(&sizes, &catalog, &vp, &mut out);
        assert!(win.is_conserved(), "step {step} failed conservation");

        let r_start = vp.scroll_offset_px16.saturating_sub_px16(vp.overscan_before_px16);
        let r_end = vp
            .scroll_offset_px16
            .saturating_add_px16(vp.viewport_main_px16)
            .saturating_add_px16(vp.overscan_after_px16);

        let expected: Vec<usize> = (0..len)
            .filter(|&i| {
                let rect = masonry.item_rect(i).expect("rect");
                rect.main_end_px16() > r_start && rect.main_offset_px16 < r_end
            })
            .collect();
        let actual: Vec<usize> = out.iter().map(|p| p.index).collect();
        assert_eq!(actual, expected, "step {step} visibility oracle mismatch");
    }
}

#[test]
fn stress_grid2d_randomized_resizes_frozen_and_conservation() {
    let mut rng = Rng(0x2d00_beef_9876_5432);
    let mut grid = Grid2DLayout::new(
        500,
        120,
        Grid2DConfig {
            default_row_height_px16: Px16::from_px_u32(30),
            default_col_width_px16: Px16::from_px_u32(80),
            row_gap_px16: Px16::from_px_u32(3),
            col_gap_px16: Px16::from_px_u32(5),
            padding_top_px16: Px16::from_px_u32(6),
            padding_bottom_px16: Px16::from_px_u32(10),
            padding_left_px16: Px16::from_px_u32(4),
            padding_right_px16: Px16::from_px_u32(8),
            frozen_rows: 1,
            frozen_cols: 1,
            ..Grid2DConfig::default()
        },
    );

    let mut body: Vec<PlacedCell> = Vec::with_capacity(512);
    let mut frozen: Vec<PlacedCell> = Vec::with_capacity(128);

    for step in 0..120 {
        match rng.range(4) {
            0 => {
                let r = rng.range(grid.row_count());
                grid.set_row_height(r, Px16::from_px_u32(16 + rng.range(100) as u32));
            }
            1 => {
                let c = rng.range(grid.col_count());
                grid.set_col_width(c, Px16::from_px_u32(40 + rng.range(200) as u32));
            }
            2 => {
                grid.set_frozen(rng.range(4), rng.range(3));
            }
            _ => {
                grid.set_default_row_height(Px16::from_px_u32(20 + rng.range(40) as u32));
                grid.set_default_col_width(Px16::from_px_u32(60 + rng.range(100) as u32));
            }
        }

        let max_x = grid.total_width().raw().max(1);
        let max_y = grid.total_height().raw().max(1);
        let vp = Viewport2D::new(
            Px16Sum::from_raw(rng.next_u64() % max_x),
            Px16Sum::from_raw(rng.next_u64() % max_y),
            Px16::from_px_u32(400 + rng.range(400) as u32),
            Px16::from_px_u32(300 + rng.range(300) as u32),
            rng.range(3),
            rng.range(3),
        );
        let win = grid.compute_visible(&vp, &mut body, &mut frozen);
        assert!(win.is_conserved(), "step {step} Grid2D failed conservation");

        let body_rows = win.rows.end_index.saturating_sub(win.rows.start_index);
        let body_cols = win.cols.end_index.saturating_sub(win.cols.start_index);
        assert_eq!(body.len(), body_rows * body_cols);
        for cell in &body {
            assert_eq!(cell.x_px16, grid.col_offset(cell.coord.col));
            assert_eq!(cell.y_px16, grid.row_offset(cell.coord.row));
            assert_eq!(cell.width_px16, grid.col_width(cell.coord.col));
            assert_eq!(cell.height_px16, grid.row_height(cell.coord.row));
        }
    }
}

#[test]
fn stress_sliver_coordinator_randomized_mutations_and_anchoring() {
    let mut rng = Rng(0x511f_e123_abcd_ef01);
    let mut coord = SliverCoordinator::new(SliverCoordinatorConfig {
        sliver_gap_px16: Px16::from_px_u32(8),
        padding_start_px16: Px16::from_px_u32(12),
        padding_end_px16: Px16::from_px_u32(16),
        sticky_mode: StickyMode::Push,
        ..SliverCoordinatorConfig::default()
    });

    coord.push_sliver(
        ItemKey::from_u64(1),
        SliverKind::Box {
            extent: Px16::from_px_u32(120),
        },
    );
    coord.push_sliver(
        ItemKey::from_u64(2),
        SliverKind::StickyHeader {
            extent: Px16::from_px_u32(36),
            mode: StickyMode::Push,
            level: 0,
        },
    );
    coord.push_sliver(
        ItemKey::from_u64(3),
        SliverKind::Linear {
            layout: LinearLayout::new(LinearLayoutConfig {
                gap_px16: Px16::from_px_u32(4),
                ..LinearLayoutConfig::default()
            }),
            sizes: SizeModel::new(80, Px16::from_px_u32(40)),
        },
    );
    coord.push_sliver(
        ItemKey::from_u64(4),
        SliverKind::StickyHeader {
            extent: Px16::from_px_u32(36),
            mode: StickyMode::Push,
            level: 0,
        },
    );
    let gs = SizeModel::new(90, Px16::from_px_u32(50));
    let gl = GridLayout::synced(
        GridLayoutConfig {
            columns: GridColumns::Fixed(3),
            main_gap_px16: Px16::from_px_u32(6),
            ..GridLayoutConfig::default()
        },
        &gs,
        Px16::from_px_u32(600),
    );
    coord.push_sliver(ItemKey::from_u64(5), SliverKind::Grid { layout: gl, sizes: gs });

    let ms = SizeModel::new(70, Px16::from_px_u32(55));
    let ml = MasonryLayout::synced(
        MasonryLayoutConfig {
            columns: GridColumns::Fixed(2),
            main_gap_px16: Px16::from_px_u32(6),
            ..MasonryLayoutConfig::default()
        },
        &ms,
        Px16::from_px_u32(600),
    );
    coord.push_sliver(ItemKey::from_u64(6), SliverKind::Masonry { layout: ml, sizes: ms });

    let mut bufs = SliverSliceBuffers::with_capacity(16, 256, 8);
    let vp_h = Px16::from_px_u32(500);

    for step in 0..100 {
        let total_before = coord.total_extent();
        let scroll = Px16Sum::from_raw(rng.next_u64() % total_before.raw().max(1));
        let vp = ViewportGeometry::new(
            scroll,
            vp_h,
            Px16::from_px_u32(600),
            Px16::from_px_u32(60),
            Px16::from_px_u32(60),
        );
        let slice = coord.compute_slice(&vp, &DefaultSliverCatalogs, &mut bufs);
        assert!(slice.is_conserved(), "step {step} sliver slice not conserved");

        // Verify continuous offset conservation across all active slivers.
        for pair in bufs.active_slivers.windows(2) {
            assert_eq!(
                pair[0].global_end_px16().saturating_add_px16(Px16::from_px_u32(8)),
                pair[1].global_offset_px16,
                "step {step} discontinuity between slivers"
            );
        }

        let snap = coord.capture_anchor(scroll, &bufs, false);

        // Apply a random mutation (box resize or item measurement).
        match rng.range(4) {
            0 => {
                coord.set_box_extent(0, Px16::from_px_u32(40 + rng.range(300) as u32));
            }
            1 => {
                let idx = rng.range(80);
                coord.record_item_measurement(
                    2,
                    idx,
                    ItemKey::from_u64(idx as u64),
                    ItemType::DEFAULT,
                    Px16::from_px_u32(24 + rng.range(100) as u32),
                    ItemLoadState::Ready,
                );
            }
            2 => {
                let idx = rng.range(90);
                coord.record_item_measurement(
                    4,
                    idx,
                    ItemKey::from_u64(idx as u64),
                    ItemType::DEFAULT,
                    Px16::from_px_u32(30 + rng.range(90) as u32),
                    ItemLoadState::Ready,
                );
            }
            _ => {
                let idx = rng.range(70);
                coord.record_item_measurement(
                    5,
                    idx,
                    ItemKey::from_u64(idx as u64),
                    ItemType::DEFAULT,
                    Px16::from_px_u32(25 + rng.range(110) as u32),
                    ItemLoadState::Ready,
                );
            }
        }

        // Verify total extent equals sum of slivers + gaps + padding.
        let mut expected_total = Px16Sum::from_px_u64(12 + 16);
        for s in 0..coord.sliver_count() {
            expected_total = expected_total.saturating_add(coord.sliver_extent(s));
            if s + 1 < coord.sliver_count() {
                expected_total = expected_total.saturating_add_px16(Px16::from_px_u32(8));
            }
        }
        assert_eq!(coord.total_extent(), expected_total, "step {step} total drift");

        if let Some(s) = snap {
            let restored = coord.restore_anchor(s, vp_h, |_, k, _| Some(k.raw() as usize));
            assert!(restored.is_some());
        }
    }
}
