//! Criterion benchmark for `ChartsTuiSystem` steady-state paint over a warm `TuiBackend`.

use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_charts::{AxisFormat, Chart, ChartColorSlot, ChartPalette, ChartSeries, ChartSpec};
use nativeview_charts_tui::ChartsTuiCache;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

fn bench_charts_tui_paint(c: &mut Criterion) {
    let spec = ChartSpec::bar()
        .show_grid(true)
        .show_axes(true)
        .show_legend(true)
        .y_format(AxisFormat::Number)
        .x_labels(["Q1", "Q2", "Q3", "Q4"])
        .series(ChartSeries::from_ys("Rev", ChartColorSlot::Series0, [42.0, 58.0, 71.0, 84.0]))
        .series(ChartSeries::from_ys("Goal", ChartColorSlot::Series1, [40.0, 55.0, 65.0, 80.0]));

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(48.0 * 8.0))
            .height(Length::points(14.0 * 16.0));
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(48.0 * 8.0))
            .height(Length::points(14.0 * 16.0));
        tx.edit::<Chart>(node)
            .spec(Some(&spec))
            .palette(Some(&ChartPalette::DEFAULT_DARK))
            .title("Bench");
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(48, 14);
    nativeview_charts_tui::register_on_with_cache(
        &mut backend,
        Arc::new(ChartsTuiCache::new(16, 4 * 1024 * 1024)),
    );
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    c.bench_function("charts_tui_paint_warm", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.grid().width());
        });
    });
}

criterion_group!(benches, bench_charts_tui_paint);
criterion_main!(benches);
