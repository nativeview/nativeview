//! Criterion latency benchmarks for `nativeview-virtual-list`: N=100 vs N=100,000 slice,
//! measurement update, full fling frame, and slot recycling.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{BatchSize, BenchmarkId, Criterion, criterion_group};
    use nativeview_virtual_list::{
        AnchorConfig, AnchorEngine, DefaultSliverCatalogs, FenwickSizeTree, Grid2DConfig,
        Grid2DLayout, GridColumns, GridLayout, GridLayoutConfig, IndexCatalog, ItemKey,
        ItemLoadState, ItemType, LinearLayout, LinearLayoutConfig, MasonryLayout,
        MasonryLayoutConfig, MasonryPlacement, OverscanConfig, PlacedCell, PlacedItem, Px16,
        Px16Sum, ReconcileTrigger, RecyclePoolConfig, RenderStack, SizeModel,
        SliverCoordinator, SliverCoordinatorConfig, SliverKind, SliverSliceBuffers,
        StickyHeaderEngine, StickyHeaderPlacement, StickyMode, StickySpec, UserScrollState,
        VelocityTracker, Viewport2D, ViewportGeometry, VirtualLayout,
    };

    pub fn bench_virtual_list(c: &mut Criterion) {
        let mut slice_group = c.benchmark_group("compute_visible");
        for &n in &[100usize, 100_000usize] {
            let sizes = SizeModel::new(n, Px16::from_px_u32(48));
            let layout = LinearLayout::new(LinearLayoutConfig {
                gap_px16: Px16::from_px_u32(8),
                padding_start_px16: Px16::from_px_u32(16),
                padding_end_px16: Px16::from_px_u32(16),
                ..LinearLayoutConfig::default()
            });
            let catalog = IndexCatalog::new(n);
            let mid_scroll = Px16Sum::from_px_u64((n as u64 / 2) * 56);
            let vp = ViewportGeometry::new(
                mid_scroll,
                Px16::from_px_u32(800),
                Px16::from_px_u32(400),
                Px16::from_px_u32(160),
                Px16::from_px_u32(160),
            );
            let mut out: Vec<PlacedItem> = Vec::with_capacity(64);
            slice_group.bench_with_input(BenchmarkId::from_parameter(n), &n, |b, _| {
                b.iter(|| {
                    let win = layout.compute_visible(
                        black_box(&sizes),
                        &catalog,
                        black_box(&vp),
                        &mut out,
                    );
                    black_box((win.start_index, win.end_index, out.len()))
                });
            });
        }
        slice_group.finish();

        let mut update_group = c.benchmark_group("record_measurement");
        for &n in &[100usize, 100_000usize] {
            let mut sizes = SizeModel::new(n, Px16::from_px_u32(48));
            let mut cursor = 0usize;
            update_group.bench_with_input(BenchmarkId::from_parameter(n), &n, |b, _| {
                b.iter(|| {
                    cursor = (cursor + 7) % n;
                    let h = Px16::from_px_u32(40 + ((cursor as u32) % 40));
                    let res = sizes.record_measurement(
                        black_box(cursor),
                        ItemKey::from_u64(cursor as u64),
                        ItemType::DEFAULT,
                        black_box(h),
                        ItemLoadState::Ready,
                    );
                    black_box(res.delta_px16)
                });
            });
        }
        update_group.finish();

        let mut fling_group = c.benchmark_group("fling_frame_with_recycle_and_sticky");
        for &n in &[100usize, 100_000usize] {
            let sizes = SizeModel::new(n, Px16::from_px_u32(48));
            let layout = LinearLayout::new(LinearLayoutConfig {
                gap_px16: Px16::from_px_u32(8),
                ..LinearLayoutConfig::default()
            });
            let catalog = IndexCatalog::new(n);
            let mut vel = VelocityTracker::new();
            let ov_cfg = OverscanConfig::default();
            let mut anchor = AnchorEngine::new(AnchorConfig::default(), Px16::from_px_u32(800));
            let mut stack = RenderStack::with_capacity(
                RecyclePoolConfig::default(),
                128,
            );
            stack.register_item_type(ItemType::DEFAULT);
            let sticky = StickyHeaderEngine::new(StickyMode::Push);
            let sticky_specs: Vec<StickySpec> =
                (0..n).step_by(50).map(|index| StickySpec { index, level: 0 }).collect();
            let mut visible: Vec<PlacedItem> = Vec::with_capacity(128);
            let mut sticky_out: Vec<StickyHeaderPlacement> = Vec::with_capacity(4);

            let max_scroll = layout
                .total_extent(&sizes)
                .saturating_sub_px16(Px16::from_px_u32(800))
                .raw()
                .max(1);
            let mut scroll_raw = 0u64;
            let mut time_ms = 0u64;

            fling_group.bench_with_input(BenchmarkId::from_parameter(n), &n, |b, _| {
                b.iter(|| {
                    scroll_raw = (scroll_raw + 960) % max_scroll;
                    time_ms += 16;
                    let scroll = Px16Sum::from_raw(scroll_raw);
                    vel.record(scroll, time_ms);
                    let (ov_b, ov_a) = vel.overscan_px16(&ov_cfg);
                    anchor.on_user_scroll(UserScrollState::Flinging, scroll_raw as i64);
                    let vp = ViewportGeometry::new(
                        scroll,
                        Px16::from_px_u32(800),
                        Px16::from_px_u32(400),
                        ov_b,
                        ov_a,
                    );
                    let win = layout.compute_visible(&sizes, &catalog, &vp, &mut visible);
                    let slots = stack.sync(&visible);
                    sticky.compute(
                        &sticky_specs,
                        &sizes,
                        &catalog,
                        Px16::from_px_u32(8),
                        Px16::ZERO,
                        scroll,
                        &mut sticky_out,
                    );
                    let act = anchor.reconcile(
                        &layout,
                        &sizes,
                        ReconcileTrigger::Measurement,
                        time_ms,
                        |k, _| usize::try_from(k.raw()).ok().filter(|&i| i < n),
                    );
                    black_box((win.end_index, slots.len(), sticky_out.len(), act))
                });
            });
        }
        fling_group.finish();

        // Multi-column GridLayout compute_visible at N=100 vs N=100,000.
        let mut grid_group = c.benchmark_group("grid_compute_visible");
        for &n in &[100usize, 100_000usize] {
            let sizes = SizeModel::new(n, Px16::from_px_u32(48));
            let layout = GridLayout::synced(
                GridLayoutConfig {
                    columns: GridColumns::Fixed(4),
                    main_gap_px16: Px16::from_px_u32(8),
                    cross_gap_px16: Px16::from_px_u32(8),
                    ..GridLayoutConfig::default()
                },
                &sizes,
                Px16::from_px_u32(800),
            );
            let catalog = IndexCatalog::new(n);
            let mid_scroll = Px16Sum::from_px_u64((n as u64 / 8) * 56);
            let vp = ViewportGeometry::new(
                mid_scroll,
                Px16::from_px_u32(800),
                Px16::from_px_u32(800),
                Px16::from_px_u32(160),
                Px16::from_px_u32(160),
            );
            let mut out: Vec<PlacedItem> = Vec::with_capacity(256);
            grid_group.bench_with_input(BenchmarkId::from_parameter(n), &n, |b, _| {
                b.iter(|| {
                    let win = layout.compute_visible(
                        black_box(&sizes),
                        &catalog,
                        black_box(&vp),
                        &mut out,
                    );
                    black_box((win.start_index, win.end_index, out.len()))
                });
            });
        }
        grid_group.finish();

        // MasonryLayout O(C log(N/C)) compute_visible at N=100 vs N=100,000.
        let mut masonry_group = c.benchmark_group("masonry_compute_visible");
        for &n in &[100usize, 100_000usize] {
            let mut sizes = SizeModel::new(n, Px16::from_px_u32(64));
            for i in 0..n {
                sizes.record_measurement(
                    i,
                    ItemKey::from_u64(i as u64),
                    ItemType::DEFAULT,
                    Px16::from_px_u32(40 + ((i * 29) % 100) as u32),
                    ItemLoadState::Ready,
                );
            }
            let layout = MasonryLayout::synced(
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
            let catalog = IndexCatalog::new(n);
            let mid_scroll = Px16Sum::from_raw(layout.total_extent(&sizes).raw() / 2);
            let vp = ViewportGeometry::new(
                mid_scroll,
                Px16::from_px_u32(800),
                Px16::from_px_u32(800),
                Px16::from_px_u32(160),
                Px16::from_px_u32(160),
            );
            let mut out: Vec<PlacedItem> = Vec::with_capacity(256);
            masonry_group.bench_with_input(BenchmarkId::from_parameter(n), &n, |b, _| {
                b.iter(|| {
                    let win = layout.compute_visible(
                        black_box(&sizes),
                        &catalog,
                        black_box(&vp),
                        &mut out,
                    );
                    black_box((win.start_index, win.end_index, out.len()))
                });
            });
        }
        masonry_group.finish();

        // Grid2DLayout dual-axis O(log R + log C) compute_visible at 100k x 10k.
        let mut grid2d_group = c.benchmark_group("grid2d_compute_visible");
        {
            let grid2d = Grid2DLayout::new(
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
            let vp = Viewport2D::new(
                Px16Sum::from_px_u64(500_000),
                Px16Sum::from_px_u64(1_600_000),
                Px16::from_px_u32(1000),
                Px16::from_px_u32(700),
                2,
                1,
            );
            let mut body: Vec<PlacedCell> = Vec::with_capacity(1024);
            let mut frozen: Vec<PlacedCell> = Vec::with_capacity(256);
            grid2d_group.bench_function("100k_x_10k_frozen", |b| {
                b.iter(|| {
                    let win = grid2d.compute_visible(black_box(&vp), &mut body, &mut frozen);
                    black_box((win.rows.start_index, win.cols.start_index, body.len(), frozen.len()))
                });
            });
        }
        grid2d_group.finish();

        // SliverCoordinator multi-section 100k compute_slice.
        let mut sliver_group = c.benchmark_group("sliver_compute_slice");
        {
            let n = 100_000usize;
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
                    sizes: SizeModel::new(n, Px16::from_px_u32(48)),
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
            let gs = SizeModel::new(n, Px16::from_px_u32(48));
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
            let mut bufs = SliverSliceBuffers::with_capacity(16, 256, 8);
            let grid_mid = coord
                .sliver_offset(4)
                .saturating_add(Px16Sum::from_px_u64(500_000));
            let vp = ViewportGeometry::new(
                grid_mid,
                Px16::from_px_u32(800),
                Px16::from_px_u32(800),
                Px16::from_px_u32(160),
                Px16::from_px_u32(160),
            );
            sliver_group.bench_function("heterogeneous_100k", |b| {
                b.iter(|| {
                    let slice =
                        coord.compute_slice(black_box(&vp), &DefaultSliverCatalogs, &mut bufs);
                    black_box((
                        slice.first_sliver,
                        bufs.items.len(),
                        bufs.sticky_headers.len(),
                    ))
                });
            });
        }
        sliver_group.finish();

        // History prepend (50 individual prepends vs 1 batched prepend(50)) at 100k rows.
        let mut prepend_group = c.benchmark_group("history_prepend_100k");
        let base_tree = {
            let mut t = FenwickSizeTree::new(100_000);
            for j in (0..100_000).step_by(7) {
                t.set_measured(j, Px16::from_px_u32(71));
            }
            t
        };
        let default_est = Px16::from_px_u32(42);
        prepend_group.bench_function("batched_50", |b| {
            b.iter_batched(
                || base_tree.clone(),
                |mut t| {
                    t.prepend(50);
                    black_box(t.total_extent(default_est))
                },
                BatchSize::LargeInput,
            );
        });
        prepend_group.bench_function("individual_50x1", |b| {
            b.iter_batched(
                || base_tree.clone(),
                |mut t| {
                    for _ in 0..50 {
                        t.prepend(1);
                    }
                    black_box(t.total_extent(default_est))
                },
                BatchSize::LargeInput,
            );
        });
        prepend_group.finish();
    }

    criterion_group!(benches, bench_virtual_list);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
