//! Criterion micro-benchmark for `nativeview-segmented-control-skia` painting.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_backend_skia::{CpuSkiaSurface, PluginCanvas, SkiaTableSystem};
    use nativeview_segmented_control::{
        SegmentIndex, SegmentOptionItem, SegmentedControlValue, SegmentedOptions,
    };
    use nativeview_segmented_control_skia::SegmentedControlSkiaSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_segmented_control_skia_paint(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = tx.create();
        let options = SegmentedOptions::new(vec![
            SegmentOptionItem::new("day", "Day"),
            SegmentOptionItem::new("week", "Week"),
            SegmentOptionItem::new("month", "Month"),
        ]);
        SegmentedControlValue {
            sizing_labels: options.sizing_labels(),
            options: Some(options),
            selected_index: SegmentIndex(1),
            disabled: false,
            label: "Period".to_owned(),
            tint: Some(Rgba::rgb(37, 99, 235)),
        }
        .write(&mut tx, node);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut ChangeSet::default());

        let mut surf = CpuSkiaSurface::new_with_scale(240, 32, 1.0).expect("cpu surface");

        c.bench_function("segmented_control_skia_paint", |b| {
            b.iter(|| {
                let target = PluginCanvas::new(surf.canvas(), 240.0, 32.0, Rgba::BLACK);
                black_box(SegmentedControlSkiaSystem.paint(
                    black_box(&store),
                    black_box(node),
                    &target,
                ))
            });
        });
    }

    criterion_group!(benches, bench_segmented_control_skia_paint);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
