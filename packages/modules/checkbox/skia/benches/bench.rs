//! Criterion micro-benchmarks for `nativeview-checkbox-skia` painting.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_backend_skia::{CpuSkiaSurface, PluginCanvas, SkiaTableSystem};
    use nativeview_checkbox::{Checkbox, CheckboxState};
    use nativeview_checkbox_skia::CheckboxSkiaSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_checkbox_skia_paint(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Checkbox>(n)
            .state(CheckboxState::Checked)
            .tint(Some(Rgba::rgb(37, 99, 235)));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut ChangeSet::default());

        let mut surf = CpuSkiaSurface::new_with_scale(20, 20, 1.0).expect("cpu surface");

        c.bench_function("checkbox_skia_paint_checked", |b| {
            b.iter(|| {
                let target = PluginCanvas::new(surf.canvas(), 20.0, 20.0, Rgba::WHITE);
                black_box(CheckboxSkiaSystem.paint(black_box(&store), black_box(n), &target));
            });
        });
    }

    criterion_group!(benches, bench_checkbox_skia_paint);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
