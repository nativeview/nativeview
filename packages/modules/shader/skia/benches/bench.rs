use std::hint::black_box;
use std::sync::Arc;

use criterion::{Criterion, criterion_group, criterion_main};
use nativeview_abi::{ColorRgba, NvParamOverride};
use nativeview_backend_skia::{PluginCanvas, SkiaTableSystem};
use nativeview_shader::{
    Shader, ShaderPreset, ShaderSource, ShaderUniforms, ShaderView, UniformNameHash,
};
use nativeview_shader_skia::{MAX_PACKED_UNIFORM_BYTES, ShaderEffectCache, ShaderSkiaSystem};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use nativeview_test_support::measure_allocs;
use skia_safe::surfaces;

nativeview_test_support::install_counting_allocator!();

const TACTILE_CONTROL_SKSL: &str = r#"
uniform float2 iResolution;
uniform float iTime;
uniform float2 uTilt;
uniform float uDark;
uniform float uHover;
uniform float uPress;
uniform float4 uAccent;
uniform float uValue;

half4 main(float2 fragCoord) {
    float2 uv = fragCoord / max(iResolution, float2(1.0));
    float2 centered = (uv - 0.5) + uTilt * 0.08;
    float radial = clamp(1.0 - length(centered) * 1.4, 0.0, 1.0);
    float sheen = radial * (0.25 + 0.35 * uHover + 0.15 * sin(iTime * 2.0 + uv.x * 3.14159));
    float fill = smoothstep(uValue - 0.02, uValue + 0.02, uv.x);
    float3 base = mix(float3(0.95, 0.96, 0.98), float3(0.11, 0.12, 0.15), uDark);
    float3 lit = mix(uAccent.rgb, base, fill) + sheen * (1.0 - 0.35 * uPress);
    return half4(clamp(lit, 0.0, 1.0), uAccent.a);
}
"#;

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

/// Steady-state Skia custom-shader `pack_uniforms` and warm 64×64 `paint` latency comparing
/// authored `ShaderUniforms` against 6 live `NvParamOverride`s modeling one 120 Hz tactile
/// control frame (`uTilt`, `uDark`, `uHover`, `uPress`, `uAccent`, `uValue`).
fn bench_tactile_param_overrides(c: &mut Criterion) {
    let cache = Arc::new(ShaderEffectCache::new(16, 1024 * 1024));
    let sys = ShaderSkiaSystem::with_cache(Arc::clone(&cache));

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = ShaderView::custom(ShaderSource::sksl(TACTILE_CONTROL_SKSL))
        .uniforms(
            ShaderUniforms::new()
                .with_vec2("uTilt", [0.12, -0.08])
                .with_float("uDark", 1.0)
                .with_float("uHover", 0.35)
                .with_float("uPress", 0.0)
                .with_color("uAccent", ColorRgba::rgb(59, 130, 246))
                .with_float("uValue", 0.62),
        )
        .time_s(0.5)
        .create(&mut tx);
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut ChangeSet::default());

    let compiled = cache
        .get_or_compile(TACTILE_CONTROL_SKSL, ShaderPreset::Custom)
        .expect("compile tactile SkSL");
    let row = store.try_row::<Shader>(node).expect("shader row");
    let uview = store.resource::<ShaderUniforms>(row.uniforms());

    let k_tilt = UniformNameHash::of("uTilt").0;
    let k_dark = UniformNameHash::of("uDark").0;
    let k_hover = UniformNameHash::of("uHover").0;
    let k_press = UniformNameHash::of("uPress").0;
    let k_accent = UniformNameHash::of("uAccent").0;
    let k_value = UniformNameHash::of("uValue").0;

    let mut overrides = [
        NvParamOverride::vec2(node, k_tilt, [0.18, -0.14]),
        NvParamOverride::f32(node, k_dark, 1.0),
        NvParamOverride::f32(node, k_hover, 0.72),
        NvParamOverride::f32(node, k_press, 0.25),
        NvParamOverride::color_rgba(node, k_accent, [0.23, 0.51, 0.96, 1.0]),
        NvParamOverride::f32(node, k_value, 0.68),
    ];
    overrides.sort_by_key(|ov| ov.key);
    assert!(overrides.windows(2).all(|w| w[0].key < w[1].key));

    let idx_tilt = overrides.iter().position(|ov| ov.key == k_tilt).expect("uTilt");
    let idx_hover = overrides.iter().position(|ov| ov.key == k_hover).expect("uHover");
    let idx_press = overrides.iter().position(|ov| ov.key == k_press).expect("uPress");
    let idx_value = overrides.iter().position(|ov| ov.key == k_value).expect("uValue");

    let mut surface = surfaces::raster_n32_premul((64, 64)).expect("surface");
    let mut stack_buf = [0u8; MAX_PACKED_UNIFORM_BYTES];

    // Warm up compiled RuntimeEffect cache, Skia paint path, and verify zero steady-state Rust allocs.
    {
        assert!(
            compiled
                .pack_uniforms(64.0, 64.0, 0.5, uview, &[], &mut stack_buf)
                .is_some()
        );
        assert!(
            compiled
                .pack_uniforms(64.0, 64.0, 0.5, uview, &overrides, &mut stack_buf)
                .is_some()
        );
        let target = PluginCanvas::new(surface.canvas(), 64.0, 64.0, Rgba::WHITE)
            .with_param_overrides(&overrides);
        assert!(sys.paint(&store, node, &target));
    }
    let (_, allocs) = measure_allocs(|| {
        let len_authored = compiled
            .pack_uniforms(64.0, 64.0, 0.5, uview, &[], &mut stack_buf)
            .expect("authored pack");
        let len_override = compiled
            .pack_uniforms(64.0, 64.0, 0.5, uview, &overrides, &mut stack_buf)
            .expect("override pack");
        let target = PluginCanvas::new(surface.canvas(), 64.0, 64.0, Rgba::WHITE)
            .with_param_overrides(&overrides);
        let painted = sys.paint(&store, node, &target);
        black_box((len_authored, len_override, painted))
    });
    assert_eq!(
        allocs.allocs, 0,
        "steady-state tactile pack_uniforms + warm paint must allocate 0 Rust heap bytes: {allocs:?}"
    );

    let mut phase = 0.0f32;
    let step_overrides = |phase: &mut f32, ovs: &mut [NvParamOverride; 6]| {
        *phase += 1.0 / 120.0;
        if *phase > 1.0 {
            *phase -= 1.0;
        }
        let p = *phase;
        ovs[idx_tilt].values[0] = (p - 0.5) * 0.6;
        ovs[idx_tilt].values[1] = (0.5 - p) * 0.4;
        ovs[idx_hover].values[0] = p;
        ovs[idx_press].values[0] = 1.0 - p;
        ovs[idx_value].values[0] = 0.2 + 0.6 * p;
    };

    c.bench_function("shader_skia_pack_uniforms_authored_6", |b| {
        b.iter(|| {
            black_box(
                compiled
                    .pack_uniforms(
                        black_box(64.0),
                        black_box(64.0),
                        black_box(0.5),
                        black_box(uview),
                        &[],
                        &mut stack_buf,
                    )
                    .expect("authored pack"),
            )
        });
    });

    c.bench_function("shader_skia_pack_uniforms_param_overrides_6", |b| {
        b.iter(|| {
            step_overrides(&mut phase, &mut overrides);
            black_box(
                compiled
                    .pack_uniforms(
                        black_box(64.0),
                        black_box(64.0),
                        black_box(phase),
                        black_box(uview),
                        black_box(&overrides),
                        &mut stack_buf,
                    )
                    .expect("override pack"),
            )
        });
    });

    c.bench_function("shader_skia_paint_warm_64x64_authored_6", |b| {
        b.iter(|| {
            let target = PluginCanvas::new(surface.canvas(), 64.0, 64.0, Rgba::WHITE);
            black_box(sys.paint(black_box(&store), black_box(node), &target))
        });
    });

    c.bench_function("shader_skia_paint_warm_64x64_param_overrides_6", |b| {
        b.iter(|| {
            step_overrides(&mut phase, &mut overrides);
            let target = PluginCanvas::new(surface.canvas(), 64.0, 64.0, Rgba::WHITE)
                .with_param_overrides(black_box(&overrides));
            black_box(sys.paint(black_box(&store), black_box(node), &target))
        });
    });
}

criterion_group!(benches, bench_shader_skia, bench_tactile_param_overrides);
criterion_main!(benches);
