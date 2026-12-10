#![cfg(not(target_arch = "wasm32"))]

use std::collections::BTreeMap;
use std::sync::Arc;

use nativeview_abi::ColorRgba;
use nativeview_backend_skia::{
    CpuSkiaSurface, GpuSurfaceBackend, PixelBuffer, PluginCanvas, SkiaTableSystem,
};
use nativeview_shader::{
    Shader, ShaderLanguage, ShaderPreset, ShaderUniforms, ShaderView, eval_preset_rgba,
    lower_preset,
};
use nativeview_shader_compiler::{CompileOptions, TargetMask, compile_wesl_virtual, compile_wgsl};
use nativeview_shader_skia::{ShaderEffectCache, ShaderSkiaSystem};
use nativeview_store::{ChangeSet, NodeId, NodeStore, Rgba};
use skia_safe::Color;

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
fn live_skia_renders_compiled_multifile_wesl_shader_with_exact_pixels() {
    let mut modules = BTreeMap::new();
    modules.insert(
        "package::mixers".to_owned(),
        r#"
fn combine_channel(base: f32, steps: i32) -> f32 {
    var acc: f32 = base;
    for (var i: i32 = 0; i < 4; i = i + 1) {
        if (i >= steps) {
            break;
        }
        acc = acc + 0.05;
    }
    @if(boost_red)
    return saturate(acc + 0.2);
    @if(!boost_red)
    return saturate(acc);
}
"#
        .to_owned(),
    );
    modules.insert(
        "package::main".to_owned(),
        r#"
import package::mixers::combine_channel;

struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    iScale: f32,
    uTint: vec4<f32>,
    uSteps: i32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
    var mode_g: f32 = 0.0;
    switch (u.uSteps) {
        case 2: {
            mode_g = 0.25;
        }
        default: {
            mode_g = 0.0;
        }
    }
    let r = combine_channel(u.uTint.r, u.uSteps);
    let g = saturate(uv.x * 0.5 + mode_g);
    let b = saturate(u.iTime * 0.4 * u.iScale);
    return vec4<f32>(r, g, b, 1.0);
}
"#
        .to_owned(),
    );

    let compiled_base = compile_wesl_virtual(
        "package::main",
        &modules,
        &CompileOptions::new().with_feature("boost_red", false),
    )
    .expect("compile base wesl");

    let compiled_boost = compile_wesl_virtual(
        "package::main",
        &modules,
        &CompileOptions::new().with_feature("boost_red", true),
    )
    .expect("compile boost wesl");

    // Verify Skia's real RuntimeEffect compiler accepts the emitted SkSL directly.
    let sksl_base = compiled_base
        .source
        .for_language(ShaderLanguage::Sksl)
        .expect("sksl");
    let direct_effect = skia_safe::RuntimeEffect::make_for_shader(sksl_base, None)
        .unwrap_or_else(|err| panic!("Skia rejected emitted SkSL:\n{sksl_base}\nError: {err}"));
    assert!(direct_effect.uniform_size() > 0);

    // Paint through ShaderSkiaSystem and verify exact RGBA pixel output!
    let sys = ShaderSkiaSystem::with_cache(Arc::new(ShaderEffectCache::new(8, 256 * 1024)));
    let render = |src| {
        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = ShaderView::custom(src)
            .uniform_color("uTint", ColorRgba::rgb(102, 0, 0)) // r = 0.4
            .uniform_int("uSteps", 2)
            .time_s(1.25) // b = 1.25 * 0.4 * 1.0 = 0.5 -> 128
            .create(&mut tx);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut ChangeSet::default());
        paint_shader_node(&sys, &store, node, 32, 32)
    };

    let (painted_base, buf_base) = render(compiled_base.source);
    assert!(painted_base);
    let (painted_boost, buf_boost) = render(compiled_boost.source);
    assert!(painted_boost);

    // At pixel (16, 16): u = 16.5/32 = 0.515625
    // base:  r = 0.4 + 2*0.05 = 0.5 -> 128, g = 0.515625*0.5 + 0.25 = 0.5078 -> 129, b = 0.5 -> 128
    // boost: r = 0.5 + 0.2 = 0.7 -> 179
    let (r0, g0, b0) = buf_base.get_rgb(16, 16).expect("pixel base");
    let (r1, g1, b1) = buf_boost.get_rgb(16, 16).expect("pixel boost");

    assert!(r0.abs_diff(128) <= 2, "unexpected base r={r0}");
    assert!(g0.abs_diff(129) <= 2, "unexpected base g={g0}");
    assert!(b0.abs_diff(128) <= 2, "unexpected base b={b0}");

    assert!(r1.abs_diff(179) <= 2, "unexpected boost r={r1}");
    assert!(g1.abs_diff(129) <= 2, "unexpected boost g={g1}");
    assert!(b1.abs_diff(128) <= 2, "unexpected boost b={b1}");
}

#[test]
fn live_skia_compiled_wgsl_presets_match_cpu_reference_pixels() {
    let sys = ShaderSkiaSystem::with_cache(Arc::new(ShaderEffectCache::new(16, 512 * 1024)));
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
        .with_float("uFrequency", 18.0)
        .with_float("uAmplitude", 0.65)
        .with_float("uAmount", 0.28)
        .with_float("uDispersion", 0.25)
        .with_float("uScale", 32.0);

    let (w, h) = (48u32, 48u32);
    let time_s = 0.65f32;

    for preset in ShaderPreset::BUILTINS {
        let wgsl = lower_preset(preset, ShaderLanguage::Wgsl).expect("preset wgsl");
        let compiled = compile_wgsl(wgsl, &CompileOptions::new().with_targets(TargetMask::SKSL))
            .unwrap_or_else(|e| panic!("preset {preset:?} compile failed: {e}"));

        let sksl = compiled.source.for_language(ShaderLanguage::Sksl).expect("sksl");
        skia_safe::RuntimeEffect::make_for_shader(sksl, None)
            .unwrap_or_else(|e| panic!("Skia rejected preset {preset:?} SkSL:\n{sksl}\nError: {e}"));

        let mut store = NodeStore::new();
        let mut tx = store.tx();
        let node = ShaderView::custom(compiled.source)
            .uniforms(uniforms.clone())
            .time_s(time_s)
            .create(&mut tx);
        tx.set_children(NodeId::ROOT, &[node]);
        tx.commit_into(&mut ChangeSet::default());

        let (painted, buf) = paint_shader_node(&sys, &store, node, w, h);
        assert!(painted, "preset {preset:?} compiled SkSL failed to paint");

        let row = store.try_row::<Shader>(node).expect("row");
        let uview = store.resource::<ShaderUniforms>(row.uniforms());
        let mut max_diff = 0u8;
        for py in [8u32, 24, 40] {
            for px in [8u32, 24, 40] {
                let u = (px as f32 + 0.5) / (w as f32);
                let v = (py as f32 + 0.5) / (h as f32);
                let exp = eval_preset_rgba(preset, u, v, time_s, uview);
                let got = buf.get_rgb(px, py).expect("pixel");
                max_diff = max_diff
                    .max(got.0.abs_diff(exp[0]))
                    .max(got.1.abs_diff(exp[1]))
                    .max(got.2.abs_diff(exp[2]));
            }
        }
        assert!(
            max_diff <= 3,
            "preset {preset:?} compiled SkSL vs CPU max RGB diff {max_diff} > 3"
        );
    }
}

#[test]
fn live_skia_compiles_complex_math_loops_and_continue_shader() {
    let wgsl = r#"
struct Uniforms {
    iResolution: vec2<f32>,
    iTime: f32,
    uTint: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

fn wave(x: f32) -> f32 {
    return 0.5 + 0.5 * sin(x * 3.1415926);
}

@fragment
fn fs_main(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
    var sum: f32 = 0.0;
    for (var i: i32 = 0; i < 6; i = i + 1) {
        if (i == 3) {
            continue;
        }
        sum = sum + 0.1;
    }
    let rem = (uv.x * 2.5) % 1.0;
    let v = saturate(fma(wave(rem), 0.2, sum));
    let ang = atan2(uv.y, uv.x + 0.01);
    let r = saturate(u.uTint.r * v + 0.0 * (round(ang) + trunc(ang) + sinh(0.1) + cosh(0.1) + tanh(0.1)));
    return vec4<f32>(r, uv.y, 0.5, 1.0);
}
"#;
    let compiled = compile_wgsl(wgsl, &CompileOptions::new().with_targets(TargetMask::SKSL))
        .expect("compile complex sksl");
    let sksl = compiled.source.for_language(ShaderLanguage::Sksl).expect("sksl");
    skia_safe::RuntimeEffect::make_for_shader(sksl, None)
        .unwrap_or_else(|e| panic!("Skia rejected complex SkSL:\n{sksl}\nError: {e}"));
}

#[test]
fn live_skia_compiles_structs_inout_arrays_matrices_switch_and_keyword_sanitization() {
    let wgsl = r#"
struct Uniforms {
    iResolution: vec2<f32>,
    uBias: vec2<f32>,
    uWeights: vec3<f32>,
    uTint: vec4<f32>,
    uMode: i32,
    uSteps: i32,
};
@group(0) @binding(0) var<uniform> u: Uniforms;

struct Pair {
    a: f32,
    b: f32,
};

fn add_to(acc: ptr<function, f32>, delta: f32) {
    *acc = *acc + delta;
}

fn sample(v: vec2<f32>, half: f32) -> Pair {
    let m = mat2x2<f32>(1.0, 0.0, 0.0, 1.0);
    let p = m * v;
    let rem = p.x % 1.0;
    let w = fma(sin(rem), cos(p.y), half);
    return Pair(saturate(w), fract(abs(p.y)));
}

@fragment
fn custom_entry(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(u.iResolution, vec2<f32>(1.0));
    let uBias = uv + u.uBias;
    let pr = sample(uBias, 0.25);

    var acc: f32 = 0.0;
    for (var i: i32 = 0; i < 6; i = i + 1) {
        if (i == 2) {
            continue;
        }
        if (i > 4) {
            break;
        }
        add_to(&acc, 0.1 * f32(i));
    }

    var mode_scale: f32 = 1.0;
    switch (u.uMode) {
        case 0, 1: {
            mode_scale = 0.5;
        }
        case 2: {
            mode_scale = 0.75;
        }
        default: {
            mode_scale = 1.0;
        }
    }

    let arr = array<f32, 3>(0.2, 0.5, 0.8);
    let geom = length(uv) + distance(uv, vec2<f32>(0.5)) + dot(u.uWeights, vec3<f32>(0.3, 0.3, 0.4))
        + cross(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0)).z
        + length(normalize(vec3<f32>(1.0, 2.0, 3.0)))
        + reflect(vec2<f32>(0.0, -1.0), vec2<f32>(0.0, 1.0)).y
        + refract(vec2<f32>(0.0, -1.0), vec2<f32>(0.0, 1.0), 0.75).y
        + radians(45.0) + degrees(0.5);
    let cond = all(uv < vec2<f32>(2.0, 2.0)) && any(uv > vec2<f32>(0.0, 0.0));
    let mix_v = mix(arr[0], arr[2], smoothstep(0.0, 1.0, step(0.1, uv.x)));
    let chosen = select(0.1, 0.9, cond);
    let total = saturate(geom * 0.01 + acc + pr.a * mode_scale + mix_v * chosen);
    let rgb = clamp(u.uTint.rgb * total + vec3<f32>(f32(u.uSteps) * 0.01), vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(rgb, 1.0);
}
"#;
    let compiled = compile_wgsl(wgsl, &CompileOptions::default()).expect("compile");
    let sksl = compiled.source.for_language(ShaderLanguage::Sksl).expect("sksl");
    skia_safe::RuntimeEffect::make_for_shader(sksl, None)
        .unwrap_or_else(|e| panic!("Skia rejected full-featured SkSL:\n{sksl}\nError: {e}"));
}

#[test]
fn live_skia_p0_float_modulo_negatives_and_scalar_vec_pixels() {
    let wgsl = r#"
@fragment
fn fs_main() -> @location(0) vec4<f32> {
    // Truncated remainder: -1.5 % 1.0 == -0.5 (NOT +0.5 as GLSL mod() would give!)
    let neg_rem = (-1.5) % 1.0;
    // Map -0.5 -> 0.25 (if it were +0.5, this would be 0.75!)
    let r = saturate(neg_rem * 0.5 + 0.5);
    // scalar % vec2: 1.5 % vec2(1.0, 0.7) == vec2(0.5, 0.1)
    let sv = 1.5 % vec2<f32>(1.0, 0.7);
    return vec4<f32>(r, sv.x, sv.y, 1.0);
}
"#;
    let compiled = compile_wgsl(wgsl, &CompileOptions::default()).expect("compile float mod");
    let sksl = compiled.source.for_language(ShaderLanguage::Sksl).expect("sksl");
    skia_safe::RuntimeEffect::make_for_shader(sksl, None)
        .unwrap_or_else(|e| panic!("Skia rejected float % SkSL:\n{sksl}\nError: {e}"));

    let sys = ShaderSkiaSystem::with_cache(Arc::new(ShaderEffectCache::new(4, 64 * 1024)));
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = ShaderView::custom(compiled.source).create(&mut tx);
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut ChangeSet::default());

    let (painted, buf) = paint_shader_node(&sys, &store, node, 8, 8);
    assert!(painted);
    let (r, g, b) = buf.get_rgb(4, 4).expect("pixel");
    // Expected: r = 0.25 -> 64, g = 0.5 -> 128, b = 0.1 -> 26
    assert!(r.abs_diff(64) <= 2, "expected -1.5 % 1.0 == -0.5 (r≈64), got r={r}");
    assert!(g.abs_diff(128) <= 2, "expected 1.5 % 1.0 == 0.5 (g≈128), got g={g}");
    assert!(b.abs_diff(26) <= 2, "expected 1.5 % 0.7 == 0.1 (b≈26), got b={b}");
}

#[test]
fn live_skia_p0_nested_switch_loop_hoisted_continuing_and_case_default_pixels() {
    let wgsl = r#"
struct U { uMode: i32, };
@group(0) @binding(0) var<uniform> u: U;

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    // 1. Wrapped loop with `let` in body used in `continuing` & `break if`, AND switch with `continue` + `break`
    var i: i32 = 0;
    var r_acc: f32 = 0.0;
    loop {
        let next_i = i + 1;
        switch (i) {
            case 1: { continue; }
            case 2: { r_acc = r_acc + 0.2; break; }
            default: { r_acc = r_acc + 0.1; }
        }
        // Skipped on i == 1 due to `continue`, executed on i == 0, 2, 3
        r_acc = r_acc + 0.05;
        continuing {
            i = next_i;
            break if next_i >= 4;
        }
    }
    // i=0: +0.1 +0.05 = 0.15; i=1: continue; i=2: +0.2 +0.05 = 0.25; i=3: +0.1 +0.05 = 0.15 -> total = 0.55

    // 2. Switch containing a loop with `break` (must break inner loop, NOT outer switch!)
    var g_acc: f32 = 0.0;
    switch (u.uMode) {
        case 0, default: {
            let base = 0.1;
            var j: i32 = 0;
            loop {
                if (j == 3) { break; }
                g_acc = g_acc + base;
                if (j == 1) { continue; }
                continuing {
                    j = j + 1;
                }
            }
            // Must still run after inner loop breaks! Total g_acc = 0.3 + 0.2 = 0.5
            g_acc = g_acc + 0.2;
        }
        case 9: {
            g_acc = 0.9;
        }
    }

    // 3. Direct loop (no continuing) containing a switch with BOTH break and continue
    var b_acc: f32 = 0.0;
    var k: i32 = 0;
    loop {
        if (k >= 3) { break; }
        let cur = k;
        k = k + 1;
        switch (cur) {
            case 0: { b_acc = b_acc + 0.2; break; }
            case 1: { continue; }
            default: { b_acc = b_acc + 0.1; }
        }
        // Executed for cur=0 and cur=2, skipped for cur=1 -> +0.1 each -> total = 0.2+0.1+0.1+0.1 = 0.5
        b_acc = b_acc + 0.1;
    }

    return vec4<f32>(r_acc, g_acc, b_acc, 1.0);
}
"#;
    let compiled = compile_wgsl(wgsl, &CompileOptions::default()).expect("compile ctrl flow");
    let sksl = compiled
        .source
        .for_language(ShaderLanguage::Sksl)
        .expect("sksl")
        .to_owned();
    skia_safe::RuntimeEffect::make_for_shader(&sksl, None)
        .unwrap_or_else(|e| panic!("Skia rejected control-flow SkSL:\n{sksl}\nError: {e}"));

    let sys = ShaderSkiaSystem::with_cache(Arc::new(ShaderEffectCache::new(4, 64 * 1024)));
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = ShaderView::custom(compiled.source)
        .uniform_int("uMode", 0)
        .create(&mut tx);
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut ChangeSet::default());

    let (painted, buf) = paint_shader_node(&sys, &store, node, 8, 8);
    assert!(painted);
    let (r, g, b) = buf.get_rgb(4, 4).expect("pixel");
    // Expected: r = 0.55 -> 140, g = 0.5 -> 128, b = 0.5 -> 128
    assert!(r.abs_diff(140) <= 2, "expected r≈140, got r={r}\nSkSL:\n{sksl}");
    assert!(g.abs_diff(128) <= 2, "expected g≈128, got g={g}\nSkSL:\n{sksl}");
    assert!(b.abs_diff(128) <= 2, "expected b≈128, got b={b}\nSkSL:\n{sksl}");
}

#[test]
fn live_skia_p1_frag_struct_elision_const_arrays_bool_ops_and_hyperbolics_pixels() {
    let wgsl = r#"
struct U {
    iResolution: vec2<f32>,
    uGain: f32,
};
@group(0) @binding(0) var<uniform> u: U;

const WEIGHTS: array<f32, 3> = array<f32, 3>(0.2, 0.4, 0.8);

struct FragIn {
    @builtin(position) pos: vec4<f32>,
};
struct FragOut {
    @location(0) color: vec4<f32>,
};

fn scale_val(p: ptr<function, f32>, k: f32) {
    *p = *p * k;
}

@fragment
fn fs_main(input: FragIn) -> FragOut {
    var fi: FragIn = input;
    let uv = fi.pos.xy / max(u.iResolution, vec2<f32>(1.0));
    let v_ok = (uv > vec2<f32>(0.0, 0.0)) & (uv < vec2<f32>(2.0, 2.0));
    let s_ok = (uv.x >= 0.0) | (uv.y < 0.0);
    let sel = select(vec2<f32>(0.0, 0.0), vec2<f32>(WEIGHTS[1], WEIGHTS[2]), v_ok);
    var r: f32 = sel.x;
    scale_val(&r, u.uGain);
    // Exercise SkSL polyfilled asinh/acosh/atanh + vector ldexp on live Skia GPU/CPU!
    let hyp = asinh(0.0) + acosh(1.0) + atanh(0.0);
    let b_vec = ldexp(vec2<f32>(0.125, 0.25), vec2<i32>(1, 0));
    let col = vec4<f32>(r + hyp, select(0.0, sel.y, s_ok), b_vec.x, 1.0);
    let out = FragOut(col);
    return out;
}
"#;
    let compiled = compile_wgsl(wgsl, &CompileOptions::default()).expect("compile struct/const/ptr");
    let sksl = compiled.source.for_language(ShaderLanguage::Sksl).expect("sksl");
    skia_safe::RuntimeEffect::make_for_shader(sksl, None)
        .unwrap_or_else(|e| panic!("Skia rejected SkSL:\n{sksl}\nError: {e}"));

    let sys = ShaderSkiaSystem::with_cache(Arc::new(ShaderEffectCache::new(4, 64 * 1024)));
    let mut store = NodeStore::new();
    let mut tx = store.tx();
    let node = ShaderView::custom(compiled.source)
        .uniform_float("uGain", 0.5)
        .create(&mut tx);
    tx.set_children(NodeId::ROOT, &[node]);
    tx.commit_into(&mut ChangeSet::default());

    let (painted, buf) = paint_shader_node(&sys, &store, node, 8, 8);
    assert!(painted);
    let (r, g, b) = buf.get_rgb(4, 4).expect("pixel");
    // Expected: r = 0.4 * 0.5 = 0.2 -> 51, g = 0.8 -> 204, b = 0.25 -> 64
    assert!(r.abs_diff(51) <= 2, "expected r≈51, got r={r}");
    assert!(g.abs_diff(204) <= 2, "expected g≈204, got g={g}");
    assert!(b.abs_diff(64) <= 2, "expected b≈64, got b={b}");
}
