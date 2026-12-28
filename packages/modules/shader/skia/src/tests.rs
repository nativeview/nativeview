use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{
    CompositorTableSystem, CpuSkiaSurface, GpuSurfaceBackend, MemoryPressureLevel, PixelBuffer,
    PluginCanvas, SkiaBackend, SkiaPaintPhase, SkiaTableSystem,
};
use nativeview_engine::StoreBackend;
use nativeview_shader::{
    MAX_SHADER_SOURCE_BYTES, Shader, ShaderPreset, ShaderSource, ShaderUniforms, ShaderView,
    eval_preset_rgba,
};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, NvTable, Rgba};
use nativeview_tables::tables::{CornerCurve, Layout, TextContent, Typography, Visual};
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

fn render_backend_frame(
    backend: &SkiaBackend,
    store: &NodeStore,
    surface: &mut CpuSkiaSurface,
    w: u32,
    h: u32,
) -> PixelBuffer {
    let (scene, reg) = backend.scene_paint_parts();
    surface
        .render_scene_cached_with_plugins(scene, 1.0, ColorRgba::BLACK, Some((store, reg)))
        .expect("render scene");
    let mut buf = PixelBuffer::new(w, h);
    surface.copy_to_pixel_buffer(&mut buf).expect("readback");
    buf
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
fn custom_sksl_binds_all_uniform_types_and_scale_accurately() {
    let sksl = r#"
uniform float2 iResolution;
uniform float iTime;
uniform float iScale;
uniform float uGain;
uniform float2 uBias;
uniform float3 uMask;
uniform float4 uTint;
uniform int uMode;

half4 main(float2 fragCoord) {
    float2 uv = fragCoord / max(iResolution, float2(1.0));
    float modeBoost = (uMode == 2 && iScale == 1.0) ? 0.25 : 0.0;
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
    assert!(r.abs_diff(189) <= 2, "unexpected r={r}");
    assert!(g.abs_diff(176) <= 2, "unexpected g={g}");
    assert!(b.abs_diff(200) <= 2, "unexpected b={b}");
}

#[test]
fn cache_negative_caches_failed_sksl_enforces_max_source_floor_and_guards_collisions() {
    // Byte budget floor guarantees even a ~62 KiB valid SkSL shader is cacheable.
    let small_cache = Arc::new(ShaderEffectCache::new(4, 1024));
    let mut big_sksl = String::with_capacity(MAX_SHADER_SOURCE_BYTES - 64);
    big_sksl.push_str("// ");
    while big_sksl.len() + 64 < MAX_SHADER_SOURCE_BYTES - 128 {
        big_sksl.push_str("0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef");
    }
    big_sksl.push_str("\nhalf4 main(float2 p) { return half4(0.1, 0.2, 0.3, 1.0); }\n");
    assert!(big_sksl.len() > 60 * 1024 && big_sksl.len() <= MAX_SHADER_SOURCE_BYTES);

    assert!(small_cache.get_or_compile(&big_sksl, ShaderPreset::Custom).is_some());
    assert!(small_cache.get_or_compile(&big_sksl, ShaderPreset::Custom).is_some());
    assert_eq!(small_cache.hit_miss(), (1, 1), "62 KiB shader must stay cached");

    // Failed SkSL is negative-cached: 1 miss on compile attempt, then hits on repeat calls.
    let cache = Arc::new(ShaderEffectCache::new(16, 64 * 1024));
    let broken_sksl = "half4 main(float2 p) { return definitely_not_valid_sksl(p); }";
    assert!(cache.get_or_compile(broken_sksl, ShaderPreset::Custom).is_none());
    assert_eq!(cache.hit_miss(), (0, 1));
    assert_eq!(cache.len(), 1, "failed SkSL entry must be negative-cached");
    assert!(cache.get_or_compile(broken_sksl, ShaderPreset::Custom).is_none());
    assert!(cache.get_or_compile(broken_sksl, ShaderPreset::Custom).is_none());
    assert_eq!(cache.hit_miss(), (2, 1), "repeated invalid SkSL must hit negative cache");

    // Valid shader reuse + collision guard + memory trim.
    let sksl = "half4 main(float2 p) { return half4(0.2, 0.4, 0.6, 1.0); }";
    let first = cache.get_or_compile(sksl, ShaderPreset::Custom).expect("compiled");
    let _second = cache.get_or_compile(sksl, ShaderPreset::Custom).expect("cache hit");
    assert_eq!(cache.hit_miss(), (3, 2));

    let key = ShaderCacheKey::new(sksl, ShaderPreset::Custom);
    cache.insert_test_collision(key, "half4 main(float2 p) { return half4(0.0); }", first);
    let _recompiled = cache.get_or_compile(sksl, ShaderPreset::Custom).expect("recompiled");
    assert_eq!(cache.hit_miss(), (3, 3));

    let outcome = cache.trim_memory(MemoryPressureLevel::Critical);
    assert_eq!(cache.len(), 0);
    assert_eq!(cache.total_bytes(), 0);
    assert!(outcome.entries_evicted >= 1);
}

#[test]
fn skia_backend_end_to_end_border_radius_continuous_squircle_and_before_borders_phase() {
    let sys = ShaderSkiaSystem::with_cache(Arc::new(ShaderEffectCache::new(16, 512 * 1024)));
    assert_eq!(sys.paint_phase(), SkiaPaintPhase::BeforeBorders);
    assert!(sys.watched_slots().contains(Visual::slot()));

    let mut backend = SkiaBackend::new();
    backend.register_table_system(sys);

    let red_shader = ShaderSource::sksl("half4 main(float2 p) { return half4(0.9, 0.1, 0.1, 1.0); }");
    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();

    let node = {
        let mut tx = store.tx();
        let n = ShaderView::custom(red_shader)
            .clip_to_bounds(true)
            .create(&mut tx);
        tx.edit::<Layout>(n)
            .width(Length::points(80.0))
            .height(Length::points(80.0));
        tx.edit::<Visual>(n)
            .border_width(4.0)
            .border_color(Rgba::new(0, 255, 0, 255))
            .border_radius(0.0);
        tx.edit::<TextContent>(n).text("HI");
        tx.edit::<Typography>(n)
            .font_size(24.0)
            .color(Rgba::new(255, 255, 255, 255));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    backend.commit(&store, &changes).expect("initial commit");

    let mut surface = CpuSkiaSurface::new(80, 80).expect("cpu surface");
    let frame_square = render_backend_frame(&backend, &store, &mut surface, 80, 80);

    // BeforeBorders: green border at (2, 40) sits ON TOP of the red shader, interior is red,
    // and white TextContent glyphs are visible on top of the shader!
    assert_eq!(
        frame_square.get_rgb(2, 40),
        Some((0, 255, 0)),
        "node border must draw on top of BeforeBorders shader"
    );
    let interior = frame_square.get_rgb(65, 65).expect("interior");
    assert!(interior.0 >= 220 && interior.1 <= 35, "shader interior must be red: {interior:?}");
    let mut bright_text_pixels = 0usize;
    for y in 6..40 {
        for x in 6..50 {
            if let Some((r, g, b)) = frame_square.get_rgb(x, y)
                && r > 200
                && g > 200
                && b > 200
            {
                bright_text_pixels += 1;
            }
        }
    }
    assert!(
        bright_text_pixels >= 8,
        "TextContent must remain visible over BeforeBorders shader (found {bright_text_pixels} white pixels)"
    );

    // Updating Visual::border_radius invalidates PluginPictureCache via watched_slots(Visual)!
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(node)
            .border_width(0.0)
            .border_radius(28.0)
            .corner_curve(CornerCurve::Circular);
        tx.detach::<TextContent>(node);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("border_radius update");
    let frame_circular = render_backend_frame(&backend, &store, &mut surface, 80, 80);
    assert_eq!(
        frame_circular.get_rgb(1, 1),
        Some((0, 0, 0)),
        "updating Visual::border_radius must invalidate cached shader picture and clip corners"
    );

    // Switching to CornerCurve::Continuous produces a G2 squircle silhouette distinct from circular.
    {
        let mut tx = store.tx();
        tx.edit::<Visual>(node).corner_curve(CornerCurve::Continuous);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("continuous curve update");
    let frame_squircle = render_backend_frame(&backend, &store, &mut surface, 80, 80);
    assert_eq!(frame_squircle.get_rgb(1, 1), Some((0, 0, 0)));
    let mut corner_diffs = 0usize;
    for y in 0..32 {
        for x in 0..32 {
            if frame_circular.get_rgb(x, y) != frame_squircle.get_rgb(x, y) {
                corner_diffs += 1;
            }
        }
    }
    assert!(
        corner_diffs > 0,
        "CornerCurve::Continuous squircle must differ from CornerCurve::Circular along the corner arc"
    );
}

#[test]
fn skia_animate_paused_advances_time_freezes_on_pause_and_fires_wake_sink() {
    let sksl = r#"
uniform float iTime;
half4 main(float2 p) {
    float r = clamp(iTime * 0.25, 0.0, 1.0);
    return half4(r, 0.0, 0.0, 1.0);
}
"#;
    let sys = ShaderSkiaSystem::with_cache(Arc::new(ShaderEffectCache::new(8, 256 * 1024)));
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);

    let mut backend = SkiaBackend::new();
    backend.set_plugin_wake_sink(Some(Arc::new(move || {
        wakes_cb.fetch_add(1, Ordering::Relaxed);
    })));
    backend.register_table_system(sys.clone());

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = ShaderView::custom(ShaderSource::sksl(sksl))
            .time_s(0.0)
            .animate(true)
            .create(&mut tx);
        tx.edit::<Layout>(n)
            .width(Length::points(32.0))
            .height(Length::points(32.0));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    backend.commit(&store, &changes).expect("initial animated commit");
    assert!(sys.is_time_varying(&store, node));

    let mut surface = CpuSkiaSurface::new(32, 32).expect("surface");
    backend.clear_plugin_wake_pending();
    let f0 = render_backend_frame(&backend, &store, &mut surface, 32, 32);
    let r0 = f0.get_rgb(16, 16).expect("px").0;
    assert!(
        wakes.load(Ordering::Relaxed) >= 1,
        "running animated shader must trigger wake sink"
    );

    // Advance virtual clock by 2.0s -> iTime increases by ~2.0s -> r increases by ~0.5 (~128).
    backend.clear_plugin_wake_pending();
    sys.advance_test_clock(Duration::from_secs(2));
    let f1 = render_backend_frame(&backend, &store, &mut surface, 32, 32);
    let r1 = f1.get_rgb(16, 16).expect("px").0;
    assert!(
        r1 > r0.saturating_add(100),
        "animated shader must advance iTime across frames (r0={r0}, r1={r1})"
    );

    backend.set_reduce_animations(&store, true);
    assert!(!sys.is_time_varying(&store, node));
    backend.clear_plugin_wake_pending();
    let before = wakes.load(Ordering::Relaxed);
    let held = render_backend_frame(&backend, &store, &mut surface, 32, 32);
    sys.advance_test_clock(Duration::from_secs(30));
    let after = render_backend_frame(&backend, &store, &mut surface, 32, 32);
    assert_eq!(held.get_rgb(16, 16), after.get_rgb(16, 16));
    assert_eq!(wakes.load(Ordering::Relaxed), before);
    backend.set_reduce_animations(&store, false);
    assert!(sys.is_time_varying(&store, node));
    sys.advance_test_clock(Duration::from_millis(500));
    let resumed = render_backend_frame(&backend, &store, &mut surface, 32, 32);
    let red = resumed.get_rgb(16, 16).unwrap().0;
    assert!((150..180).contains(&red), "expected 2.5 seconds, got red={red}");

    // Pause animation: is_time_varying becomes false and further clock advances freeze output.
    {
        let flags = store.try_row::<Shader>(node).unwrap().shader_flags().with_paused(true);
        let mut tx = store.tx();
        tx.edit::<Shader>(node).shader_flags(flags);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("pause commit");
    assert!(!sys.is_time_varying(&store, node));
    let wakes_before_pause_paint = wakes.load(Ordering::Relaxed);
    backend.clear_plugin_wake_pending();
    let f_paused_a = render_backend_frame(&backend, &store, &mut surface, 32, 32);
    sys.advance_test_clock(Duration::from_secs(2));
    let f_paused_b = render_backend_frame(&backend, &store, &mut surface, 32, 32);
    assert_eq!(
        f_paused_a.get_rgb(16, 16),
        f_paused_b.get_rgb(16, 16),
        "paused shader must freeze iTime"
    );
    assert_eq!(
        wakes.load(Ordering::Relaxed),
        wakes_before_pause_paint,
        "paused shader must not trigger continuous wakes"
    );

    // Detaching/removing node cleans up per-node clock state.
    {
        let mut tx = store.tx();
        tx.remove(node);
        tx.commit_into(&mut changes);
    }
    backend.commit(&store, &changes).expect("remove commit");
    backend.reset();
}

#[test]
fn skia_param_overrides_live_update_kind_mismatch_fallback_and_clear_restore() {
    use std::sync::Mutex;

    use nativeview_abi::NvParamOverride;
    use nativeview_backend_skia::{CompositorFrameHook, TargetsOf};
    use nativeview_shader::UniformNameHash;

    struct SharedParamHook {
        state: Arc<Mutex<(Vec<NvParamOverride>, Vec<NodeId>)>>,
    }

    impl CompositorFrameHook for SharedParamHook {
        fn register_tables(&self) {}
        fn after_commit(&mut self, _: &NodeStore, _: &ChangeSet, _: TargetsOf<'_>) {}
        fn sync_nodes(&mut self, _: &NodeStore, _: &[NodeId], _: TargetsOf<'_>) {}
        fn advance(&mut self, _: f32) -> bool {
            false
        }
        fn advance_collecting(
            &mut self,
            _: f32,
            _: &mut Vec<NodeId>,
            _: &mut Vec<NodeId>,
        ) -> bool {
            !self.state.lock().unwrap().1.is_empty()
        }
        fn needs_next_frame(&self) -> bool {
            false
        }
        fn set_reduce_animations(&mut self, _: bool) -> bool {
            false
        }
        fn has_param_overrides(&self) -> bool {
            !self.state.lock().unwrap().0.is_empty()
        }
        fn collect_all_param_overrides(&self, out: &mut Vec<NvParamOverride>) {
            out.extend_from_slice(&self.state.lock().unwrap().0);
        }
        fn take_param_dirty(&mut self, out: &mut Vec<NodeId>) {
            out.append(&mut self.state.lock().unwrap().1);
        }
        fn reset(&mut self) {
            let mut g = self.state.lock().unwrap();
            g.0.clear();
            g.1.clear();
        }
    }

    let sksl = r#"
uniform float4 uColor;
uniform float uScalar;
uniform float2 uVec2;
uniform float3 uVec3;
uniform int uInt;

half4 main(float2 p) {
    float intBoost = (uInt == -7) ? 0.5 : ((uInt == 3) ? 0.25 : 0.0);
    float r = clamp(uColor.r * uScalar, 0.0, 1.0);
    float g = clamp(uVec2.x + uVec3.y, 0.0, 1.0);
    float b = clamp(uColor.b + intBoost, 0.0, 1.0);
    return half4(r, g, b, 1.0);
}
"#;

    let hook_state = Arc::new(Mutex::new((Vec::new(), Vec::new())));
    let mut backend = SkiaBackend::new();
    backend.register_table_system(ShaderSkiaSystem::with_cache(Arc::new(
        ShaderEffectCache::new(8, 256 * 1024),
    )));
    backend.register_frame_hook(SharedParamHook {
        state: Arc::clone(&hook_state),
    });

    let mut store = NodeStore::new();
    let mut changes = ChangeSet::default();
    let node = {
        let mut tx = store.tx();
        let n = ShaderView::custom(ShaderSource::sksl(sksl))
            .uniform_color("uColor", ColorRgba::rgb(51, 0, 51))
            .uniform_float("uScalar", 1.0)
            .uniform_vec2("uVec2", [0.1, 0.0])
            .uniform_vec3("uVec3", [0.0, 0.1, 0.0])
            .uniform_int("uInt", 3)
            .create(&mut tx);
        tx.edit::<Layout>(n)
            .width(Length::points(32.0))
            .height(Length::points(32.0));
        tx.set_children(NodeId::ROOT, &[n]);
        tx.commit_into(&mut changes);
        n
    };
    backend.commit(&store, &changes).expect("initial commit");

    let mut surface = CpuSkiaSurface::new(32, 32).expect("surface");
    let baseline = render_backend_frame(&backend, &store, &mut surface, 32, 32);
    let (br, bg, bb) = baseline.get_rgb(16, 16).expect("baseline px");
    assert!(br.abs_diff(51) <= 2, "baseline r={br}");
    assert!(bg.abs_diff(51) <= 2, "baseline g={bg}");
    assert!(bb.abs_diff(115) <= 3, "baseline b={bb}");

    // Apply live NvParamOverrides (including COLOR_RGBA clamping & negative I32 = -7) WITHOUT
    // mutating NodeStore ShaderUniforms!
    {
        let mut g = hook_state.lock().unwrap();
        g.0 = vec![
            NvParamOverride::color_rgba(node, UniformNameHash::of("uColor").0, [1.5, 0.0, 0.4, 1.0]),
            NvParamOverride::f32(node, UniformNameHash::of("uScalar").0, 0.8),
            NvParamOverride::vec2(node, UniformNameHash::of("uVec2").0, [0.4, 0.0]),
            NvParamOverride::vec3(node, UniformNameHash::of("uVec3").0, [0.0, 0.3, 0.0]),
            NvParamOverride::i32(node, UniformNameHash::of("uInt").0, -7),
        ];
        g.1.push(node);
    }
    assert!(!backend.advance_animations(&store, 0.016));
    let overridden = render_backend_frame(&backend, &store, &mut surface, 32, 32);
    let (or, og, ob) = overridden.get_rgb(16, 16).expect("overridden px");
    // r = clamp(1.0 * 0.8) = 0.8 (~204), g = 0.4 + 0.3 = 0.7 (~179), b = 0.4 + 0.5 = 0.9 (~230)
    assert!(or.abs_diff(204) <= 3, "override r={or}");
    assert!(og.abs_diff(179) <= 3, "override g={og}");
    assert!(ob.abs_diff(230) <= 3, "override b={ob}");

    // Kind mismatch on every uniform falls back cleanly to authored ShaderUniforms!
    {
        let mut g = hook_state.lock().unwrap();
        g.0 = vec![
            NvParamOverride::f32(node, UniformNameHash::of("uColor").0, 1.0),
            NvParamOverride::i32(node, UniformNameHash::of("uScalar").0, 99),
            NvParamOverride::vec4(node, UniformNameHash::of("uVec2").0, [1.0; 4]),
            NvParamOverride::vec2(node, UniformNameHash::of("uVec3").0, [1.0, 1.0]),
            NvParamOverride::f32(node, UniformNameHash::of("uInt").0, -7.0),
        ];
        g.1.push(node);
    }
    assert!(!backend.advance_animations(&store, 0.016));
    let mismatched = render_backend_frame(&backend, &store, &mut surface, 32, 32);
    assert_eq!(
        mismatched.get_rgb(16, 16),
        Some((br, bg, bb)),
        "kind-mismatched overrides must fall back to authored ShaderUniforms"
    );

    // Clearing overrides restores exact authored pixels!
    {
        let mut g = hook_state.lock().unwrap();
        g.0.clear();
        g.1.push(node);
    }
    assert!(!backend.advance_animations(&store, 0.016));
    let restored = render_backend_frame(&backend, &store, &mut surface, 32, 32);
    assert_eq!(
        restored.get_rgb(16, 16),
        Some((br, bg, bb)),
        "clearing overrides must restore authored pixels"
    );
}
