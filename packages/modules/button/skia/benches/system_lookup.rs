//! Criterion micro-benchmark for `nativeview-button-skia`: registry lookup and zero-alloc paint.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::hint::black_box;

    use nativeview_backend_skia::{
        CpuSkiaSurface, PluginCanvas, SkiaTableRegistry, SkiaTableSystem,
    };
    use nativeview_button::{Button, ButtonSize, ButtonVariant};
    use nativeview_button_skia::ButtonSkiaSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Rgba};

    let mut registry = SkiaTableRegistry::new();
    nativeview_button_skia::register(&mut registry);

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let btn = tx.create();
    tx.edit::<Button>(btn)
        .variant(ButtonVariant::Primary)
        .size(ButtonSize::Md)
        .loading(true);
    tx.set_children(NodeId::ROOT, &[btn]);
    tx.commit_into(&mut ChangeSet::default());

    let mut surf = CpuSkiaSurface::new_with_scale(120, 40, 1.0).expect("cpu surface");

    let mut c = criterion::Criterion::default().configure_from_args();
    c.bench_function("button_skia_system_lookup", |b| {
        b.iter(|| registry.retained().get(black_box(Button::slot())).is_some());
    });
    c.bench_function("button_skia_paint_loading", |b| {
        b.iter(|| {
            let target = PluginCanvas::new(surf.canvas(), 120.0, 40.0, Rgba::WHITE);
            black_box(ButtonSkiaSystem.paint(black_box(&store), black_box(btn), &target))
        });
    });
    c.final_summary();
}
