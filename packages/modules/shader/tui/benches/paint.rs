//! Criterion benchmark for `ShaderTuiSystem` paint over a warm `TuiBackend`.

use std::hint::black_box;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_shader::{ShaderPreset, ShaderView};
use nativeview_shader_tui::ShaderTuiSystem;
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

fn bench_shader_tui_paint(c: &mut Criterion) {
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(20.0 * 8.0))
            .height(Length::points(8.0 * 16.0));
        let node = ShaderView::preset(ShaderPreset::MeshGradient)
            .time_s(0.5)
            .animate(true)
            .create(&mut tx);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(16.0 * 8.0))
            .height(Length::points(6.0 * 16.0));
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(20, 8);
    backend.register_table_system(ShaderTuiSystem::new());
    backend.commit(&store, &changes).expect("commit");

    c.bench_function("shader_tui_paint_animated_cpu", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.grid().width());
        });
    });
}

criterion_group!(benches, bench_shader_tui_paint);
criterion_main!(benches);
