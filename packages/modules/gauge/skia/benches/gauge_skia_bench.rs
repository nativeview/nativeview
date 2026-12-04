//! Criterion micro-benchmarks for `nativeview-gauge-skia`: circular arc and linear bar Skia painting.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_skia::{PluginCanvas, SkiaTableSystem};
    use nativeview_gauge::{Gauge, GaugeStyle};
    use nativeview_gauge_skia::GaugeSkiaSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
    use skia_safe::surfaces;

    fn bench_gauge_skia_paint(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let circ = tx.create();
        let lin = tx.create();
        tx.edit::<Gauge>(circ)
            .value(0.65)
            .min(0.0)
            .max(1.0)
            .style(GaugeStyle::Circular)
            .tint(Some(Rgba::rgb(0, 122, 255)));
        tx.edit::<Gauge>(lin)
            .value(0.65)
            .min(0.0)
            .max(1.0)
            .style(GaugeStyle::Linear)
            .tint(Some(Rgba::rgb(52, 199, 89)));
        tx.set_children(NodeId::ROOT, &[circ, lin]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let mut surface = surfaces::raster_n32_premul((120, 64)).expect("raster surface");
        c.bench_function("gauge_skia_paint_circular_64x64", |b| {
            b.iter(|| {
                let target = PluginCanvas::new(surface.canvas(), 64.0, 64.0, Rgba::WHITE);
                black_box(GaugeSkiaSystem.paint(black_box(&store), black_box(circ), &target))
            });
        });
        c.bench_function("gauge_skia_paint_linear_120x12", |b| {
            b.iter(|| {
                let target = PluginCanvas::new(surface.canvas(), 120.0, 12.0, Rgba::WHITE);
                black_box(GaugeSkiaSystem.paint(black_box(&store), black_box(lin), &target))
            });
        });
    }

    criterion_group!(benches, bench_gauge_skia_paint);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
