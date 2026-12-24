use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_glass::GlassSpec;
use nativeview_glass_tui::register_on;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{register_core_tables, Layout, Position, Visual};

fn bench_glass_tui(c: &mut Criterion) {
    register_core_tables();
    let mut store = NodeStore::new();
    let mut backend = TuiBackend::new(60, 20);
    register_on(&mut backend);
    let mut tx = store.tx();
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(480.0))
        .height(Length::points(320.0));
    tx.edit::<Visual>(NodeId::ROOT)
        .background(Rgba::rgb(30, 60, 140));
    let card = tx.create();
    tx.edit::<Layout>(card)
        .position(Position::Absolute)
        .inset_left(Length::points(40.0))
        .inset_top(Length::points(32.0))
        .width(Length::points(240.0))
        .height(Length::points(128.0));
    GlassSpec::regular().apply_to(&mut tx, card);
    tx.set_children(NodeId::ROOT, &[card]);
    let mut cs = ChangeSet::default();
    tx.commit_into(&mut cs);
    backend.commit(&store, &cs).expect("the TUI backend takes the scene");
    backend.paint_with_store(&store);

    c.bench_function("glass_tui_paint", |b| {
        b.iter(|| {
            backend.paint_with_store(&store);
            black_box(backend.grid().cell_bg_rgba(8, 3));
        });
    });
}

criterion_group!(benches, bench_glass_tui);
criterion_main!(benches);
