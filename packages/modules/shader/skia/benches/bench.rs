use std::hint::black_box;
use std::sync::Arc;

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{PluginCanvas, SkiaTableSystem};
use nativeview_shader::{ShaderPreset, ShaderUniforms, ShaderView};
use nativeview_shader_skia::{ShaderEffectCache, ShaderSkiaSystem};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use skia_safe::surfaces;

fn bench_shader_skia(c: &mut Criterion) {
    let cache = Arc::new(ShaderEffectCache::new(16, 1024 * 1024));
    let sys = ShaderSkiaSystem::with_cache(cache);

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = ShaderView::preset(ShaderPreset::MeshGradient)
        .uniforms(
            ShaderUniforms::new()
                .with_color("uColorA", ColorRgba::rgb(37, 99, 235))
                .with_color("uColorB", ColorRgba::rgb(124, 58, 237))
                .with_float("uSpeed", 1.2),
        )
        .time_s(0.5)
        .create(&mut tx);
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut ChangeSet::default());

    let mut surface = surfaces::raster_n32_premul((64, 64)).expect("surface");
    // Warm up compiled RuntimeEffect cache.
    {
        let target = PluginCanvas::new(surface.canvas(), 64.0, 64.0, Rgba::WHITE);
        let _ = sys.paint(&store, node, &target);
    }

    c.bench_function("shader_skia_paint_cached_64x64_mesh_gradient", |b| {
        b.iter(|| {
            let target = PluginCanvas::new(surface.canvas(), 64.0, 64.0, Rgba::WHITE);
            black_box(sys.paint(black_box(&store), black_box(node), &target))
        });
    });
}

criterion_group!(benches, bench_shader_skia);
criterion_main!(benches);
