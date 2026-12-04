use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_backend_skia::{CpuSkiaSurface, PluginCanvas, SkiaTableSystem};
use nativeview_charts::{
    AxisFormat, ChartColorSlot, ChartPalette, ChartRow, ChartSeries, ChartSpec,
    ChartTreemapGroup, ChartTreemapItem,
};
use nativeview_charts_skia::ChartSkiaSystem;
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

fn bench_charts_skia(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let line_n = tx.create();
    let tree_n = tx.create();
    tx.set_children(NodeId::ROOT, &[line_n, tree_n]);
    ChartRow::write(
        &mut tx,
        line_n,
        &ChartRow {
            spec: ChartSpec::line()
                .y_format(AxisFormat::Percent)
                .x_labels(["W1", "W2", "W3", "W4", "W5", "W6"])
                .series(ChartSeries::from_ys("L2", ChartColorSlot::Series0, [20.0, 35.0, 50.0, 62.0, 74.0, 88.0])),
            palette: ChartPalette::DEFAULT_DARK,
            title: "Line".to_owned(),
            aria_label: "Line".to_owned(),
            selected: None,
        },
    );
    ChartRow::write(
        &mut tx,
        tree_n,
        &ChartRow {
            spec: ChartSpec::treemap().treemap_group(
                ChartTreemapGroup::new("Core", ChartColorSlot::Series0).items(vec![
                    ChartTreemapItem::new("store", 100.0, ChartColorSlot::Series1).detail("L2"),
                    ChartTreemapItem::new("layout", 60.0, ChartColorSlot::Series1).detail("L2"),
                    ChartTreemapItem::new("proto", 30.0, ChartColorSlot::Series2).hatched(true),
                ]),
            ),
            palette: ChartPalette::DEFAULT_DARK,
            title: "Treemap".to_owned(),
            aria_label: "Treemap".to_owned(),
            selected: None,
        },
    );
    tx.commit_into(&mut ChangeSet::default());

    let mut surf = CpuSkiaSurface::new_with_scale(640, 320, 1.0).expect("cpu surface");
    c.bench_function("charts_skia_paint_line", |b| {
        b.iter(|| {
            let target = PluginCanvas::new(surf.canvas(), 640.0, 320.0, Rgba::WHITE);
            black_box(ChartSkiaSystem.paint(black_box(&store), line_n, &target))
        });
    });
    c.bench_function("charts_skia_paint_treemap", |b| {
        b.iter(|| {
            let target = PluginCanvas::new(surf.canvas(), 640.0, 320.0, Rgba::WHITE);
            black_box(ChartSkiaSystem.paint(black_box(&store), tree_n, &target))
        });
    });
}

criterion_group!(benches, bench_charts_skia);
criterion_main!(benches);
