//! Criterion benchmark for `SliderTuiSystem` paint over a warm `TuiBackend`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_slider::SliderValue;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};

fn bench_slider_tui_paint(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(12.0 * 16.0));
        let mut ids = Vec::new();
        for i in 0..8 {
            let id = tx.create();
            SliderValue {
                value: (i as f32) * 12.5,
                min: 0.0,
                max: 100.0,
                disabled: i == 7,
                ..Default::default()
            }
            .write(&mut tx, id);
            ids.push(id);
        }
        tx.set_children(NodeId::ROOT, &ids);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(32, 12);
    nativeview_slider_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    c.bench_function("slider_tui_paint_8", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.grid().width());
        });
    });
}

criterion_group!(benches, bench_slider_tui_paint);
criterion_main!(benches);
