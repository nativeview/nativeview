//! Criterion benchmark for `TextInputTuiSystem` paint over a warm `TuiBackend`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Interaction, Layout, Visual};
use nativeview_tables::FocusModality;
use nativeview_text_input::TextInput;

fn bench_text_input_tui_paint(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let mut first_id = NodeId::ROOT;
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(48.0 * 8.0))
            .height(Length::points(24.0 * 16.0));
        let mut ids = Vec::new();
        for i in 0..6 {
            let id = tx.create();
            if i == 0 {
                first_id = id;
            }
            tx.edit::<Interaction>(id).focusable(true);
            tx.edit::<Layout>(id)
                .width(Length::points(40.0 * 8.0))
                .height(Length::points(3.0 * 16.0));
            tx.edit::<Visual>(id).border_width(1.0);
            tx.edit::<TextInput>(id)
                .value(&format!("Field {i}: editing value in terminal"))
                .secure(i == 2);
            ids.push(id);
        }
        tx.set_children(NodeId::ROOT, &ids);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(48, 24);
    nativeview_text_input_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");
    backend.set_focus(&store, Some(first_id), FocusModality::Keyboard);

    c.bench_function("text_input_tui_paint_6", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.hardware_cursor());
        });
    });
}

criterion_group!(benches, bench_text_input_tui_paint);
criterion_main!(benches);
