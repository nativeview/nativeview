use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_interop::{
    compute_flyout_placement, snap_rect_to_scale, BarEdge, FlyoutEdge, ToggleDebounce, WindowRect,
    DEFAULT_FLYOUT_ANCHOR_GAP_PX, DEFAULT_FLYOUT_SCREEN_MARGIN_PX, DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS,
};

fn bench_flyout_geometry(c: &mut Criterion) {
    let work = WindowRect::new(-1920.0, 25.0, 1920.0, 1055.0);
    let anchor = WindowRect::new(-120.0, 0.0, 28.0, 25.0);

    c.bench_function("flyout/compute_placement_and_snap", |b| {
        b.iter(|| {
            let placed = compute_flyout_placement(
                black_box(anchor),
                black_box(340.0),
                black_box(480.0),
                black_box(work),
                black_box(FlyoutEdge::Auto),
                black_box(BarEdge::Top),
                DEFAULT_FLYOUT_ANCHOR_GAP_PX,
                DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
            );
            black_box(snap_rect_to_scale(placed.rect, black_box(work), black_box(2.0)))
        });
    });

    c.bench_function("flyout/toggle_debounce_cycle", |b| {
        let mut td = ToggleDebounce::new(DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS);
        let mut ts = 1_000_000_000u64;
        b.iter(|| {
            ts = ts.wrapping_add(1_000_000_000);
            td.record_dismissal(black_box(ts), Some(anchor));
            black_box(td.should_suppress_and_consume(
                black_box(ts + 50_000_000),
                Some((-110.0, 12.0)),
            ))
        });
    });
}

criterion_group!(benches, bench_flyout_geometry);
criterion_main!(benches);
