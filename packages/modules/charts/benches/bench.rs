use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_charts::{
    AxisFormat, ChartColorSlot, ChartPalette, ChartReferenceLine, ChartSeries, ChartSpec,
    ChartTreemapGroup, ChartTreemapItem, TreemapWeighting, render_standalone_svg,
    write_web_svg_inner,
};
use nativeview_store::FlatResource;

fn sample_line_spec() -> ChartSpec {
    ChartSpec::line()
        .show_legend(true)
        .y_format(AxisFormat::DurationNs)
        .x_labels((0..24).map(|i| format!("D{i}")))
        .series(ChartSeries::from_ys(
            "P50",
            ChartColorSlot::Series0,
            (0..24).map(|i| 400_000.0 + (i as f32) * 18_000.0),
        ))
        .series(ChartSeries::from_ys(
            "P99",
            ChartColorSlot::Series2,
            (0..24).map(|i| 1_100_000.0 + (i as f32) * 35_000.0),
        ))
        .reference_line(ChartReferenceLine::y_threshold(2_000_000.0, "2ms"))
}

fn sample_treemap_spec() -> ChartSpec {
    ChartSpec::treemap()
        .weighting(TreemapWeighting::Sqrt)
        .treemap_group(ChartTreemapGroup::new("Core", ChartColorSlot::Series0).items(vec![
            ChartTreemapItem::new("store", 120.0, ChartColorSlot::Series1).detail("L2"),
            ChartTreemapItem::new("layout", 90.0, ChartColorSlot::Series1).detail("L2"),
            ChartTreemapItem::new("runtime", 85.0, ChartColorSlot::Series1).detail("L2"),
            ChartTreemapItem::new("codegen", 70.0, ChartColorSlot::Series1).detail("L2"),
        ]))
        .treemap_group(ChartTreemapGroup::new("Modules", ChartColorSlot::Series3).items(vec![
            ChartTreemapItem::new("charts", 60.0, ChartColorSlot::Series0).detail("L2"),
            ChartTreemapItem::new("camera", 55.0, ChartColorSlot::Series1).detail("L2"),
            ChartTreemapItem::new("svg", 40.0, ChartColorSlot::Series1).detail("L2"),
            ChartTreemapItem::new("gauge", 25.0, ChartColorSlot::Series2).hatched(true),
        ]))
}

fn bench_charts(c: &mut Criterion) {
    let line = sample_line_spec();
    let treemap = sample_treemap_spec();
    let palette = ChartPalette::DEFAULT_DARK;

    let mut words = Vec::new();
    line.write_words(&mut words);

    c.bench_function("charts_flat_validate_line", |b| {
        b.iter(|| black_box(ChartSpec::validate(black_box(&words))));
    });
    c.bench_function("charts_standalone_svg_line", |b| {
        b.iter(|| black_box(render_standalone_svg(black_box(&line), black_box(&palette), 640.0, 280.0)));
    });
    c.bench_function("charts_web_svg_treemap", |b| {
        let mut out = String::with_capacity(4096);
        b.iter(|| {
            out.clear();
            write_web_svg_inner(black_box(&treemap), "Tree", "Treemap", 640.0, 360.0, &mut out);
            black_box(out.len())
        });
    });
}

criterion_group!(benches, bench_charts);
criterion_main!(benches);
