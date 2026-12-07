use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{
    CpuSkiaSurface, GpuSurfaceBackend, MemoryPressureLevel, PixelBuffer, PluginCanvas, SkiaBackend,
    SkiaTableSystem,
};
use nativeview_engine::StoreBackend;
use nativeview_shader::{
    Shader, ShaderPreset, ShaderSource, ShaderUniforms, ShaderView, eval_preset_rgba,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Visual};
use skia_safe::Color;

use super::*;

fn paint_shader_node(
    system: &ShaderSkiaSystem,
    store: &NodeStore,
    node: NodeId,
    w: u32,
    h: u32,
) -> (bool, PixelBuffer) {
    let mut surface = CpuSkiaSurface::new_with_scale(w, h, 1.0).expect("cpu surface");
    let canvas = surface.canvas();
    canvas.clear(Color::BLACK);
    let target = PluginCanvas::new(canvas, w as f32, h as f32, Rgba::WHITE);
    let painted = system.paint(store, node, &target);
    let mut buf = PixelBuffer::new(w, h);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    (painted, buf)
}

#[test]
fn all_builtin_presets_match_cpu_reference_pixels() {
    let cache = Arc::new(ShaderEffectCache::new(16, 1024 * 1024));
    let sys = ShaderSkiaSystem::with_cache(Arc::clone(&cache));

    let uniforms = ShaderUniforms::new()
        .with_color("uColorA", ColorRgba::rgb(28, 100, 242))
        .with_color("uColorB", ColorRgba::rgb(126, 58, 242))
        .with_color("uColorC", ColorRgba::rgb(14, 165, 233))
        .with_color("uColorD", ColorRgba::rgb(236, 72, 153))
        .with_color("uPrimary", ColorRgba::rgb(34, 211, 238))
        .with_color("uSecondary", ColorRgba::rgb(168, 85, 247))
        .with_color("uBackground", ColorRgba::rgb(10, 15, 30))
        .with_color("uTint", ColorRgba::rgb(210, 220, 235))
        .with_vec2("uCenter", [0.45, 0.55])
        .with_float("uSpeed", 1.2)
        .with_float("uIntensity", 0.9)
        .with_float("uScale", 32.0);

    let (w, h) = (64u32, 64u32);
    let time_s = 0.65f32;

    for preset in ShaderPreset::BUILTINS {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = ShaderView::preset(preset)
            .uniforms(uniforms.clone())
            .time_s(time_s)
            .create(&mut tx);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut ChangeSet::default());

        let (painted, buf) = paint_shader_node(&sys, &store, node, w, h);
        assert!(painted, "preset {preset:?} must paint");

        let row = store.try_row::<Shader>(node).expect("row");
        let uview = store.resource::<ShaderUniforms>(row.uniforms());

        let mut max_diff = 0u8;
        let mut distinct = std::collections::BTreeSet::new();
        for py in [8u32, 20, 32, 44, 56] {
            for px in [8u32, 20, 32, 44, 56] {
                let u = (px as f32 + 0.5) / (w as f32);
                let v = (py as f32 + 0.5) / (h as f32);
                let expected = eval_preset_rgba(preset, u, v, time_s, uview);
                let actual = buf.get_rgb(px, py).expect("pixel in bounds");
                distinct.insert(actual);
                let dr = actual.0.abs_diff(expected[0]);
                let dg = actual.1.abs_diff(expected[1]);
                let db = actual.2.abs_diff(expected[2]);
                max_diff = max_diff.max(dr).max(dg).max(db);
            }
        }
        assert!(
            distinct.len() >= 4,
            "preset {preset:?} must produce non-trivial shaded variation, got {distinct:?}"
        );
        assert!(
            max_diff <= 3,
            "preset {preset:?} Skia vs CPU max RGB diff too large: {max_diff}"
        );
    }
}

#[test]
fn custom_sksl_binds_all_uniform_types_accurately() {
    let sksl = r#"
uniform float2 iResolution;
uniform float iTime;
uniform float uGain;
uniform float2 uBias;
uniform float3 uMask;
uniform float4 uTint;
uniform int uMode;

half4 main(float2 fragCoord) {
    float2 uv = fragCoord / max(iResolution, float2(1.0));
    float modeBoost = (uMode == 2) ? 0.25 : 0.0;
    float r = clamp(uTint.r * uMask.x + uBias.x + modeBoost, 0.0, 1.0);
    float g = clamp(uTint.g * uMask.y + uBias.y + iTime * 0.1, 0.0, 1.0);
    float b = clamp(uTint.b * uMask.z * uGain + uv.x * 0.0, 0.0, 1.0);
    return half4(r, g, b, 1.0);
}
"#;

    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = ShaderView::custom(ShaderSource::sksl(sksl))
        .uniform_color("uTint", ColorRgba::rgb(100, 100, 100))
        .uniform_vec3("uMask", [1.0, 1.0, 1.0])
        .uniform_vec2("uBias", [0.1, 0.2])
        .uniform_float("uGain", 2.0)
        .uniform_int("uMode", 2)
        .time_s(1.0)
        .create(&mut tx);
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ShaderSkiaSystem::with_cache(Arc::new(ShaderEffectCache::new(8, 256 * 1024)));
    let (painted, buf) = paint_shader_node(&sys, &store, node, 32, 32);
    assert!(painted);

    let (r, g, b) = buf.get_rgb(16, 16).expect("center pixel");
    // Expected: r = 100/255 + 0.1 + 0.25 = 0.742 -> ~189
    //           g = 100/255 + 0.2 + 0.10 = 0.692 -> ~176
    //           b = (100/255) * 2.0      = 0.784 -> ~200
    assert!(r.abs_diff(189) <= 2, "unexpected r={r}");
    assert!(g.abs_diff(176) <= 2, "unexpected g={g}");
    assert!(b.abs_diff(200) <= 2, "unexpected b={b}");
}

#[test]
fn border_radius_clipping_and_malformed_sksl_handled_safely() {
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let rounded = ShaderView::custom(ShaderSource::sksl(
        "half4 main(float2 p) { return half4(1.0, 0.2, 0.2, 1.0); }",
    ))
    .clip_to_bounds(true)
    .create(&mut tx);
    tx.edit::<Visual>(rounded).border_radius(20.0);

    let broken = ShaderView::custom(ShaderSource::sksl(
        "half4 main(float2 p) { return definitely_not_valid_sksl(p); }",
    ))
    .create(&mut tx);

    tx.set_children(NodeId::ROOT, &[rounded, broken]);
    tx.commit_into(&mut ChangeSet::default());

    let sys = ShaderSkiaSystem::with_cache(Arc::new(ShaderEffectCache::new(8, 256 * 1024)));

    let (painted, buf) = paint_shader_node(&sys, &store, rounded, 64, 64);
    assert!(painted);
    assert_eq!(
        buf.get_rgb(0, 0),
        Some((0, 0, 0)),
        "rounded corner outside rrect must stay black"
    );
    let center = buf.get_rgb(32, 32).expect("center");
    assert!(center.0 >= 250, "center must be shaded red: {center:?}");

    // Malformed SkSL compiles to None and paints nothing without panicking.
    let (broken_painted, broken_buf) = paint_shader_node(&sys, &store, broken, 32, 32);
    assert!(!broken_painted);
    assert_eq!(broken_buf.get_rgb(16, 16), Some((0, 0, 0)));
}

#[test]
fn cache_reuses_compiled_effects_guards_collisions_and_trims_memory() {
    let cache = Arc::new(ShaderEffectCache::new(16, 64 * 1024));
    let sksl = "half4 main(float2 p) { return half4(0.2, 0.4, 0.6, 1.0); }";

    let first = cache
        .get_or_compile(sksl, ShaderPreset::Custom)
        .expect("compiled");
    let _second = cache
        .get_or_compile(sksl, ShaderPreset::Custom)
        .expect("cache hit");
    assert_eq!(cache.hit_miss(), (1, 1));
    assert_eq!(cache.len(), 1);

    // Inject a hash collision with mismatched source text; cache must recompile cleanly.
    let key = ShaderCacheKey::new(sksl, ShaderPreset::Custom);
    cache.insert_test_collision(key, "half4 main(float2 p) { return half4(0.0); }", first);
    let _recompiled = cache
        .get_or_compile(sksl, ShaderPreset::Custom)
        .expect("recompiled on collision");
    assert_eq!(cache.hit_miss(), (1, 2));

    // Trim memory on pressure levels.
    let outcome = cache.trim_memory(MemoryPressureLevel::Critical);
    assert_eq!(cache.len(), 0);
    assert_eq!(cache.total_bytes(), 0);
    assert!(outcome.entries_evicted >= 1);
}

#[test]
fn skia_backend_registers_shader_table_system_without_core_coupling() {
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ShaderSkiaSystem::new());

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = ShaderView::preset(ShaderPreset::AuroraGlow)
            .time_s(0.4)
            .create(&mut tx);
        tx.edit::<Layout>(n)
            .width(Length::points(120.0))
            .height(Length::points(80.0));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    backend.commit(&store, &changes).expect("commit");
    assert!(store.try_row::<Shader>(node).is_some());
}
