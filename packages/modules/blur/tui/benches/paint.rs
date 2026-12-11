//! Criterion benchmark for `BlurTuiSystem` steady-state backdrop blur over a warm `TuiBackend`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_blur::{BlurMaterial, BlurSurface};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Position, Visual};

fn bench_blur_tui_paint(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(12.0 * 16.0));
        let bg = tx.create();
        tx.edit::<Layout>(bg)
            .position(Position::Absolute)
            .inset_left(Length::points(0.0))
            .inset_top(Length::points(0.0))
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(12.0 * 16.0));
        tx.edit::<Visual>(bg).background(Rgba::rgb(48, 120, 210));
        let blur = tx.create();
        tx.edit::<Layout>(blur)
            .position(Position::Absolute)
            .inset_left(Length::points(4.0 * 8.0))
            .inset_top(Length::points(2.0 * 16.0))
            .width(Length::points(24.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        tx.edit::<BlurSurface>(blur)
            .material(BlurMaterial::Regular)
            .intensity(0.9)
            .tint(Some(Rgba::new(255, 255, 255, 32)));
        tx.set_children(NodeId::ROOT, &[bg, blur]);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(32, 12);
    nativeview_blur_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    c.bench_function("blur_tui_paint_warm", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.grid().width());
        });
    });
}

criterion_group!(benches, bench_blur_tui_paint);
criterion_main!(benches);
