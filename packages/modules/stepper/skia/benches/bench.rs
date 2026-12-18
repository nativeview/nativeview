//! Criterion micro-benchmarks for `nativeview-stepper-skia` painting.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_backend_skia::{CpuSkiaSurface, PluginCanvas, SkiaTableSystem};
    use nativeview_stepper::Stepper;
    use nativeview_stepper_skia::StepperSkiaSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_stepper_skia_paint(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Stepper>(n)
            .value(42.0)
            .min(0.0)
            .max(100.0)
            .step(1.0)
            .label("Quantity");
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut ChangeSet::default());

        let mut surf = CpuSkiaSurface::new_with_scale(120, 32, 1.0).expect("cpu surface");

        c.bench_function("stepper_skia_paint", |b| {
            b.iter(|| {
                let target = PluginCanvas::new(surf.canvas(), 120.0, 32.0, Rgba::WHITE);
                black_box(StepperSkiaSystem.paint(black_box(&store), black_box(n), &target));
            });
        });
    }

    criterion_group!(benches, bench_stepper_skia_paint);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
