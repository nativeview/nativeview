//! Criterion benchmark for `SelectTuiSystem` paint over a warm `TuiBackend`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_select::{SelectIndex, SelectOptionItem, SelectOptions, SelectValue};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};

fn bench_select_tui_paint(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(48.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        let mut ids = Vec::new();
        for i in 0..4 {
            let id = tx.create();
            SelectValue {
                options: Some(SelectOptions::new(vec![
                    SelectOptionItem::new("us", "United States"),
                    SelectOptionItem::new("de", "Germany"),
                    SelectOptionItem::new("jp", "Japan"),
                ])),
                selected_index: SelectIndex(i % 3),
                placeholder: "Select...".into(),
                sizing_labels: String::new(),
                disabled: i == 3,
                label: format!("Select {i}"),
                tint: None,
            }
            .write(&mut tx, id);
            ids.push(id);
        }
        tx.set_children(NodeId::ROOT, &ids);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(48, 8);
    nativeview_select_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    c.bench_function("select_tui_paint_4", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.grid().width());
        });
    });
}

criterion_group!(benches, bench_select_tui_paint);
criterion_main!(benches);
