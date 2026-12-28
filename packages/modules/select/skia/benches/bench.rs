//! Criterion micro-benchmarks for `nativeview-select-skia` painting.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_backend_skia::{CpuSkiaSurface, PluginCanvas, SkiaTableSystem};
    use nativeview_select::{SelectIndex, SelectOptionItem, SelectOptions, SelectValue};
    use nativeview_select_skia::SelectSkiaSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_select_skia_paint(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let n = tx.create();
        SelectValue {
            options: Some(SelectOptions::new(vec![
                SelectOptionItem::new("us", "United States"),
                SelectOptionItem::new("de", "Germany"),
            ])),
            selected_index: SelectIndex(1),
            placeholder: "Choose".to_owned(),
            sizing_labels: String::new(),
            disabled: false,
            label: "Country".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, n);
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut ChangeSet::default());

        let mut surf = CpuSkiaSurface::new_with_scale(180, 36, 1.0).expect("cpu surface");

        c.bench_function("select_skia_paint", |b| {
            b.iter(|| {
                let target = PluginCanvas::new(surf.canvas(), 180.0, 36.0, Rgba::WHITE);
                black_box(SelectSkiaSystem.paint(black_box(&store), black_box(n), &target));
            });
        });
    }

    criterion_group!(benches, bench_select_skia_paint);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
