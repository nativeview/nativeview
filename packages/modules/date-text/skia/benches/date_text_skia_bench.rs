//! Criterion micro-benchmarks for `nativeview-date-text-skia`: zero-alloc countdown formatting and Skia
//! bitmap-glyph painting.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{criterion_group, Criterion};
    use nativeview_backend_skia::{PluginCanvas, SkiaTableSystem};
    use nativeview_date_text::{DateText, DateTextMode};
    use nativeview_date_text_skia::DateTextSkiaSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
    use skia_safe::surfaces;

    fn bench_date_text_skia_paint(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        tx.edit::<DateText>(n)
            .start_epoch_s(1_700_000_000)
            .target_epoch_s(1_700_003_725)
            .mode(DateTextMode::BoundedCountdown);
        tx.set_children(NodeId::ROOT, &[n]);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);

        let sys = DateTextSkiaSystem::with_fixed_now(1_700_000_120);
        let mut surface = surfaces::raster_n32_premul((120, 24)).expect("raster surface");
        c.bench_function("date_text_skia_paint_countdown", |b| {
            b.iter(|| {
                let target = PluginCanvas::new(surface.canvas(), 120.0, 24.0, Rgba::WHITE);
                black_box(sys.paint(black_box(&store), black_box(n), &target))
            });
        });
    }

    criterion_group!(benches, bench_date_text_skia_paint);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
