//! Criterion micro-benchmark for `nativeview-color-picker-skia` painting.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;

    use criterion::{Criterion, criterion_group};
    use nativeview_backend_skia::{CpuSkiaSurface, PluginCanvas, SkiaTableSystem};
    use nativeview_color_picker::ColorPickerValue;
    use nativeview_color_picker_skia::ColorPickerSkiaSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    fn bench_color_picker_skia_paint(c: &mut Criterion) {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = tx.create();
        ColorPickerValue {
            value: Rgba::new(0x25, 0x63, 0xEB, 0xC0),
            supports_alpha: true,
            disabled: false,
            label: "Accent".to_owned(),
            tint: None,
        }
        .write(&mut tx, node);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut ChangeSet::default());

        let mut surf = CpuSkiaSurface::new_with_scale(44, 32, 1.0).expect("cpu surface");

        c.bench_function("color_picker_skia_paint", |b| {
            b.iter(|| {
                let target = PluginCanvas::new(surf.canvas(), 44.0, 32.0, Rgba::BLACK);
                black_box(ColorPickerSkiaSystem.paint(
                    black_box(&store),
                    black_box(node),
                    &target,
                ))
            });
        });
    }

    criterion_group!(benches, bench_color_picker_skia_paint);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
