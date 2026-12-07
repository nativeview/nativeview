//! Criterion micro-benchmarks for `nativeview-date-picker-skia` painting.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_backend_skia::{CpuSkiaSurface, PluginCanvas, SkiaTableSystem};
    use nativeview_date_picker::DatePickerValue;
    use nativeview_date_picker_skia::DatePickerSkiaSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_date_picker_skia_paint(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        DatePickerValue {
            value: 20261207,
            min: 20260101,
            max: 20261231,
            disabled: false,
            placeholder: "YYYY-MM-DD".to_owned(),
            label: "Date".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, n);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut ChangeSet::default());

        let mut surf = CpuSkiaSurface::new_with_scale(160, 36, 1.0).expect("cpu surface");

        c.bench_function("date_picker_skia_paint", |b| {
            b.iter(|| {
                let target = PluginCanvas::new(surf.canvas(), 160.0, 36.0, Rgba::WHITE);
                black_box(DatePickerSkiaSystem.paint(black_box(&store), black_box(n), &target));
            });
        });
    }

    criterion_group!(benches, bench_date_picker_skia_paint);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
