//! Criterion benchmark for `nativeview-charts-svg` vector chart rendering.

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_charts::{
    ChartColorSlot, ChartKind, ChartPalette, ChartSeries, ChartSpec, render_standalone_svg,
};

fn bench_chart_svg(c: &mut Criterion) {
    let spec = ChartSpec::new(ChartKind::Line)
        .series(ChartSeries::from_ys(
            "Revenue",
            ChartColorSlot::Series0,
            [12.0, 18.5, 24.0, 21.0, 31.5, 38.0],
        ))
        .series(ChartSeries::from_ys(
            "Cost",
            ChartColorSlot::Series1,
            [8.0, 10.0, 12.5, 13.0, 15.0, 16.5],
        ));
    let palette = ChartPalette::default();
    c.bench_function("charts_svg/render_standalone_svg", |b| {
        b.iter(|| {
            black_box(render_standalone_svg(
                black_box(&spec),
                black_box(&palette),
                320.0,
                180.0,
            ))
        })
    });
}

criterion_group!(benches, bench_chart_svg);
criterion_main!(benches);
