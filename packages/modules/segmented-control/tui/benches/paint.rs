//! Criterion benchmark for `SegmentedControlTuiSystem` paint over a warm `TuiBackend`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_segmented_control::{
    SegmentIndex, SegmentOptionItem, SegmentedControl, SegmentedOptions,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};

fn bench_segmented_control_tui_paint(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(36.0 * 8.0))
            .height(Length::points(12.0 * 16.0));
        let opts = SegmentedOptions::new(vec![
            SegmentOptionItem::new("a", "List"),
            SegmentOptionItem::new("b", "Grid"),
            SegmentOptionItem::new("c", "Board"),
        ]);
        let mut ids = Vec::new();
        for i in 0..6 {
            let id = tx.create();
            tx.edit::<SegmentedControl>(id).selected_index(SegmentIndex(i % 3));
            tx.set_resource(id, SegmentedControl::OPTIONS, Some(&opts));
            ids.push(id);
        }
        tx.set_children(NodeId::ROOT, &ids);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(36, 12);
    nativeview_segmented_control_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    c.bench_function("segmented_control_tui_paint_6", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.grid().width());
        });
    });
}

criterion_group!(benches, bench_segmented_control_tui_paint);
criterion_main!(benches);
