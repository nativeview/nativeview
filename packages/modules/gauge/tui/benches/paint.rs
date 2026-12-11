//! Criterion benchmark for `GaugeTuiSystem` steady-state paint over a warm `TuiBackend`.

use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_gauge::{GaugeStyle, GaugeValue};
use nativeview_gauge_tui::GaugeTuiCache;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::Layout;

fn bench_gauge_tui_paint(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(5.0 * 16.0));
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(5.0 * 16.0));
        GaugeValue {
            value: 72.0,
            min: 0.0,
            max: 100.0,
            style: GaugeStyle::CircularCapacity,
            label: "Battery".to_owned(),
            value_text: "72%".to_owned(),
            tint: Some(Rgba::rgb(52, 199, 89)),
        }
        .write(&mut tx, node);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(20, 5);
    nativeview_gauge_tui::register_on_with_cache(
        &mut backend,
        Arc::new(GaugeTuiCache::new(16, 1024 * 1024)),
    );
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    c.bench_function("gauge_tui_paint_warm", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.grid().width());
        });
    });
}

criterion_group!(benches, bench_gauge_tui_paint);
criterion_main!(benches);
