//! Zero-allocation steady-state verification for [`LiveChartRing`] streaming updates,
//! flat-resource encoding, and `ChartSpec::write_words_reuse` guarded by [`CountingAlloc`].

use nativeview_charts::{
    AxisFormat, AxisScale, ChartColorSlot, ChartKind, ChartSeries, ChartSpec, LiveChartConfig,
    LiveChartRing,
};
use nativeview_store::{FlatResource, ValidatedWords};
use nativeview_test_support::count_allocs;

nativeview_test_support::install_counting_allocator!();

#[test]
fn live_chart_ring_steady_state_push_update_and_encode_allocate_zero_bytes() {
    // Positive control: prove CountingAlloc catches real heap allocations.
    let (_, probe) = count_allocs(|| {
        let v = vec![1u32; 32];
        std::hint::black_box(&v);
    });
    assert!(probe > 0, "CountingAlloc positive control must observe allocations");

    let mut ring = LiveChartRing::with_capacity(64);
    for i in 0..64 {
        assert!(ring.push(100.0 + (i as f32 * 0.5).sin() * 12.0));
    }

    let cfg = LiveChartConfig {
        kind: ChartKind::Area,
        series_name: "BTC/USD",
        color_slot: ChartColorSlot::Series0,
        show_grid: true,
        show_axes: true,
        show_crosshair: true,
        area_fill: true,
        dashed: false,
        smooth: true,
        y_scale: AxisScale::Linear,
        y_format: AxisFormat::Number,
        y_min: None,
        y_max: None,
    };

    // Pre-size word buffer once before steady state.
    let mut words = Vec::with_capacity(512);
    assert!(ring.encode_spec_into(&cfg, &mut words));
    assert!(ChartSpec::validate(&words), "encoded live buffer must pass FlatResource::validate");

    // Pre-warm a mutable ChartSpec for in-place sync_into_spec verification.
    let mut spec = ChartSpec::area().series(ChartSeries::new("BTC/USD", ChartColorSlot::Series0));
    ring.sync_into_spec(&mut spec, 0);
    let mut spec_words = Vec::with_capacity(512);
    assert!(spec.write_words_reuse(&mut spec_words));

    // Steady state: 256 streaming ticks (push + live head update + y_bounds + direct flat encode +
    // in-place sync_into_spec + write_words_reuse) must perform 0 heap allocations.
    let (_, steady_allocs) = count_allocs(|| {
        for tick in 0..256u32 {
            let v = 100.0 + ((tick as f32) * 0.2).sin() * 18.0;
            assert!(ring.push(v));
            assert!(ring.update_last(v + 0.25));
            let bounds = ring.y_bounds().expect("non-empty bounds");
            std::hint::black_box(bounds);
            assert!(ring.encode_spec_into(&cfg, &mut words));
            ring.sync_into_spec(&mut spec, 0);
            assert!(spec.write_words_reuse(&mut spec_words));
        }
    });
    assert_eq!(
        steady_allocs, 0,
        "LiveChartRing steady-state push/update/encode/sync must allocate 0 bytes"
    );

    // Verify encoded buffer roundtrips cleanly into ChartSpecView.
    let vw = ValidatedWords::<ChartSpec>::try_new(&words).expect("valid live words");
    let decoded = ChartSpec::view(vw).to_owned();
    assert_eq!(decoded.kind, ChartKind::Area);
    assert_eq!(decoded.series.len(), 1);
    assert_eq!(decoded.series[0].name, "BTC/USD");
    assert!(decoded.series[0].smooth);
    assert_eq!(decoded.series[0].points.len(), 64);

    // Reject NaN/Inf cleanly without corrupting ring length.
    let before = ring.get(63).unwrap();
    assert!(!ring.push(f32::NAN));
    assert!(!ring.push(f32::INFINITY));
    assert!(!ring.update_last(f32::NAN));
    assert_eq!(ring.get(63).unwrap(), before);
}

#[test]
fn cached_hit_test_and_monotone_cubic_with_scratch_allocate_zero_bytes_in_steady_state() {
    use nativeview_charts::{
        ChartHitCache, CubicScratch, compute_monotone_cubic_with_scratch, hit_test_chart_cached,
    };

    let spec = ChartSpec::composed()
        .x_labels(["Q1", "Q2", "Q3", "Q4"])
        .series(
            ChartSeries::from_ys("Bars", ChartColorSlot::Series0, [20.0, 50.0, 80.0, 40.0])
                .as_bar(),
        )
        .series(
            ChartSeries::from_ys("Line", ChartColorSlot::Series1, [10.0, 35.0, 60.0, 90.0])
                .as_line()
                .secondary_axis(true),
        );

    let mut cache = ChartHitCache::default();
    let _ = hit_test_chart_cached(&spec, 640.0, 240.0, 120.0, 100.0, &mut cache);

    let pts = [(0.0f32, 10.0), (100.0, 40.0), (200.0, 25.0), (300.0, 80.0)];
    let mut scratch = CubicScratch::default();
    let mut segs = Vec::with_capacity(8);
    compute_monotone_cubic_with_scratch(&pts, &mut scratch, &mut segs);

    let (_, allocs) = count_allocs(|| {
        for i in 0..100 {
            let x = 80.0 + (i as f32) * 4.5;
            let hit = hit_test_chart_cached(&spec, 640.0, 240.0, x, 110.0, &mut cache);
            std::hint::black_box(hit);
            compute_monotone_cubic_with_scratch(&pts, &mut scratch, &mut segs);
        }
    });
    assert_eq!(
        allocs, 0,
        "steady-state cached hit-test + monotone cubic scratch must allocate 0 bytes"
    );
}
