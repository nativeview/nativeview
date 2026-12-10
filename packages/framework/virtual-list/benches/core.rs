//! Criterion latency benchmarks for `nativeview-virtual-list`: N=100 vs N=100,000 slice,
//! measurement update, full fling frame, and slot recycling.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{BenchmarkId, Criterion, criterion_group};
    use nativeview_virtual_list::{
        AnchorConfig, AnchorEngine, IndexCatalog, ItemKey, ItemLoadState, ItemType, LinearLayout,
        LinearLayoutConfig, OverscanConfig, PlacedItem, Px16, Px16Sum, ReconcileTrigger,
        RecycleMode, RecyclePoolConfig, RenderStack, SizeModel, StickyHeaderEngine,
        StickyHeaderPlacement, StickyMode, UserScrollState, VelocityTracker, ViewportGeometry,
        VirtualLayout,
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
                RecycleMode::Recycled(RecyclePoolConfig::default()),
                128,
            );
            stack.register_item_type(ItemType::DEFAULT);
            let sticky = StickyHeaderEngine::new(StickyMode::Push);
            let sticky_indices: Vec<usize> = (0..n).step_by(50).collect();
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
                        &sticky_indices,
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
