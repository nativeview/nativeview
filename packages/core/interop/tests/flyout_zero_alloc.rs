//! Per-thread `CountingAlloc` zero-allocation guard for `compute_flyout_placement`,
//! `compute_flyout_rect`, `snap_rect_to_scale`, and `ToggleDebounce`
//! (`[INV:popover-dismiss-deterministic]`, `[INV:bench-and-alloc-guards]`).

use std::hint::black_box;

use nativeview_interop::{
    compute_flyout_placement, compute_flyout_rect, snap_rect_to_scale, BarEdge, FlyoutEdge,
    ToggleDebounce, WindowRect, DEFAULT_FLYOUT_ANCHOR_GAP_PX, DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
    DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS,
};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn flyout_geometry_and_toggle_debounce_are_zero_alloc() {
    let (_, probe) = count_allocs(|| black_box(Box::new(1u8)));
    assert!(
        probe >= 1,
        "CountingAlloc positive control must observe >= 1 allocation"
    );

    let works = [
        WindowRect::new(0.0, 25.0, 1440.0, 875.0),
        WindowRect::new(-1920.0, 0.0, 1920.0, 1032.0),
        WindowRect::new(0.0, -1080.0, 2560.0, 1080.0),
    ];
    let anchors = [
        WindowRect::new(1380.0, 0.0, 28.0, 25.0),
        WindowRect::new(-100.0, 1032.0, 32.0, 48.0),
        WindowRect::new(2400.0, -50.0, 24.0, 24.0),
    ];
    let edges = [
        FlyoutEdge::Auto,
        FlyoutEdge::Top,
        FlyoutEdge::Bottom,
        FlyoutEdge::Left,
        FlyoutEdge::Right,
    ];
    let bars = [
        BarEdge::Top,
        BarEdge::Bottom,
        BarEdge::Left,
        BarEdge::Right,
        BarEdge::Unknown,
    ];

    let mut debounce = ToggleDebounce::new(DEFAULT_TRAY_TOGGLE_DEBOUNCE_MS);

    let (_, allocs) = count_allocs(|| {
        for i in 0..256usize {
            let work = works[i % works.len()];
            let anchor = anchors[i % anchors.len()];
            let edge = edges[i % edges.len()];
            let bar = bars[(i / 5) % bars.len()];
            let placed = compute_flyout_placement(
                black_box(anchor),
                black_box(340.0),
                black_box(480.0),
                black_box(work),
                black_box(edge),
                black_box(bar),
                DEFAULT_FLYOUT_ANCHOR_GAP_PX,
                DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
            );
            let snapped = snap_rect_to_scale(black_box(placed.rect), black_box(work), black_box(2.0));
            let direct = compute_flyout_rect(
                black_box(anchor),
                320.0,
                400.0,
                black_box(work),
                edge,
                bar,
                DEFAULT_FLYOUT_ANCHOR_GAP_PX,
                DEFAULT_FLYOUT_SCREEN_MARGIN_PX,
            );
            black_box((snapped, direct));

            let t0 = (i as u64) * 1_000_000_000;
            debounce.record_dismissal(t0, Some(anchor));
            black_box(debounce.should_suppress_reopen(
                t0 + 50_000_000,
                Some((anchor.x + 4.0, anchor.y + 4.0)),
            ));
            black_box(debounce.should_suppress_and_consume(t0 + 50_000_000, None));
            debounce.clear();
        }
    });

    assert_eq!(
        allocs, 0,
        "compute_flyout_placement / snap_rect_to_scale / ToggleDebounce hot path must perform 0 heap allocations, saw {allocs}"
    );
}
