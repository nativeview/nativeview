//! Criterion benchmark for `ButtonTuiSystem` paint over a warm `TuiBackend`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_button::{ButtonSize, ButtonValue, ButtonVariant};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};

fn bench_button_tui_paint(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Row)
            .width(Length::points(80.0 * 8.0))
            .height(Length::points(4.0 * 16.0));
        let mut ids = Vec::new();
        for i in 0..6 {
            let id = tx.create();
            ButtonValue {
                label: format!("Action {i}"),
                variant: if i % 2 == 0 {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Secondary
                },
                size: ButtonSize::Md,
                ..ButtonValue::default()
            }
            .write(&mut tx, id);
            ids.push(id);
        }
        tx.set_children(NodeId::ROOT, &ids);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(80, 4);
    nativeview_button_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    c.bench_function("button_tui_paint_6", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.grid().width());
        });
    });
}

criterion_group!(benches, bench_button_tui_paint);
criterion_main!(benches);
