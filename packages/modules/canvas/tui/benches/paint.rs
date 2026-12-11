//! Criterion benchmark for `CanvasTuiSystem` steady-state paint over a warm `TuiBackend`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_abi::ColorRgba;
use nativeview_backend_tui::TuiBackend;
use nativeview_canvas::{Canvas, DrawListRecorder};
use nativeview_engine::StoreBackend;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

fn bench_canvas_tui_paint(c: &mut Criterion) {
    let mut rec = DrawListRecorder::new();
    rec.clear(ColorRgba::rgb(15, 23, 42))
        .fill_rounded_rect(8.0, 8.0, 120.0, 64.0, 10.0, ColorRgba::rgb(37, 99, 235))
        .stroke_polyline(
            &[(12.0, 60.0), (68.0, 20.0), (124.0, 48.0)],
            2.5,
            ColorRgba::WHITE,
        );
    let dl = rec.finish();

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(18.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        tx.edit::<Canvas>(node)
            .draw_list_ephemeral(&dl)
            .generation(1);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(20, 8);
    nativeview_canvas_tui::register_on(&mut backend);
    backend.commit(&store, &changes).expect("commit");

    c.bench_function("canvas_tui_paint_warm", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.grid().width());
        });
    });
}

criterion_group!(benches, bench_canvas_tui_paint);
criterion_main!(benches);
