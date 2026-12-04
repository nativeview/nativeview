//! Criterion micro-benchmarks for `nativeview-toggle-skia`: standalone switch painting and child-defer
//! fast path.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_skia::{PluginCanvas, SkiaTableSystem};
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
    use nativeview_toggle::Toggle;
    use nativeview_toggle_skia::ToggleSkiaSystem;
    use skia_safe::surfaces;

    fn bench_toggle_skia_paint(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let leaf = tx.create();
        let parent = tx.create();
        let child = tx.create();
        tx.edit::<Toggle>(leaf)
            .checked(true)
            .tint(Some(Rgba::rgb(52, 199, 89)));
        tx.edit::<Toggle>(parent).checked(true);
        tx.set_children(parent, &[child]);
        tx.set_children(NodeId::ROOT, &[leaf, parent]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut surface = surfaces::raster_n32_premul((44, 24)).expect("raster surface");
        c.bench_function("toggle_skia_paint_leaf_44x24", |b| {
            b.iter(|| {
                let target = PluginCanvas::new(surface.canvas(), 44.0, 24.0, Rgba::WHITE);
                black_box(ToggleSkiaSystem.paint(black_box(&store), black_box(leaf), &target))
            });
        });
        c.bench_function("toggle_skia_defer_with_children", |b| {
            b.iter(|| {
                let target = PluginCanvas::new(surface.canvas(), 44.0, 24.0, Rgba::WHITE);
                black_box(ToggleSkiaSystem.paint(black_box(&store), black_box(parent), &target))
            });
        });
    }

    criterion_group!(benches, bench_toggle_skia_paint);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
