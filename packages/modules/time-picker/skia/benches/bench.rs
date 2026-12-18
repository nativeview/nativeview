//! Criterion micro-benchmarks for `nativeview-time-picker-skia` painting.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_backend_skia::{CpuSkiaSurface, PluginCanvas, SkiaTableSystem};
    use nativeview_time_picker::TimePicker;
    use nativeview_time_picker_skia::TimePickerSkiaSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_time_picker_skia_paint(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<TimePicker>(n)
            .value(52_200)
            .min(28_800)
            .max(72_000)
            .step_seconds(900);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut ChangeSet::default());

        let mut surf = CpuSkiaSurface::new_with_scale(140, 36, 1.0).expect("cpu surface");

        c.bench_function("time_picker_skia_paint", |b| {
            b.iter(|| {
                let target = PluginCanvas::new(surf.canvas(), 140.0, 36.0, Rgba::WHITE);
                black_box(TimePickerSkiaSystem.paint(black_box(&store), black_box(n), &target));
            });
        });
    }

    criterion_group!(benches, bench_time_picker_skia_paint);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
