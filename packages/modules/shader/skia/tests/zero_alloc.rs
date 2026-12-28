//! Zero-allocation guards (`CountingAlloc == 0`) for steady-state `ShaderEffectCache` hit
//! lookup, uniform byte packing, and the full `ShaderSkiaSystem::paint` warm path on Skia.

use std::hint::black_box;
use std::sync::Arc;

use nativeview_abi::{ColorRgba, NvParamOverride};
use nativeview_backend_skia::{CpuSkiaSurface, PluginCanvas, SkiaTableSystem};
use nativeview_shader::{
    ShaderLanguage, ShaderPreset, ShaderSource, ShaderUniforms, ShaderView, UniformNameHash,
    lower_preset,
};
use nativeview_shader_skia::{MAX_PACKED_UNIFORM_BYTES, ShaderEffectCache, ShaderSkiaSystem};
use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore, Rgba, ValidatedWords};
use nativeview_tables::tables::{CornerCurve, Visual};
use nativeview_test_support::measure_allocs;

nativeview_test_support::install_counting_allocator!();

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
            .pack_uniforms(320.0, 180.0, 0.75, Some(uview), &[], &mut stack_buf)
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

#[test]
fn skia_pack_uniforms_and_paint_with_changing_param_overrides_zero_alloc() {
    // Positive control: prove CountingAlloc is actively tracking allocations.
    let (_, ctrl) = measure_allocs(|| {
        black_box(Box::new(0xDEAD_BEEFu64));
    });
    assert!(
        ctrl.allocs >= 1 && ctrl.bytes >= 8,
        "CountingAlloc positive control failed: {ctrl:?}"
    );

    let sksl = r#"
uniform float4 uColor;
uniform float uScalar;
uniform float2 uVec2;
uniform float3 uVec3;
uniform int uInt;
half4 main(float2 p) {
    float k = (uInt < 0) ? 0.5 : 0.25;
    return half4(clamp(uColor.r * uScalar, 0.0, 1.0), clamp(uVec2.x + uVec3.z, 0.0, 1.0), k, 1.0);
}
"#;

    let cache = Arc::new(ShaderEffectCache::new(16, 1024 * 1024));
    let sys = ShaderSkiaSystem::with_cache(Arc::clone(&cache));

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = ShaderView::custom(ShaderSource::sksl(sksl))
        .uniform_color("uColor", ColorRgba::rgb(20, 40, 60))
        .uniform_float("uScalar", 1.0)
        .uniform_vec2("uVec2", [0.1, 0.2])
        .uniform_vec3("uVec3", [0.1, 0.2, 0.3])
        .uniform_int("uInt", 1)
        .create(&mut tx);
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut ChangeSet::default());

    let compiled = cache
        .get_or_compile(sksl, ShaderPreset::Custom)
        .expect("compiled");
    let row = store.try_row::<nativeview_shader::Shader>(node).expect("row");
    let uview = store.resource::<ShaderUniforms>(row.uniforms());

    let mut overrides = [
        NvParamOverride::color_rgba(node, UniformNameHash::of("uColor").0, [0.9, 0.2, 0.1, 1.0]),
        NvParamOverride::f32(node, UniformNameHash::of("uScalar").0, 0.5),
        NvParamOverride::vec2(node, UniformNameHash::of("uVec2").0, [0.3, 0.4]),
        NvParamOverride::vec3(node, UniformNameHash::of("uVec3").0, [0.1, 0.2, 0.5]),
        NvParamOverride::i32(node, UniformNameHash::of("uInt").0, -3),
    ];
    overrides.sort_by_key(|o| o.key);

    let mut surface = CpuSkiaSurface::new_with_scale(64, 64, 1.0).expect("cpu surface");
    let mut stack_buf = [0u8; MAX_PACKED_UNIFORM_BYTES];
    // Warm up SkSL compilation and Skia runtime pipeline.
    {
        let target = PluginCanvas::new(surface.canvas(), 64.0, 64.0, Rgba::WHITE)
            .with_param_overrides(&overrides);
        assert!(sys.paint(&store, node, &target));
        assert!(
            compiled
                .pack_uniforms(64.0, 64.0, 0.0, uview, &overrides, &mut stack_buf)
                .is_some()
        );
    }

    let (count, stats) = measure_allocs(|| {
        let mut total_bytes = 0usize;
        for step in 0..8i32 {
            let f = (step as f32) * 0.1;
            for ov in &mut overrides {
                if ov.key == UniformNameHash::of("uScalar").0 {
                    *ov = NvParamOverride::f32(node, ov.key, 0.25 + f);
                } else if ov.key == UniformNameHash::of("uInt").0 {
                    *ov = NvParamOverride::i32(node, ov.key, -step - 1);
                }
            }
            total_bytes += compiled
                .pack_uniforms(64.0, 64.0, f, uview, &overrides, &mut stack_buf)
                .expect("packed");
            let target = PluginCanvas::new(surface.canvas(), 64.0, 64.0, Rgba::WHITE)
                .with_param_overrides(&overrides);
            assert!(sys.paint(&store, node, &target));
        }
        black_box(total_bytes)
    });

    assert!(count > 0);
    assert_eq!(
        stats.allocs, 0,
        "steady-state pack_uniforms + paint with changing NvParamOverride must allocate 0 times: {stats:?}"
    );
}
