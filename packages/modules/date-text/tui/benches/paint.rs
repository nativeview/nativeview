//! Criterion benchmark for `DateTextTuiSystem` paint over a warm `TuiBackend`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_date_text::{DateTextMode, DateTextValue, RelativeTimestampStyle};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::{FlexDirection, Layout};

fn bench_date_text_tui_paint(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .flex_direction(FlexDirection::Column)
            .width(Length::points(80.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        let modes = [
            (1_000, 1_095, DateTextMode::BoundedCountdown),
            (1_000, 0, DateTextMode::Timer),
            (0, 1_030 + 135 * 60, DateTextMode::Relative),
            (0, 1_030 - 300, DateTextMode::Offset),
            (0, 1_709_215_509, DateTextMode::Time),
            (0, 1_709_215_509, DateTextMode::Date),
        ];
        let mut ids = Vec::with_capacity(modes.len());
        for (start, target, mode) in modes {
            let id = tx.create();
            DateTextValue {
                start_epoch_s: start,
                target_epoch_s: target,
                mode,
                relative_style: RelativeTimestampStyle::Compact,
                fallback: String::new(),
                time_zone: String::new(),
                locale: String::new(),
            }
            .write(&mut tx, id);
            ids.push(id);
        }
        tx.set_children(NodeId::ROOT, &ids);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(80, 8);
    nativeview_date_text_tui::register_on_with_fixed_now(&mut backend, 1_030);
    backend.commit(&store, &changes).expect("commit");

    c.bench_function("date_text_tui_paint_6", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.grid().width());
        });
    });
}

criterion_group!(benches, bench_date_text_tui_paint);
criterion_main!(benches);
