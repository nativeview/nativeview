//! Criterion micro-benchmarks for `nativeview-slider-skia` painting.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_backend_skia::{CpuSkiaSurface, PluginCanvas, SkiaTableSystem};
    use nativeview_slider::Slider;
    use nativeview_slider_skia::SliderSkiaSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_slider_skia_paint(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<Slider>(n)
            .value(65.0)
            .min(0.0)
            .max(100.0)
            .tint(Some(Rgba::rgb(37, 99, 235)));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut ChangeSet::default());

        let mut surf = CpuSkiaSurface::new_with_scale(160, 28, 1.0).expect("cpu surface");

        c.bench_function("slider_skia_paint_horizontal", |b| {
            b.iter(|| {
                let target = PluginCanvas::new(surf.canvas(), 160.0, 28.0, Rgba::WHITE);
                black_box(SliderSkiaSystem.paint(black_box(&store), black_box(n), &target));
            });
        });
    }

    criterion_group!(benches, bench_slider_skia_paint);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
