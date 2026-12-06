//! Criterion micro-benchmarks for `nativeview-progress-skia`: determinate and indeterminate bar painting.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_skia::{PluginCanvas, SkiaTableSystem};
    use nativeview_progress::Progress;
    use nativeview_progress_skia::ProgressSkiaSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
    use skia_safe::surfaces;

    fn bench_progress_skia_paint(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let det = tx.create();
        let indet = tx.create();
        tx.edit::<Progress>(det)
            .value(65.0)
            .total(100.0)
            .tint(Some(Rgba::rgb(0, 122, 255)));
        tx.edit::<Progress>(indet)
            .indeterminate(true)
            .tint(Some(Rgba::rgb(255, 149, 0)));
        tx.set_children(NodeId::ROOT, &[det, indet]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let sys = ProgressSkiaSystem::with_fixed_now(1_700_000_000);
        let mut surface = surfaces::raster_n32_premul((160, 16)).expect("raster surface");
        c.bench_function("progress_skia_paint_determinate_160x16", |b| {
            b.iter(|| {
                let target = PluginCanvas::new(surface.canvas(), 160.0, 16.0, Rgba::WHITE);
                black_box(sys.paint(black_box(&store), black_box(det), &target))
            });
        });
        c.bench_function("progress_skia_paint_indeterminate_160x16", |b| {
            b.iter(|| {
                let target = PluginCanvas::new(surface.canvas(), 160.0, 16.0, Rgba::WHITE);
                black_box(sys.paint(black_box(&store), black_box(indet), &target))
            });
        });
    }

    criterion_group!(benches, bench_progress_skia_paint);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
