//! Criterion benchmark for `ColorPickerTuiSystem` paint over a warm `TuiBackend`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_color_picker::ColorPickerValue;
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Accessibility, AriaTriState, FlexDirection, Layout};

fn bench_color_picker_tui_paint(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(30.0 * 8.0))
            .height(Length::points(10.0 * 16.0));

        let compact = tx.create();
        ColorPickerValue {
            value: Rgba::rgb(0x3B, 0x82, 0xF6),
            supports_alpha: false,
            disabled: false,
            label: "Accent".into(),
            tint: None,
        }
        .write(&mut tx, compact);

        let palette = tx.create();
        tx.edit::<Accessibility>(palette)
            .expanded(Some(AriaTriState::True));
        ColorPickerValue {
            value: Rgba::rgb(0xEF, 0x44, 0x44),
            supports_alpha: false,
            disabled: false,
            label: "Palette".into(),
            tint: None,
        }
        .write(&mut tx, palette);

        tx.set_children(NodeId::ROOT, &[compact, palette]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(30, 10);
    nativeview_color_picker_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    c.bench_function("color_picker_tui_paint_trigger_and_palette", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.grid().width());
        });
    });
}

criterion_group!(benches, bench_color_picker_tui_paint);
criterion_main!(benches);
