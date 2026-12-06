//! Criterion micro-benchmark for `nativeview-native-component-skia`: placeholder paint.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use std::hint::black_box;

    use nativeview_backend_skia::{CpuSkiaSurface, PluginCanvas, SkiaTableSystem};
    use nativeview_native_component::NativeComponent;
    use nativeview_native_component_skia::NativeComponentSkiaSystem;
    use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = tx.create();
    tx.set_children(NodeId::ROOT, &[node]);
    tx.edit::<NativeComponent>(node).component("Missing");
    tx.commit_into(&mut ChangeSet::default());
    let system = NativeComponentSkiaSystem::new();
    let mut surf = CpuSkiaSurface::new_with_scale(200, 40, 1.0).expect("cpu surface");
    let mut c = criterion::Criterion::default().configure_from_args();
    c.bench_function("native_component_skia_placeholder_paint", |b| {
        b.iter(|| {
            let target = PluginCanvas::new(surf.canvas(), 200.0, 40.0, Rgba::BLACK);
            system.paint(&store, black_box(node), &target)
        });
    });
    c.final_summary();
}
