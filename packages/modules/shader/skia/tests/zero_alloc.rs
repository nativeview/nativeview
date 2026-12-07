//! Zero-allocation guards (`CountingAlloc == 0`) for steady-state `ShaderEffectCache` hit
//! lookup, uniform byte packing, and the full `ShaderSkiaSystem::paint` warm path on Skia.

use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{CpuSkiaSurface, PluginCanvas, SkiaTableSystem};
use nativeview_shader::{
    ShaderLanguage, ShaderPreset, ShaderUniforms, ShaderView, lower_preset,
};
use nativeview_shader_skia::{MAX_PACKED_UNIFORM_BYTES, ShaderEffectCache, ShaderSkiaSystem};
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, Rgba, ValidatedWords};
use nativeview_tables::tables::{CornerCurve, Visual};
use nativeview_test_support::{CountingAlloc, measure_allocs};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

#[test]
fn skia_cache_hit_and_uniform_pack_zero_alloc() {
    let cache = ShaderEffectCache::new(16, 1024 * 1024);
    let sksl = lower_preset(ShaderPreset::MeshGradient, ShaderLanguage::Sksl).expect("sksl");
    let _ = cache
        .get_or_compile(sksl, ShaderPreset::MeshGradient)
        .expect("compiled");

    let uniforms = ShaderUniforms::new()
        .with_color("uColorA", ColorRgba::rgb(28, 100, 242))
        .with_color("uColorB", ColorRgba::rgb(126, 58, 242))
        .with_color("uColorC", ColorRgba::rgb(14, 165, 233))
        .with_color("uColorD", ColorRgba::rgb(236, 72, 153))
        .with_float("uSpeed", 1.5);
    let mut words = Vec::new();
    assert!(uniforms.write_words(&mut words));
    let validated = ValidatedWords::<ShaderUniforms>::try_new(&words).expect("valid");
    let uview = ShaderUniforms::view(validated);
    let mut stack_buf = [0u8; MAX_PACKED_UNIFORM_BYTES];

    let (packed_len, stats) = measure_allocs(|| {
        let compiled = cache
            .get_or_compile(sksl, ShaderPreset::MeshGradient)
            .expect("cache hit");
        compiled
            .pack_uniforms(320.0, 180.0, 0.75, Some(uview), &mut stack_buf)
            .expect("packed")
    });

    assert!(packed_len > 0);
    assert_eq!(
        stats.allocs, 0,
        "steady-state Skia shader cache hit + uniform pack must allocate 0 times: {stats:?}"
    );
}

#[test]
fn skia_system_paint_warm_path_zero_alloc() {
    let cache = Arc::new(ShaderEffectCache::new(16, 1024 * 1024));
    let sys = ShaderSkiaSystem::with_cache(Arc::clone(&cache));

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = ShaderView::preset(ShaderPreset::AuroraGlow)
        .uniform_color("uPrimary", ColorRgba::rgb(34, 211, 238))
        .uniform_color("uSecondary", ColorRgba::rgb(168, 85, 247))
        .uniform_float("uIntensity", 0.9)
        .time_s(0.75)
        .clip_to_bounds(true)
        .create(&mut tx);
    tx.edit::<Visual>(node)
        .border_radius(16.0)
        .corner_curve(CornerCurve::Continuous);
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut ChangeSet::default());

    let mut surface = CpuSkiaSurface::new_with_scale(64, 64, 1.0).expect("cpu surface");
    // Warm up SkSL compilation and Skia runtime pipeline before measuring allocations.
    {
        let target = PluginCanvas::new(surface.canvas(), 64.0, 64.0, Rgba::WHITE);
        assert!(sys.paint(&store, node, &target));
    }

    let (painted, stats) = measure_allocs(|| {
        let target = PluginCanvas::new(surface.canvas(), 64.0, 64.0, Rgba::WHITE);
        sys.paint(&store, node, &target)
    });

    assert!(painted);
    assert_eq!(
        stats.allocs, 0,
        "steady-state ShaderSkiaSystem::paint warm path must allocate 0 times: {stats:?}"
    );
}
