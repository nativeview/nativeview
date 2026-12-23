//! Standalone zero-allocation verification for every steady-state hot path at N = 100,000.

nativeview_test_support::install_counting_allocator!();

use nativeview_test_support::measure_process_allocs;
use nativeview_virtual_list::{
    AnchorConfig, AnchorEngine, CoordMapper, EdgeLatch, EdgeLatchConfig, FenwickSizeTree,
    IndexCatalog, ItemKey, ItemLoadState, ItemType, LinearLayout, LinearLayoutConfig,
    NavDirection, OverscanConfig, PlacedItem, PrefetchConfig, Px16, Px16Sum, ReconcileTrigger,
    RecycleMode, RecyclePoolConfig, RenderStack, ScrollAlign, SizeModel, StickyHeaderEngine,
    StickyHeaderPlacement, StickyMode, StickySpec, UserScrollState, VelocityTracker,
    ViewabilityConfig, ViewabilityEvent, ViewabilityTracker, ViewportGeometry, VirtualLayout,
};

#[test]
fn hot_paths_perform_zero_heap_allocations_at_100k() {
    const N: usize = 100_000;
    let est = Px16::from_px_u32(48);

    // 1. FenwickSizeTree queries and measurement updates.
    let mut tree = FenwickSizeTree::new(N);
    let (_, stats_fenwick) = measure_process_allocs(|| {
        for i in 0..200 {
            let idx = (i * 499) % N;
            tree.set_measured(idx, Px16::from_px_u32(40 + (i as u32 % 40)));
            let _ = tree.total_extent(est);
            let _ = tree.prefix_sum(idx, est);
            let _ = tree.lower_bound_with_offset(Px16Sum::from_px_u64(idx as u64 * 48), est);
            let _ = tree.lower_bound_with_gap(
                Px16Sum::from_px_u64(idx as u64 * 56),
                est,
                Px16::from_px_u32(8),
            );
        }
    });
    assert_eq!(
        stats_fenwick.allocs, 0,
        "FenwickSizeTree hot path allocated: {stats_fenwick:?}"
    );

    // 1b. FenwickSizeTree queries & updates AFTER prepends (non-empty `front` + `back`).
    tree.prepend(256);
    let (_, stats_fenwick_prepended) = measure_process_allocs(|| {
        let len = tree.len();
        for i in 0..200 {
            let idx = if i % 2 == 0 { i % 256 } else { (256 + i * 499) % len };
            tree.set_measured(idx, Px16::from_px_u32(40 + (i as u32 % 40)));
            let _ = tree.total_extent(est);
            let _ = tree.prefix_sum(idx, est);
            let _ = tree.lower_bound_with_offset(Px16Sum::from_px_u64(idx as u64 * 48), est);
            let _ = tree.lower_bound_with_gap(
                Px16Sum::from_px_u64(idx as u64 * 56),
                est,
                Px16::from_px_u32(8),
            );
        }
    });
    assert_eq!(
        stats_fenwick_prepended.allocs, 0,
        "FenwickSizeTree post-prepend hot path allocated: {stats_fenwick_prepended:?}"
    );

    // 2. SizeModel measurement + LinearLayout compute_visible + AnchorEngine reconcile.
    let mut sizes = SizeModel::new(N, est);
    let layout = LinearLayout::new(LinearLayoutConfig {
        gap_px16: Px16::from_px_u32(8),
        padding_start_px16: Px16::from_px_u32(16),
        padding_end_px16: Px16::from_px_u32(16),
        ..LinearLayoutConfig::default()
    });
    let catalog = IndexCatalog::new(N);
    let mut visible: Vec<PlacedItem> = Vec::with_capacity(128);
    let mut anchor = AnchorEngine::new(AnchorConfig::default(), Px16::from_px_u32(800));
    let vp_init = ViewportGeometry::new(
        Px16Sum::from_px_u64(250_000),
        Px16::from_px_u32(800),
        Px16::from_px_u32(400),
        Px16::from_px_u32(200),
        Px16::from_px_u32(200),
    );
    layout.compute_visible(&sizes, &catalog, &vp_init, &mut visible);
    anchor.on_user_scroll(UserScrollState::Idle, 250_000 * 16);
    anchor.capture_anchor(&visible);

    let (_, stats_layout_anchor) = measure_process_allocs(|| {
        for step in 0..200u64 {
            let idx = 5_000 + step as usize;
            sizes.record_measurement(
                idx,
                ItemKey::from_u64(idx as u64),
                ItemType::DEFAULT,
                Px16::from_px_u32(52 + (step as u32 % 24)),
                ItemLoadState::Ready,
            );
            let vp = ViewportGeometry::new(
                Px16Sum::from_px_u64(250_000 + step * 30),
                Px16::from_px_u32(800),
                Px16::from_px_u32(400),
                Px16::from_px_u32(200),
                Px16::from_px_u32(200),
            );
            let _ = layout.compute_visible(&sizes, &catalog, &vp, &mut visible);
            let _ = layout.scroll_target_for_index(
                idx,
                ScrollAlign::Center,
                &sizes,
                Px16::from_px_u32(800),
                vp.scroll_offset_px16,
            );
            let _ = layout.navigate(idx, NavDirection::PageDown, &sizes, Px16::from_px_u32(800));
            anchor.capture_anchor(&visible);
            let _ = anchor.reconcile(
                &layout,
                &sizes,
                ReconcileTrigger::Measurement,
                step * 16,
                |k, _| usize::try_from(k.raw()).ok().filter(|&i| i < N),
            );
        }
    });
    assert_eq!(
        stats_layout_anchor.allocs, 0,
        "SizeModel/LinearLayout/AnchorEngine hot path allocated: {stats_layout_anchor:?}"
    );

    // 3. VelocityTracker, CoordMapper, EdgeLatch, ViewabilityTracker.
    let mut vel = VelocityTracker::new();
    let mut mapper = CoordMapper::web_default();
    mapper.update_metrics(Px16Sum::from_px_u64(500_000_000), Px16::from_px_u32(800));
    let mut latch = EdgeLatch::new(EdgeLatchConfig::default());
    let mut viewability = ViewabilityTracker::with_capacity(ViewabilityConfig::default(), 128);
    let mut view_events: Vec<ViewabilityEvent> = Vec::with_capacity(128);
    let ov_cfg = OverscanConfig::default();
    let pf_cfg = PrefetchConfig::default();

    let (_, stats_helpers) = measure_process_allocs(|| {
        for step in 0..200u64 {
            let off = Px16Sum::from_px_u64(250_000 + step * 40);
            vel.record(off, step * 16);
            let _ = vel.overscan_px16(&ov_cfg);
            let _ = vel.prefetch_range(5_000, 5_025, N, &pf_cfg);
            let vis = mapper.logical_to_visual(Px16Sum::from_px_u64(200_000_000 + step * 50));
            let _ = mapper.visual_to_logical(vis);
            let _ = mapper.item_logical_to_visual(Px16Sum::from_px_u64(200_000_100 + step * 50));
            let _ = latch.update(off, Px16::from_px_u32(800), Px16Sum::from_px_u64(5_000_000), N);
            viewability.update(
                &visible,
                off,
                off.saturating_add_px16(Px16::from_px_u32(800)),
                step * 16,
                &mut view_events,
            );
        }
    });
    assert_eq!(
        stats_helpers.allocs, 0,
        "Scroll helpers hot path allocated: {stats_helpers:?}"
    );

    // 4. RenderStack steady-state recycling sync.
    let mut stack = RenderStack::with_capacity(
        RecycleMode::Recycled(RecyclePoolConfig {
            max_pool_size: 64,
            max_per_type: 64,
            ..RecyclePoolConfig::default()
        }),
        128,
    );
    stack.register_item_type(ItemType::DEFAULT);
    // Warm one initial pass so active slots exist.
    stack.sync(&visible);

    let (_, stats_recycle) = measure_process_allocs(|| {
        for step in 0..100u64 {
            let vp = ViewportGeometry::new(
                Px16Sum::from_px_u64(250_000 + step * 60),
                Px16::from_px_u32(800),
                Px16::from_px_u32(400),
                Px16::from_px_u32(160),
                Px16::from_px_u32(160),
            );
            layout.compute_visible(&sizes, &catalog, &vp, &mut visible);
            let _ = stack.sync(&visible);
        }
    });
    assert_eq!(
        stats_recycle.allocs, 0,
        "RenderStack steady-state sync allocated: {stats_recycle:?}"
    );

    // 5. StickyHeaderEngine compute & compute_leveled.
    let sticky_indices: Vec<usize> = (0..N).step_by(100).collect();
    let sticky_specs: Vec<StickySpec> = sticky_indices
        .iter()
        .enumerate()
        .map(|(i, &index)| StickySpec {
            index,
            level: (i % 2) as u16,
        })
        .collect();
    let push_engine = StickyHeaderEngine::new(StickyMode::Push);
    let stack_engine = StickyHeaderEngine::new(StickyMode::Stack { max_depth: 4 });
    let mut sticky_out: Vec<StickyHeaderPlacement> = Vec::with_capacity(8);

    let (_, stats_sticky) = measure_process_allocs(|| {
        for step in 0..200u64 {
            let scroll = Px16Sum::from_px_u64(50_000 + step * 240);
            push_engine.compute(
                &sticky_indices,
                &sizes,
                &catalog,
                Px16::from_px_u32(8),
                Px16::from_px_u32(16),
                scroll,
                &mut sticky_out,
            );
            stack_engine.compute_leveled(
                &sticky_specs,
                &sizes,
                &catalog,
                Px16::from_px_u32(8),
                Px16::from_px_u32(16),
                scroll,
                &mut sticky_out,
            );
        }
    });
    assert_eq!(
        stats_sticky.allocs, 0,
        "StickyHeaderEngine hot path allocated: {stats_sticky:?}"
    );
}
