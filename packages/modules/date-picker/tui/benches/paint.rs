//! Criterion benchmark for `DatePickerTuiSystem` paint over a warm `TuiBackend`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_date_picker::{pack_date, DatePickerValue, DATE_NONE};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{Accessibility, AriaTriState, FlexDirection, Layout};

fn bench_date_picker_tui_paint(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(13.0 * 16.0));

        let compact = tx.create();
        DatePickerValue {
            value: pack_date(2026, 12, 11).expect("valid date"),
            min: DATE_NONE,
            max: DATE_NONE,
            disabled: false,
            placeholder: "".into(),
            label: "Start".into(),
            tint: None,
        }
        .write(&mut tx, compact);

        let calendar = tx.create();
        tx.edit::<Accessibility>(calendar)
            .expanded(Some(AriaTriState::True));
        DatePickerValue {
            value: pack_date(2026, 12, 11).expect("valid date"),
            min: pack_date(2026, 12, 1).expect("valid min"),
            max: pack_date(2026, 12, 31).expect("valid max"),
            disabled: false,
            placeholder: "".into(),
            label: "Calendar".into(),
            tint: None,
        }
        .write(&mut tx, calendar);

        tx.set_children(NodeId::ROOT, &[compact, calendar]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(32, 13);
    nativeview_date_picker_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    c.bench_function("date_picker_tui_paint_trigger_and_calendar", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.grid().width());
        });
    });
}

criterion_group!(benches, bench_date_picker_tui_paint);
criterion_main!(benches);
