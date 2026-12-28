//! Criterion benchmark for `GpuCanvasTuiSystem` steady-state paint over a warm `TuiBackend`.

use std::hint::black_box;
use std::sync::Arc;

use criterion::{criterion_group, criterion_main, Criterion};
use nativeview_backend_tui::TuiBackend;
use nativeview_engine::StoreBackend;
use nativeview_gpu_canvas::{cpu_rgba_lease, GpuSurface, GpuSurfaceFrameHub};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore};
use nativeview_tables::tables::Layout;

fn bench_gpu_canvas_tui_paint(c: &mut Criterion) {
    let hub = Arc::new(GpuSurfaceFrameHub::new());
    let lease = cpu_rgba_lease(1, 32, 24, 1, [60u8, 170, 230, 255].repeat(32 * 24))
        .expect("lease");
    hub.publish_surface(1, lease);

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    {
        let mut tx = store.tx();
        tx.edit::<Layout>(NodeId::ROOT)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(12.0 * 16.0));
        let node = tx.create();
        tx.set_children(NodeId::ROOT, &[node]);
        tx.edit::<Layout>(node)
            .width(Length::points(32.0 * 8.0))
            .height(Length::points(12.0 * 16.0));
        tx.edit::<GpuSurface>(node).surface_id(nativeview_gpu_canvas::GpuSurfaceId(1)).frame_rev(1);
        tx.commit_into(&mut changes);
    }

    let mut backend = TuiBackend::new(32, 12);
    nativeview_gpu_canvas_tui::register_on_with_hub(&mut backend, hub);
    backend.commit(&store, &changes).expect("commit");
    backend.paint_with_store(&store);

    c.bench_function("gpu_canvas_tui_paint_warm", |b| {
        b.iter(|| {
            backend.paint_with_store(black_box(&store));
            black_box(backend.grid().width());
        });
    });
}

criterion_group!(benches, bench_gpu_canvas_tui_paint);
criterion_main!(benches);
